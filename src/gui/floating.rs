//! Pixels placed over a layer before they become part of it.

use openpaintr_core::Pixel;

use super::selection::Point;

pub struct Image {
    pub size: Point,
    pub origin: Point,
    pub pixels: Vec<Pixel>,
}

impl Image {
    pub fn clamped_origin(&self, canvas: Point) -> Point {
        if self.origin.0 >= canvas.0 || self.origin.1 >= canvas.1 {
            (0, 0)
        } else {
            self.origin
        }
    }
}
