//! The About command opens the Credits window, whose names and licenses open in
//! the web browser.

use crate::credits::{license_page, packages};

use super::*;

/// The text drawn in a frame, with where it is.
fn texts(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    fn collect(shape: &egui::Shape, found: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(text) => {
                // Where the glyphs are: a wrapped line may begin further left.
                let center = text
                    .galley
                    .mesh_bounds
                    .translate(text.pos.to_vec2())
                    .center();
                found.push((text.galley.text().to_owned(), center));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

#[test]
fn about_shows_the_credits_with_links_to_pages_and_licenses() -> io::Result<()> {
    let mut driver = TestDriver::new(Document::new(32, 24)?);
    driver.step();
    assert!(
        texts(&driver.step())
            .iter()
            .any(|(text, _)| text == tr("help")),
        "no help menu"
    );
    driver.app.renderer = crate::renderer::ActiveRenderer {
        interface: "Vulkan",
        device: Some("Test card".into()),
    };
    let context = driver.ctx.clone();
    driver.app.execute_command(&context, Command::About);
    let mut output = driver.step();
    // Until the layout of the window settles.
    for _ in 0..30 {
        output = driver.step();
    }
    let shown = texts(&output);
    for expected in [
        tr("credits"),
        tr("credits-intro"),
        &i18n::format("credits-renderer", &[&"Vulkan · Test card"]),
        "egui and eframe",
        "JFLib",
        "MIT",
    ] {
        assert!(
            shown.iter().any(|(text, _)| text == expected),
            "{expected} missing from {shown:?}"
        );
    }
    // A click on a license asks the system to open its page.
    let at = shown
        .iter()
        .find(|(text, _)| text == "MIT")
        .expect("license")
        .1;
    driver.run(egui::Modifiers::NONE, vec![egui::Event::PointerMoved(at)]);
    driver.step();
    let mut opened = Vec::new();
    for pressed in [true, false] {
        let output = driver.run(
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        opened.extend(output.platform_output.commands.into_iter().filter_map(
            |command| match command {
                egui::OutputCommand::OpenUrl(url) => Some(url.url),
                _ => None,
            },
        ));
    }
    assert_eq!(opened, [license_page("MIT")]);
    // The window blocks the editor and closes with Escape.
    assert!(driver.app.credits_open);
    driver.press_key(egui::Key::Escape);
    driver.step();
    assert!(!driver.app.credits_open);
    assert!(packages().count() > 100);
    Ok(())
}
