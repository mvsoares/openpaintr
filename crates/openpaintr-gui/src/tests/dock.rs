//! The Layers and History dock: hidden, minimal on hover, and full on click.

use super::*;
use crate::panels::dock::{DockState, LINGER, MINIMAL_WIDTH};

fn hidden_dock() -> io::Result<TestDriver> {
    let mut doc = Document::new(64, 48)?;
    doc.add_layer("Top")?;
    let mut drv = TestDriver::new(doc);
    drv.app.dock.close();
    for _ in 0..3 {
        drv.step();
    }
    Ok(drv)
}

fn state(drv: &TestDriver) -> DockState {
    drv.app.dock.state(drv.ctx.input(|input| input.time))
}

fn hover(drv: &mut TestDriver, pos: egui::Pos2) {
    drv.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(pos)]);
}

/// The centers of the Layers and History buttons.
fn buttons(drv: &TestDriver) -> (egui::Pos2, egui::Pos2) {
    let bar = drv.app.dock.silhouette.expect("dock").bar;
    let x = bar.center().x;
    (
        pos2(x, bar.top() + 6.0 + 16.0),
        pos2(x, bar.top() + 12.0 + 48.0),
    )
}

#[test]
fn hover_shows_the_minimal_bar_until_shortly_after_the_pointer_leaves() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    assert_eq!(state(&drv), DockState::Hidden);
    let (layers, history) = buttons(&drv);
    hover(&mut drv, layers);
    assert_eq!(state(&drv), DockState::Minimal(DockMode::Layers));
    hover(&mut drv, history);
    assert_eq!(state(&drv), DockState::Minimal(DockMode::History));
    // The content bar grows to its width.
    for _ in 0..8 {
        hover(&mut drv, history);
    }
    let silhouette = drv.app.dock.silhouette.unwrap();
    assert!((silhouette.content.width() - MINIMAL_WIDTH).abs() < 0.5);
    assert_eq!(silhouette.content.right(), silhouette.bar.left());
    // Moving onto the content bar keeps it.
    let content = silhouette.content.center();
    hover(&mut drv, content);
    assert_eq!(state(&drv), DockState::Minimal(DockMode::History));
    // Away from both, it stays for the linger time, then goes.
    let away = drv.app.dock.area.left_top() + vec2(20.0, 20.0);
    hover(&mut drv, away);
    assert_eq!(state(&drv), DockState::Minimal(DockMode::History));
    let frames = (LINGER / 0.05).ceil() as usize + 1;
    for _ in 0..frames {
        hover(&mut drv, away);
    }
    assert_eq!(state(&drv), DockState::Hidden);
    Ok(())
}

#[test]
fn a_click_opens_the_full_panel_and_a_click_elsewhere_closes_it_unless_pinned() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    let (layers, history) = buttons(&drv);
    let bar = drv.app.dock.silhouette.unwrap().bar;
    let left = PointerButton::Primary;
    let none = egui::Modifiers::NONE;
    drv.click(layers, left, none);
    assert_eq!(state(&drv), DockState::Full(DockMode::Layers));
    for _ in 0..8 {
        drv.step();
    }
    // It grew from the same bar, to the left.
    let full = drv.app.dock.silhouette.unwrap();
    assert_eq!(full.bar, bar);
    assert!(full.content.width() > 200.0);
    assert!(drv.ctx.read_response(egui::Id::new(LAYERS_ID)).is_some());

    // The other mode replaces it; clicking the open one closes it.
    drv.click(history, left, none);
    assert_eq!(drv.app.dock.open, Some(DockMode::History));
    drv.click(history, left, none);
    assert_eq!(drv.app.dock.open, None);

    // A click on the canvas closes an unpinned panel.
    let canvas = drv
        .ctx
        .read_response(egui::Id::new(CANVAS_ID))
        .expect("canvas")
        .rect
        .center();
    drv.click(layers, left, none);
    drv.click(canvas, left, none);
    assert_eq!(drv.app.dock.open, None);

    // Pinned, it stays; Escape over it closes it.
    drv.click(layers, left, none);
    drv.app
        .dock
        .apply(Some(crate::panels::dock::DockRequest::TogglePin));
    drv.click(canvas, left, none);
    assert_eq!(drv.app.dock.open, Some(DockMode::Layers));
    assert!(drv.app.dock.pinned);
    for _ in 0..8 {
        drv.step();
    }
    let over = drv.app.dock.silhouette.unwrap().content.center();
    hover(&mut drv, over);
    drv.send_key(egui::Key::Escape, none);
    assert_eq!(drv.app.dock.open, None);
    assert!(!drv.app.dock.pinned);
    Ok(())
}

