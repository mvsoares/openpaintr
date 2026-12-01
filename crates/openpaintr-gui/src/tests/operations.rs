//! Adjustments and effects reach the interface only through the operation
//! registry: a test entry, named nowhere but here, appears in the menus,
//! the shortcuts, Repeat, and its previewed session.

use std::{io, sync::Arc, time::Duration};

use super::driver::{TestDriver, text_rects};
use super::*;
use crate::operations::{
    ControlKind, ControlSpec, DefaultShortcuts, DialogKind, Operation, OperationContext,
    OperationDescriptor, OperationId, OperationKind, OperationProvider, Origin, ParamBag,
    ParamValue, Registry as Operations, TileView, UiNode, UiSchema,
};
use crate::shortcuts::OperationAction;

/// Sets the red channel to `amount` of full.
struct Tint {
    descriptor: OperationDescriptor,
    schema: UiSchema,
}

impl Tint {
    fn not_repeatable() -> Self {
        let mut tint = Self::new();
        tint.descriptor.supports_repeat = false;
        tint
    }

    fn new() -> Self {
        Self {
            descriptor: OperationDescriptor {
                id: OperationId::new("org.example.tint"),
                label_key: "test-tint",
                kind: OperationKind::Effect,
                category_key: Some("test-category".into()),
                shortcut_action: Some("org.example.tint".into()),
                shortcuts: DefaultShortcuts {
                    paint_net: vec!["Ctrl+Alt+Shift+T".into()],
                    adobe: Vec::new(),
                },
                dialog: DialogKind::Schema,
                supports_repeat: true,
            },
            schema: UiSchema {
                nodes: vec![UiNode::Control(ControlSpec {
                    key: "amount".into(),
                    label_key: "test-amount".into(),
                    enabled_if: None,
                    kind: ControlKind::Float {
                        min: 0.0,
                        max: 1.0,
                        default: 0.5,
                        decimals: 2,
                    },
                })],
            },
        }
    }
}

impl Operation for Tint {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn schema(&self) -> &UiSchema {
        &self.schema
    }

    fn render_tile(
        &self,
        _: &OperationContext,
        params: &ParamBag,
        _: Option<&[u8]>,
        src: &TileView<'_>,
        out: &mut [Pixel],
    ) -> io::Result<()> {
        let red = (params.float("amount").unwrap_or(0.0) * 255.0).round() as u8;
        for (out, pixel) in out.iter_mut().zip(src.pixels) {
            *out = Pixel([red, pixel.0[1], pixel.0[2], pixel.0[3]]);
        }
        Ok(())
    }
}

struct TestProvider;

impl OperationProvider for TestProvider {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Tint::new())]
    }
}

fn gray_document() -> Document {
    let mut document = Document::new(64, 48).expect("document");
    document
        .layer_pixels_mut(0)
        .expect("layer")
        .fill(Pixel([40, 80, 120, 255]));
    document
}

/// A driver whose registry also holds the test entry.
fn driver() -> TestDriver {
    driver_with(&TestProvider)
}

fn driver_with(provider: &dyn OperationProvider) -> TestDriver {
    let mut driver = TestDriver::new(gray_document());
    let mut operations = Operations::builtin();
    assert!(operations.add(provider, Origin::External).is_empty());
    driver.app.shortcuts = Shortcuts::with_operations(OperationAction::from_registry(&operations));
    driver.app.operations = Arc::new(operations);
    driver.step();
    driver
}

fn ctrl_alt_shift() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        alt: true,
        shift: true,
        ..egui::Modifiers::NONE
    }
}

fn ctrl_shift() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..egui::Modifiers::NONE
    }
}

fn first_pixel(driver: &TestDriver) -> Pixel {
    driver.app.tab().editor.active_pixels().expect("layer")[0]
}

/// Steps frames until the session's preview has rendered.
fn wait_for_preview(driver: &mut TestDriver) {
    for _ in 0..400 {
        driver.step();
        match &driver.app.tab().session {
            Some(ActiveSession::Operation(session)) if !session.rendering() => return,
            Some(ActiveSession::Operation(_)) => std::thread::sleep(Duration::from_millis(5)),
            _ => panic!("no operation session"),
        }
    }
    panic!("the preview never finished");
}

