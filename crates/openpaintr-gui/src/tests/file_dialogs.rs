//! File dialogs are awaited without blocking, and the documents stay as they are
//! while one is open.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{self, Sender},
};

use crate::file_actions::SaveAim;
use crate::file_dialog::Request;
use crate::workspace::{Action, CloseScope};

use super::*;

type Asked = Rc<RefCell<Vec<(Request, Sender<Option<PathBuf>>)>>>;

/// A driver whose dialogs wait for the test to answer them.
fn driver() -> io::Result<(TestDriver, Asked)> {
    let mut document = Document::new(4, 3)?;
    document.fill_layer(0, Pixel([9, 8, 7, 255]))?;
    let mut driver = TestDriver::new(document);
    let asked = Asked::default();
    let kept = Rc::clone(&asked);
    driver.app.show_file_dialog = Box::new(move |request, _, _| {
        let (sender, answer) = mpsc::channel();
        kept.borrow_mut().push((request, sender));
        Ok(answer)
    });
    driver.step();
    Ok((driver, asked))
}

/// Answers the latest dialog and runs the frame that acts on it.
fn answer(driver: &mut TestDriver, asked: &Asked, path: Option<&Path>) {
    let asked = asked.borrow();
    let (_, sender) = asked.last().expect("a dialog");
    sender.send(path.map(Path::to_path_buf)).expect("waiting");
    driver.step();
}

#[test]
fn frames_go_on_and_nothing_changes_while_a_dialog_is_open() -> io::Result<()> {
    let (mut driver, asked) = driver()?;
    driver.app.execute_command(&driver.ctx, Command::Open);
    for _ in 0..3 {
        driver.step();
    }
    assert!(driver.app.has_modal_open());
    // Shortcuts that would change the document or open another dialog.
    for key in [egui::Key::O, egui::Key::S, egui::Key::W, egui::Key::N] {
        driver.send_key(key, egui::Modifiers::COMMAND);
    }
    driver.app.execute_command(&driver.ctx, Command::SaveAs);
    driver.app.import_layer_from_file(&driver.ctx);
    assert_eq!(asked.borrow().len(), 1, "one dialog at a time");
    assert_eq!(driver.app.tabs.len(), 1);
    assert!(driver.app.pending_close.is_none() && driver.app.new_size.is_none());

    // Asked to close, the window stays, and so does the document.
    let mut input = egui::RawInput {
        screen_rect: Some(driver.screen),
        ..Default::default()
    };
    input
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    let output = driver.ctx.run(input, |ctx| driver.app.ui_frame(ctx));
    let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!commands.contains(&egui::ViewportCommand::Close));
    assert!(driver.app.pending_close.is_none() && !driver.app.allow_close);

    answer(&mut driver, &asked, None);
    assert!(!driver.app.has_modal_open());
    assert_eq!(driver.app.tabs.len(), 1);
    Ok(())
}

#[test]
fn each_answer_does_what_the_dialog_was_opened_for() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let image = directory.path().join("photo.png");
    Document::new(2, 2)?.write_png(std::fs::File::create(&image)?)?;
    let (mut driver, asked) = driver()?;

    driver.app.execute_command(&driver.ctx, Command::SaveAs);
    let name = asked.borrow()[0].0.save_name.clone();
    assert_eq!(name.as_deref(), Some("Untitled.pdn"));
    answer(&mut driver, &asked, Some(&directory.path().join("saved")));
    let options = driver.app.save_dialog.take().expect("options");
    assert!(options.for_document && options.is_project());

    driver.app.export(&driver.ctx);
    answer(
        &mut driver,
        &asked,
        Some(&directory.path().join("copy.jpg")),
    );
    assert!(!driver.app.save_dialog.take().expect("options").for_document);

    // A name of no format that is offered.
    driver.app.export(&driver.ctx);
    answer(
        &mut driver,
        &asked,
        Some(&directory.path().join("copy.pdn")),
    );
    assert!(driver.app.save_dialog.is_none());
    assert!(driver.app.notice.as_ref().is_some_and(|notice| notice.1));

    driver.app.import_layer_from_file(&driver.ctx);
    assert_eq!(asked.borrow().last().expect("dialog").0.save_name, None);
    answer(&mut driver, &asked, Some(&image));
    assert_eq!(driver.app.tab().editor.document.layer_count(), 2);

    driver.app.execute_command(&driver.ctx, Command::Open);
    answer(&mut driver, &asked, Some(&image));
    assert_eq!(driver.app.tabs.len(), 2);

    // A dialog that ends without answering is a canceled one.
    driver.app.execute_command(&driver.ctx, Command::Open);
    asked.borrow_mut().clear();
    driver.step();
    assert!(!driver.app.has_modal_open());
    assert_eq!(driver.app.tabs.len(), 2);
    Ok(())
}

#[test]
fn the_palette_is_saved_to_and_loaded_from_the_file_chosen() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("colors");
    let (mut driver, _) = driver()?;
    driver.app.save_palette(path.clone());
    assert!(directory.path().join("colors.txt").exists());
    driver
        .app
        .load_palette(&directory.path().join("colors.txt"));
    assert!(driver.app.notice.as_ref().is_some_and(|notice| !notice.1));
    Ok(())
}

