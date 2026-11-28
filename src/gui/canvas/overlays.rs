//! What is painted over the canvas: selections, outlines, and guides.

use crate::gui::App;
use crate::gui::selection::{Point, Region, Selection, Shape};
use crate::gui::session::rectangle_outline;
use eframe::egui;
use eframe::egui::{Color32, Rect, Vec2, vec2};

pub(in crate::gui) fn paint_dashed_line(painter: &egui::Painter, points: &[egui::Pos2]) {
    painter.add(egui::Shape::line(
        points.to_vec(),
        egui::Stroke::new(2.0_f32, Color32::BLACK),
    ));
    painter.extend(egui::Shape::dashed_line(
        points,
        egui::Stroke::new(1.0_f32, Color32::WHITE),
        4.0,
        4.0,
    ));
}

pub(in crate::gui) fn paint_selection_overlay(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    size: Point,
    selection: &Selection,
) {
    let clip = painter.clip_rect();
    let from = (clip.min - canvas.min) / zoom;
    let to = (clip.max - canvas.min) / zoom;
    let start = (from.x.floor() as u32, from.y.floor() as u32);
    let end = (
        (to.x.ceil() as u32).min(size.0),
        (to.y.ceil() as u32).min(size.1),
    );
    let stride = (2.0 / zoom).ceil().max(1.0) as u32;

    match &selection.region {
        Region::Shape(shape, (min, max)) => {
            let bounds = Rect::from_min_max(
                canvas.min + zoom * vec2(min.0 as f32, min.1 as f32),
                canvas.min + zoom * vec2(max.0 as f32 + 1.0, max.1 as f32 + 1.0),
            );
            let stride = (1.0 / zoom).ceil().max(1.0) as u32;
            if selection.inverted {
                paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            } else if *shape == Shape::Rectangle {
                painter.rect_filled(bounds, 0, selection_tint(255 / 3));
            } else {
                // Restrict ellipse coverage sampling to its visible bounds.
                let start = (start.0.max(min.0), start.1.max(min.1));
                let end = (end.0.min(max.0 + 1), end.1.min(max.1 + 1));
                paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            }
            match shape {
                Shape::Rectangle => paint_dashed_line(painter, &rectangle_outline(bounds)),
                Shape::Ellipse => {
                    let points = (0..=96)
                        .map(|step| {
                            let angle = std::f32::consts::TAU * step as f32 / 96.0;
                            bounds.center() + Vec2::angled(angle) * (bounds.size() * 0.5)
                        })
                        .collect::<Vec<_>>();
                    paint_dashed_line(painter, &points);
                }
            }
        }
        Region::Mask(_) => {
            paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            for y in (start.1..end.1).step_by(stride as usize) {
                for x in (start.0..end.0).step_by(stride as usize) {
                    let here = selection.contains((x, y));
                    let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
                    let cell = vec2(
                        (size.0 - x).min(stride) as f32,
                        (size.1 - y).min(stride) as f32,
                    ) * zoom;
                    let color = if (x / stride + y / stride).is_multiple_of(2) {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    };
                    let stroke = egui::Stroke::new(1.0_f32, color);
                    if (x >= stride && selection.contains((x - stride, y))) != here {
                        painter.line_segment([top_left, top_left + vec2(0.0, cell.y)], stroke);
                    }
                    if (y >= stride && selection.contains((x, y - stride))) != here {
                        painter.line_segment([top_left, top_left + vec2(cell.x, 0.0)], stroke);
                    }
                    if here && x.saturating_add(stride) >= size.0 {
                        let right = top_left + vec2(cell.x, 0.0);
                        painter.line_segment([right, right + vec2(0.0, cell.y)], stroke);
                    }
                    if here && y.saturating_add(stride) >= size.1 {
                        let bottom = top_left + vec2(0.0, cell.y);
                        painter.line_segment([bottom, bottom + vec2(cell.x, 0.0)], stroke);
                    }
                }
            }
        }
    }
    if selection.inverted {
        let rect = canvas.shrink(1.0);
        if rect.is_positive() {
            paint_dashed_line(painter, &rectangle_outline(rect));
        }
    }
}

pub(in crate::gui) fn selection_tint(opacity: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(105, 80, 230, opacity)
}

pub(in crate::gui) fn paint_selection_coverage(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    (start, end): (Point, Point),
    stride: u32,
    selection: &Selection,
) {
    let mut mesh = egui::Mesh::default();
    for y in (start.1..end.1).step_by(stride as usize) {
        let mut x = start.0;
        while x < end.0 {
            let opacity = selection.coverage_u8((x, y)).div_ceil(3);
            let mut next = x.saturating_add(stride);
            while next < end.0 && selection.coverage_u8((next, y)).div_ceil(3) == opacity {
                next = next.saturating_add(stride);
            }
            if opacity > 0 {
                let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
                let bottom_right = canvas.min
                    + zoom
                        * vec2(
                            next.min(end.0) as f32,
                            y.saturating_add(stride).min(end.1) as f32,
                        );
                mesh.add_colored_rect(
                    Rect::from_min_max(top_left, bottom_right),
                    selection_tint(opacity),
                );
            }
            x = next;
        }
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

impl App {
    pub(in crate::gui) fn paint_canvas_guides(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        zoom: f32,
        size: Point,
    ) {
        let tab = self.tab();
        if let Some(selection) = tab.editor.selection.as_ref() {
            paint_selection_overlay(painter, rect, zoom, size, selection);
        }
        tab.view
            .guides(ui, rect, zoom, tab.editor.document.resolution_dpi());
    }
}