fn click_text(driver: &mut TestDriver, text: &str) {
    let output = driver.step();
    let rect = *text_rects(&output, text)
        .first()
        .unwrap_or_else(|| panic!("{text} is not shown"));
    driver.click(rect.center(), PointerButton::Primary, egui::Modifiers::NONE);
}

#[test]
fn the_menus_list_registry_entries_by_kind_and_category() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    let output = driver.step();
    assert!(!text_rects(&output, tr("invert-colors")).is_empty());
    assert!(!text_rects(&output, tr("invert-alpha")).is_empty());
    assert!(text_rects(&output, "test-category").is_empty());

    driver.press_key(egui::Key::Escape);
    click_text(&mut driver, tr("effects"));
    let output = driver.step();
    assert!(!text_rects(&output, "test-category").is_empty());
    assert!(!text_rects(&output, tr("repeat-operation")).is_empty());
}

#[test]
fn a_menu_entry_without_dialog_applies_at_once() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    click_text(&mut driver, tr("invert-colors"));
    driver.step();
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["invert-colors"]
    );
    assert!(driver.app.tab().session.is_none());
}

#[test]
fn shortcuts_run_entries_and_repeat_applies_the_last_again() {
    let mut driver = driver();
    driver.send_key(egui::Key::I, ctrl_shift());
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    driver.send_key(
        egui::Key::F,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..egui::Modifiers::NONE
        },
    );
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["invert-colors", "invert-colors"]
    );
}

#[test]
fn an_entry_with_a_schema_previews_then_commits_one_entry() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    // The default amount is previewed; the layer itself is untouched.
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("no session");
    };
    let size = (64, 48);
    assert_eq!(
        session.region(size, ((0, 0), (0, 0))).unwrap(),
        [Pixel([128, 80, 120, 255])]
    );
    session.params.set("amount", ParamValue::Float(1.0));
    let ctx = driver.ctx.clone();
    session.start_render(&ctx);
    wait_for_preview(&mut driver);
    let Some(ActiveSession::Operation(session)) = &driver.app.tab().session else {
        panic!("no session");
    };
    assert_eq!(
        session.region(size, ((0, 0), (0, 0))).unwrap(),
        [Pixel([255, 80, 120, 255])]
    );

    click_text(&mut driver, tr("ok"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([255, 80, 120, 255]));
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["test-tint"]
    );
    let last = driver.app.last_operation.clone().expect("remembered");
    assert_eq!(last.params.float("amount"), Some(1.0));
}

#[test]
fn cancelling_the_dialog_leaves_the_layer_and_history_alone() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("cancel"));
    driver.step();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(driver.app.tab().editor.history().count(), 0);
    assert!(driver.app.last_operation.is_none());
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..egui::Modifiers::NONE
    }
}

/// Opens the test entry, raises its amount to full, and confirms.
fn tint_fully(driver: &mut TestDriver) {
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(driver);
    let ctx = driver.ctx.clone();
    let Some(ActiveSession::Operation(session)) = &mut driver.app.tab_mut().session else {
        panic!("no session");
    };
    session.params.set("amount", ParamValue::Float(1.0));
    session.start_render(&ctx);
    wait_for_preview(driver);
    click_text(driver, tr("ok"));
    driver.step();
}

#[test]
fn repeat_applies_a_package_entry_with_its_parameters() {
    let mut driver = driver();
    tint_fully(&mut driver);
    click_text(&mut driver, tr("effects"));
    let output = driver.step();
    let label = i18n::format("repeat-operation-named", &[&"test-tint"]);
    assert!(!text_rects(&output, &label).is_empty(), "{label}");
    driver.press_key(egui::Key::Escape);
    driver.app.tab_mut().editor.undo().expect("undo");
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    driver.send_key(egui::Key::F, ctrl());
    assert!(driver.app.tab().session.is_none(), "Repeat opens no dialog");
    assert_eq!(first_pixel(&driver), Pixel([255, 80, 120, 255]));
}

