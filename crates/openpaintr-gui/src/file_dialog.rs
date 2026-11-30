//! The system's file dialogs. They are awaited away from the interface's thread,
//! so that the window keeps redrawing and answering the desktop while one is
//! open; a modal meanwhile keeps the documents as they are.

use super::App;
use super::dialogs::modal;
use super::file_actions::SaveAim;
use super::i18n::text as tr;
use eframe::egui;
use rfd::{AsyncFileDialog, FileHandle};
use std::{
    future::Future,
    io,
    path::PathBuf,
    pin::{Pin, pin},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
};

/// What a dialog asks for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub title: String,
    /// The label and the patterns of each choice of files.
    pub filters: Vec<(String, Vec<String>)>,
    /// The name proposed for the file to save; `None` to open one.
    pub save_name: Option<String>,
}

/// What to do with the file chosen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Open,
    ImportLayer,
    Save(SaveAim),
    SavePalette,
    LoadPalette,
}

/// Where the choice arrives: `None` if the dialog was canceled.
pub(super) type Answer = Receiver<Option<PathBuf>>;

/// Shows a dialog without waiting for it, and repaints once it is answered.
pub(super) type Show = Box<dyn FnMut(Request, &egui::Context) -> io::Result<Answer>>;

/// The dialog that is open.
pub(super) struct Pending {
    purpose: Purpose,
    answer: Answer,
}

/// The dialogs of the desktop.
pub(super) fn system() -> Show {
    Box::new(|request, ctx| {
        let mut dialog = AsyncFileDialog::new().set_title(request.title);
        for (label, patterns) in request.filters {
            dialog = dialog.add_filter(label, &patterns);
        }
        // Created on this thread, as some systems require.
        let chosen: Pin<Box<dyn Future<Output = Option<FileHandle>> + Send>> =
            match request.save_name {
                Some(name) => Box::pin(dialog.set_file_name(name).save_file()),
                None => Box::pin(dialog.pick_file()),
            };
        let (sender, answer) = mpsc::channel();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("file-dialog".into())
            .spawn(move || {
                let path = wait(chosen).map(|file| file.path().to_path_buf());
                // The program may be closing.
                let _ = sender.send(path);
                ctx.request_repaint();
            })?;
        Ok(answer)
    })
}

/// Runs `future` to its end on this thread, which sleeps between its steps.
fn wait<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}

impl App {
    /// Opens a dialog for `purpose`, unless one is open.
    pub(super) fn ask_for_file(&mut self, ctx: &egui::Context, purpose: Purpose, request: Request) {
        if self.file_dialog.is_some() {
            return;
        }
        match (self.show_file_dialog)(request, ctx) {
            Ok(answer) => self.file_dialog = Some(Pending { purpose, answer }),
            Err(error) => self.report(Err(error), ""),
        }
    }

    /// Acts on the dialog's answer, if it has arrived.
    pub(super) fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.file_dialog else {
            return;
        };
        let path = match pending.answer.try_recv() {
            Ok(path) => path,
            Err(TryRecvError::Empty) => return,
            // The dialog ended without an answer, as when canceled.
            Err(TryRecvError::Disconnected) => None,
        };
        let purpose = pending.purpose;
        self.file_dialog = None;
        ctx.request_repaint();
        if let Some(path) = path {
            match purpose {
                Purpose::Open => self.open_path(ctx, path),
                Purpose::ImportLayer => self.import_layer(ctx, &path),
                Purpose::Save(aim) => self.save_path_chosen(ctx, aim, path),
                Purpose::SavePalette => self.save_palette(path),
                Purpose::LoadPalette => self.load_palette(&path),
            }
        }
        // A close that waits for this save goes on waiting for its options, or
        // else asks again.
        if matches!(purpose, Purpose::Save(_))
            && self.save_dialog.is_none()
            && let Some(close) = &mut self.pending_close
        {
            close.waiting_save_dialog = false;
        }
    }

    /// Blocks the window's contents while a dialog is open.
    pub(super) fn file_dialog_modal(&self, ctx: &egui::Context) {
        if self.file_dialog.is_some() {
            modal(ctx, "file-dialog").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr("waiting-file-dialog"));
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Pending until another thread has done its work and woken it.
    struct Later(Option<Receiver<u8>>);

    impl Future for Later {
        type Output = u8;

        fn poll(mut self: Pin<&mut Self>, context: &mut Context) -> Poll<u8> {
            if let Some(work) = &self.0 {
                return match work.try_recv() {
                    Ok(value) => Poll::Ready(value),
                    Err(_) => Poll::Pending,
                };
            }
            let (sender, work) = mpsc::channel();
            self.0 = Some(work);
            let waker = context.waker().clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(20));
                let _ = sender.send(7);
                waker.wake();
            });
            Poll::Pending
        }
    }

    #[test]
    fn waiting_ends_when_the_future_is_woken() {
        assert_eq!(wait(Later(None)), 7);
    }
}