#[test]
fn a_close_waits_for_the_dialog_and_asks_again_if_it_is_canceled() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let (mut driver, asked) = driver()?;
    driver.app.tab_mut().editor.add_layer()?;
    driver.app.request(&driver.ctx, Action::CloseDocument);
    assert!(driver.app.pending_close.is_some());

    // As the prompt's button to save does.
    let ask = |driver: &mut TestDriver| {
        driver
            .app
            .prompt_save_options(&driver.ctx, SaveAim::Document);
        let close = driver.app.pending_close.as_mut().expect("closing");
        close.waiting_save_dialog = true;
    };
    ask(&mut driver);
    answer(&mut driver, &asked, None);
    let close = driver.app.pending_close.as_ref().expect("closing");
    assert!(!close.waiting_save_dialog, "asks again");
    assert!(close.scope == CloseScope::Single);

    ask(&mut driver);
    answer(
        &mut driver,
        &asked,
        Some(&directory.path().join("kept.pdn")),
    );
    assert!(driver.app.save_dialog.is_some(), "the options");
    let close = driver.app.pending_close.as_ref().expect("closing");
    assert!(close.waiting_save_dialog);
    Ok(())
}

/// Presses on the canvas and drags across it, as painting does.
fn stroke(driver: &mut TestDriver) {
    let canvas = driver
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect;
    driver.drag(
        canvas.center(),
        canvas.center() + vec2(canvas.width() / 4.0, canvas.height() / 4.0),
    );
}

/// Whether a shape draws text holding `words`.
fn says(shape: &egui::Shape, words: &str) -> bool {
    match shape {
        egui::Shape::Text(text) => text.galley.text().contains(words),
        egui::Shape::Vec(shapes) => shapes.iter().any(|shape| says(shape, words)),
        _ => false,
    }
}

#[test]
fn an_open_dialog_blocks_the_canvas_without_showing_anything() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(64, 48)?);
    driver.app.show_file_dialog = Box::new(|_, _, _| {
        let (sender, answer) = mpsc::channel();
        // Never answered, and not ended.
        std::mem::forget(sender);
        Ok(answer)
    });
    driver.step();
    driver.step();
    stroke(&mut driver);
    assert!(driver.app.tab_mut().editor.undo()?, "the gesture paints");
    let painted = driver.app.tab().editor.document.composite()?;

    driver.app.execute_command(&driver.ctx, Command::Open);
    driver.step();
    let shown = driver.step().shapes;
    assert!(
        !shown
            .iter()
            .any(|shape| says(&shape.shape, "system dialog")),
        "no message"
    );
    stroke(&mut driver);
    assert!(!driver.app.tab().editor.has_edits());
    assert_eq!(driver.app.tab().editor.document.composite()?, painted);

    // The same gesture paints once the dialog is gone.
    driver.app.file_dialog = None;
    // The blocking layer is forgotten after a frame without it.
    driver.step();
    driver.step();
    stroke(&mut driver);
    assert!(driver.app.tab().editor.has_edits());
    Ok(())
}

#[test]
fn the_dialog_is_made_from_the_window_the_app_remembered() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    let seen = Rc::new(RefCell::new(String::new()));
    let kept = Rc::clone(&seen);
    driver.app.show_file_dialog = Box::new(move |_, _, base| {
        *kept.borrow_mut() = format!("{base:?}");
        let (sender, answer) = mpsc::channel();
        std::mem::forget(sender);
        Ok(answer)
    });
    // What the app remembers of its window, so that the desktop ties the dialog
    // to it and keeps it in front.
    driver.app.dialog_base = rfd::AsyncFileDialog::new().set_title("marker");
    driver.step();
    driver.app.execute_command(&driver.ctx, Command::Open);
    driver.step();
    assert!(seen.borrow().contains("marker"), "{}", seen.borrow());
    Ok(())
}

#[test]
fn coming_back_to_the_window_offers_to_cancel_a_dialog_that_got_lost() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.app.show_file_dialog = Box::new(|_, _, _| {
        let (sender, answer) = mpsc::channel();
        std::mem::forget(sender);
        Ok(answer)
    });
    driver.step();
    driver.app.execute_command(&driver.ctx, Command::Open);
    driver.step();
    // Waiting for a dialog shows nothing, even when the window is pressed.
    let output = driver.step();
    assert!(text_rects(&output, tr("file-dialog-cancel")).is_empty());
    stroke(&mut driver);
    let output = driver.step();
    assert!(text_rects(&output, tr("file-dialog-cancel")).is_empty());

    // A dialog that has the focus does not give it back to the window: when
    // the window gets it, the dialog is somewhere out of sight.
    driver.run(
        egui::Modifiers::NONE,
        vec![egui::Event::WindowFocused(true)],
    );
    let output = driver.step();
    let cancel = *text_rects(&output, tr("file-dialog-cancel"))
        .first()
        .expect("the offer is shown");
    driver.click(
        cancel.center(),
        PointerButton::Primary,
        egui::Modifiers::NONE,
    );
    driver.step();
    assert!(driver.app.file_dialog.is_none());
    let output = driver.step();
    assert!(text_rects(&output, tr("file-dialog-cancel")).is_empty());
    Ok(())
}

#[test]
fn keeping_to_wait_hides_the_offer_until_the_window_is_focused_again() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(8, 6)?);
    driver.app.show_file_dialog = Box::new(|_, _, _| {
        let (sender, answer) = mpsc::channel();
        std::mem::forget(sender);
        Ok(answer)
    });
    driver.step();
    driver.app.execute_command(&driver.ctx, Command::Open);
    driver.run(
        egui::Modifiers::NONE,
        vec![egui::Event::WindowFocused(true)],
    );
    let output = driver.step();
    let keep = *text_rects(&output, tr("file-dialog-wait"))
        .first()
        .expect("the offer is shown");
    driver.click(keep.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
    let output = driver.step();
    assert!(driver.app.file_dialog.is_some());
    assert!(text_rects(&output, tr("file-dialog-cancel")).is_empty());
    driver.run(
        egui::Modifiers::NONE,
        vec![egui::Event::WindowFocused(true)],
    );
    let output = driver.step();
    assert!(!text_rects(&output, tr("file-dialog-cancel")).is_empty());
    Ok(())
}
