//! The menu bar: the selection's commands live in the Edit menu, as in
//! Paint.NET, with no Selection menu of their own.

use super::driver::{TestDriver, text_rects};
use super::*;

fn open_menu(driver: &mut TestDriver, label: &str) -> egui::FullOutput {
    let output = driver.step();
    let rect = *text_rects(&output, label)
        .first()
        .unwrap_or_else(|| panic!("{label} is not shown"));
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step()
}

#[test]
fn the_edit_menu_holds_the_selection_commands() {
    let mut driver = TestDriver::new(Document::new(32, 24).expect("document"));
    let bar = driver.step();
    assert!(
        text_rects(&bar, tr("selection")).is_empty(),
        "no Selection menu"
    );
    let output = open_menu(&mut driver, tr("edit"));
    for command in [
        Command::SelectAll,
        Command::Deselect,
        Command::Invert,
        Command::Fill,
        Command::Erase,
    ] {
        assert!(
            !text_rects(&output, command.label()).is_empty(),
            "{command:?}"
        );
    }
}

#[test]
fn select_all_from_the_edit_menu_selects_the_canvas() {
    let mut driver = TestDriver::new(Document::new(32, 24).expect("document"));
    let output = open_menu(&mut driver, tr("edit"));
    let rect = text_rects(&output, Command::SelectAll.label())[0];
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
    driver.step();
    assert!(driver.app.tab().editor.selection.is_some());
}