#[test]
fn the_header_pins_unpins_and_closes_the_panel() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    let left = PointerButton::Primary;
    let none = egui::Modifiers::NONE;
    let (layers, _) = buttons(&drv);
    drv.click(layers, left, none);
    for _ in 0..8 {
        drv.step();
    }
    let card = drv
        .ctx
        .read_response(egui::Id::new(LAYERS_ID))
        .expect("layers card")
        .rect;
    // Close is the rightmost of the header, the pin beside it.
    let (close, pin) = (
        card.right_top() + vec2(-13.0, 15.0),
        card.right_top() + vec2(-35.0, 15.0),
    );
    drv.click(pin, left, none);
    assert!(drv.app.dock.pinned);
    drv.click(pin, left, none);
    assert!(!drv.app.dock.pinned);
    assert_eq!(drv.app.dock.open, None);
    drv.click(layers, left, none);
    for _ in 0..8 {
        drv.step();
    }
    drv.click(close, left, none);
    assert_eq!(drv.app.dock.open, None);
    Ok(())
}

#[test]
fn the_minimal_bars_select_layers_and_history_states() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    drv.app.tab_mut().editor.add_layer()?;
    let (layers, history) = buttons(&drv);
    for _ in 0..8 {
        hover(&mut drv, layers);
    }
    assert_eq!(drv.app.tab().editor.selected, 2);
    // Top layer first: the third cell is the bottom layer.
    let content = drv.app.dock.silhouette.unwrap().content;
    let bottom = pos2(content.center().x, content.top() + 6.0 + 40.0 * 2.5);
    drv.click(bottom, PointerButton::Primary, egui::Modifiers::NONE);
    assert_eq!(drv.app.tab().editor.selected, 0);

    assert_eq!(drv.app.tab().editor.undo_len(), 1);
    for _ in 0..8 {
        hover(&mut drv, history);
    }
    // The first icon is the new image: going there undoes the added layer.
    let content = drv.app.dock.silhouette.unwrap().content;
    let first = pos2(content.center().x, content.top() + 6.0 + 20.0);
    drv.click(first, PointerButton::Primary, egui::Modifiers::NONE);
    assert_eq!(drv.app.tab().editor.undo_len(), 0);
    assert_eq!(drv.app.tab().editor.document.layer_count(), 2);
    Ok(())
}

#[test]
fn f6_toggles_the_history_panel_and_f7_opens_the_layers_one() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    drv.press_key(egui::Key::F6);
    assert_eq!(drv.app.dock.open, Some(DockMode::History));
    drv.step();
    drv.press_key(egui::Key::F6);
    assert_eq!(drv.app.dock.open, None);
    drv.step();
    drv.press_key(egui::Key::F7);
    assert_eq!(drv.app.dock.open, Some(DockMode::Layers));
    drv.step();
    assert!(
        drv.ctx
            .memory(|memory| memory.has_focus(egui::Id::new(LAYERS_ID)))
    );
    Ok(())
}

#[test]
fn the_wheel_over_the_dock_leaves_the_image_alone() -> io::Result<()> {
    let mut drv = hidden_dock()?;
    drv.app.dock.show(DockMode::History);
    for _ in 0..8 {
        drv.step();
    }
    let over = drv.app.dock.silhouette.unwrap().content.center();
    let (zoom, offset) = (drv.app.tab().display_zoom, drv.app.tab().view.offset);
    for modifiers in [egui::Modifiers::NONE, egui::Modifiers::CTRL] {
        drv.run(
            modifiers,
            vec![
                egui::Event::PointerMoved(over),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, 120.0),
                    modifiers,
                },
            ],
        );
        for _ in 0..3 {
            drv.step();
        }
    }
    assert_eq!(drv.app.tab().display_zoom, zoom);
    assert_eq!(drv.app.tab().view.offset, offset);
    Ok(())
}
