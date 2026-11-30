//! Golden results of the commands of the former Layers menu, so that moving
//! them to the layers card keeps what each one does.

use super::*;

/// Three distinct layers with the middle one selected.
fn three_layers() -> io::Result<TestDriver> {
    let mut doc = new_document(8, 6)?;
    doc.add_layer("Middle")?;
    doc.add_layer("Top")?;
    for layer in 0..3_u8 {
        for y in 0..6_u8 {
            for x in 0..8_u8 {
                if (x + y + layer) % (layer + 2) == 0 {
                    let value = Pixel([40 * layer + x, 20 * y, 200 - x * y, 255 - 30 * layer]);
                    doc.set_pixel(usize::from(layer), x.into(), y.into(), value)?;
                }
            }
        }
    }
    let mut drv = TestDriver::with_screen(doc, 1120.0, 760.0);
    drv.step();
    drv.app.tab_mut().editor.selected = 1;
    Ok(drv)
}

/// Each layer's name, visibility, and a hash of its pixels, bottom first;
/// then the selected layer and the history.
pub(super) fn layer_fingerprint(app: &App) -> String {
    let editor = &app.tab().editor;
    let document = &editor.document;
    let mut out = String::new();
    for layer in 0..document.layer_count() {
        let meta = document.layer_meta(layer).expect("layer");
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for pixel in document.layer_pixels(layer).expect("pixels") {
            for byte in pixel.0 {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        out += &format!("{}:{}:{hash:016x} ", meta.name, u8::from(meta.visible));
    }
    out += &format!("| {} |", editor.selected);
    for label in editor.history() {
        out += &format!(" {label}");
    }
    out
}

#[test]
fn layer_commands_keep_their_results() -> io::Result<()> {
    use Command::*;
    let cases = [
        (
            AddLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 Layer 4:1:ab0c262759a1d225 | 3 | add-layer",
        ),
        (
            DeleteLayer,
            "Background:1:faf3e7949d954c75 Top:1:cb7a1402a2c54269 | 1 | delete-layer",
        ),
        (
            DuplicateLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Middle (copy):1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 2 | duplicate-layer",
        ),
        (
            MergeLayerDown,
            "Background:1:fbccf6e765e4eb25 Top:1:cb7a1402a2c54269 | 0 | merge-layer-down",
        ),
        (
            MoveLayerTop,
            "Background:1:faf3e7949d954c75 Top:1:cb7a1402a2c54269 Middle:1:bfde0896d5fd2811 | 2 | layer-to-top",
        ),
        (
            MoveLayerUp,
            "Background:1:faf3e7949d954c75 Top:1:cb7a1402a2c54269 Middle:1:bfde0896d5fd2811 | 2 | layer-up",
        ),
        (
            MoveLayerDown,
            "Middle:1:bfde0896d5fd2811 Background:1:faf3e7949d954c75 Top:1:cb7a1402a2c54269 | 0 | layer-down",
        ),
        (
            MoveLayerBottom,
            "Middle:1:bfde0896d5fd2811 Background:1:faf3e7949d954c75 Top:1:cb7a1402a2c54269 | 0 | layer-to-bottom",
        ),
        (
            GoTopLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 2 |",
        ),
        (
            GoUpLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 2 |",
        ),
        (
            GoDownLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 0 |",
        ),
        (
            GoBottomLayer,
            "Background:1:faf3e7949d954c75 Middle:1:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 0 |",
        ),
        (
            ToggleLayer,
            "Background:1:faf3e7949d954c75 Middle:0:bfde0896d5fd2811 Top:1:cb7a1402a2c54269 | 1 | visibility",
        ),
        (
            FlipLayerX,
            "Background:1:faf3e7949d954c75 Middle:1:37c6067c1eadffd9 Top:1:cb7a1402a2c54269 | 1 | flip-horizontal",
        ),
        (
            FlipLayerY,
            "Background:1:faf3e7949d954c75 Middle:1:f617f32935036101 Top:1:cb7a1402a2c54269 | 1 | flip-vertical",
        ),
        (
            RotateLayerHalf,
            "Background:1:faf3e7949d954c75 Middle:1:c8875a2d1a707f39 Top:1:cb7a1402a2c54269 | 1 | rotate-half",
        ),
    ];
    let mut actual = Vec::new();
    for (command, _) in &cases {
        let mut drv = three_layers()?;
        let ctx = drv.ctx.clone();
        drv.app.execute_command(&ctx, *command);
        actual.push(format!("{command:?}: {}", layer_fingerprint(&drv.app)));
    }
    let expected: Vec<String> = cases
        .iter()
        .map(|(command, fingerprint)| format!("{command:?}: {fingerprint}"))
        .collect();
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn layer_commands_that_open_something_keep_doing_so() -> io::Result<()> {
    let mut drv = three_layers()?;
    let ctx = drv.ctx.clone();
    drv.app.execute_command(&ctx, Command::LayerProperties);
    assert_eq!(drv.app.layer_dialog.as_ref().map(|d| d.layer), Some(1));

    let mut drv = three_layers()?;
    drv.app.execute_command(&ctx, Command::RotateZoom);
    let transform = drv
        .app
        .tab()
        .session
        .as_ref()
        .and_then(ActiveSession::as_transform);
    assert!(transform.is_some_and(|t| t.target == TransformTarget::Layer));
    Ok(())
}