struct NotRepeatable;

impl OperationProvider for NotRepeatable {
    fn entries(&self) -> Vec<Arc<dyn Operation>> {
        vec![Arc::new(Tint::not_repeatable())]
    }
}

#[test]
fn entries_that_refuse_repeat_leave_the_previous_target() {
    let mut driver = driver_with(&NotRepeatable);
    driver.send_key(egui::Key::I, ctrl_shift());
    tint_fully(&mut driver);
    assert_eq!(first_pixel(&driver), Pixel([255, 175, 135, 255]));
    let last = driver.app.last_operation.clone().expect("remembered");
    assert_eq!(last.id.as_str(), "openpaintr.invert_colors");
}

#[test]
fn closing_the_document_with_the_dialog_open_applies_nothing() {
    let mut driver = driver();
    driver.send_key(egui::Key::T, ctrl_alt_shift());
    wait_for_preview(&mut driver);
    driver.app.commit_active_session();
    assert!(driver.app.tab().session.is_none());
    assert_eq!(first_pixel(&driver), Pixel([40, 80, 120, 255]));
    assert_eq!(driver.app.tab().editor.history().count(), 0);
}

#[test]
fn shortcuts_run_entries_while_the_layers_panel_has_focus() {
    let mut driver = driver();
    driver.press_key(egui::Key::F7);
    assert!(driver.app.layers_clicked);
    driver.send_key(egui::Key::I, ctrl_shift());
    assert_eq!(first_pixel(&driver), Pixel([215, 175, 135, 255]));
    assert!(driver.app.layers_clicked, "the panel keeps the keyboard");
}

#[test]
fn the_adjustments_menu_lists_the_native_adjustments_in_order() {
    let mut driver = driver();
    click_text(&mut driver, tr("adjustments"));
    let output = driver.step();
    let labels = [
        tr("auto-level").to_owned(),
        tr("black-and-white").to_owned(),
        format!("{}…", tr("brightness-contrast")),
        format!("{}…", tr("exposure")),
        format!("{}…", tr("hue-saturation")),
        tr("invert-alpha").to_owned(),
        tr("invert-colors").to_owned(),
        format!("{}…", tr("posterize")),
        format!("{}…", tr("sepia")),
        format!("{}…", tr("temperature-tint")),
    ];
    let tops: Vec<f32> = labels
        .iter()
        .map(|label| {
            text_rects(&output, label)
                .first()
                .unwrap_or_else(|| panic!("{label} is not shown"))
                .top()
        })
        .collect();
    assert!(tops.windows(2).all(|pair| pair[0] < pair[1]), "{tops:?}");
}

#[test]
fn sepia_from_its_dialog_matches_the_engine() {
    let mut driver = driver();
    driver.send_key(egui::Key::E, ctrl_shift());
    wait_for_preview(&mut driver);
    click_text(&mut driver, tr("ok"));
    driver.step();
    let expected = crate::operations::adjustments::sepia(Pixel([40, 80, 120, 255]), 0.5);
    assert_eq!(first_pixel(&driver), expected);
    assert_eq!(
        driver.app.tab().editor.history().collect::<Vec<_>>(),
        ["sepia"]
    );
}

#[test]
fn linked_controls_take_the_value_just_set() {
    use crate::operation_ui::link;
    let registry = Operations::builtin();
    let posterize = registry.get("openpaintr.posterize").expect("registered");
    let UiNode::Linked { children, .. } = &posterize.schema().nodes[0] else {
        panic!("posterize links its channels");
    };
    let before = posterize.schema().defaults();
    let mut params = before.clone();
    params.set("green", ParamValue::Int(5));
    link(children, &before, &mut params);
    for channel in ["red", "green", "blue", "alpha"] {
        assert_eq!(params.int(channel), Some(5), "{channel}");
    }
    assert_eq!(
        params.bool("red_on"),
        Some(true),
        "checkboxes are not linked"
    );
}
