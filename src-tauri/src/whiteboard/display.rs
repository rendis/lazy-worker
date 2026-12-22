//! Platform-free display geometry and logical coordinate helpers for Whiteboard.
//!
//! All coordinates use logical points with a top-left global desktop origin (primary display top-left = `(0, 0)`,
//! positive Y downward). Negative origins (monitors placed to the left of or above the primary display) and mixed
//! scale factors are first-class.

use serde::{Deserialize, Serialize};

/// Stable opaque identifier of a display reported by the platform adapter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(transparent)]
pub struct DisplayId(pub String);

impl DisplayId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A 2D point in logical points (global desktop space or display-local space depending on context).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// An axis-aligned rectangle in logical points.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    pub fn is_valid(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// True when `point` falls within `[x, x + width)` × `[y, y + height)`.
    /// Also accepts the far edge when `width`/`height` are positive via closed bounds on single-display edge checks.
    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    /// Inclusive containment for edge hits on the outermost screen boundary.
    pub fn contains_inclusive(&self, point: Point) -> bool {
        point.x >= self.x && point.x <= self.right() && point.y >= self.y && point.y <= self.bottom()
    }

    /// Returns a rectangle centered inside `bounds` occupying `fraction` of each axis,
    /// respecting `[min_width, bounds.width]` and `[min_height, bounds.height]`.
    pub fn centered_fraction(bounds: Rect, fraction: f64, min_width: f64, min_height: f64) -> Rect {
        let clamped_fraction = fraction.clamp(0.1, 1.0);
        let width = (bounds.width * clamped_fraction)
            .max(min_width.min(bounds.width))
            .min(bounds.width)
            .round();
        let height = (bounds.height * clamped_fraction)
            .max(min_height.min(bounds.height))
            .min(bounds.height)
            .round();
        let x = bounds.x + ((bounds.width - width) / 2.0).round();
        let y = bounds.y + ((bounds.height - height) / 2.0).round();
        Rect::new(x, y, width.max(1.0), height.max(1.0))
    }

    /// Clamps `self` so it stays completely inside `bounds`, shrinking width/height if larger than `bounds`.
    pub fn clamp_within(self, bounds: Rect, min_width: f64, min_height: f64) -> Rect {
        let max_w = bounds.width.max(1.0);
        let max_h = bounds.height.max(1.0);
        let width = self.width.clamp(min_width.min(max_w), max_w);
        let height = self.height.clamp(min_height.min(max_h), max_h);
        let max_x = (bounds.right() - width).max(bounds.x);
        let max_y = (bounds.bottom() - height).max(bounds.y);
        let x = self.x.clamp(bounds.x, max_x);
        let y = self.y.clamp(bounds.y, max_y);
        Rect::new(x, y, width, height)
    }

    /// Clips a display-local rectangle to `[0, display_width] × [0, display_height]`.
    pub fn clamp_local(self, display_width: f64, display_height: f64, min_size: f64) -> Option<Rect> {
        if !self.is_valid() || display_width <= 0.0 || display_height <= 0.0 {
            return None;
        }
        let x0 = self.x.clamp(0.0, display_width);
        let y0 = self.y.clamp(0.0, display_height);
        let x1 = self.right().clamp(0.0, display_width);
        let y1 = self.bottom().clamp(0.0, display_height);
        let width = x1 - x0;
        let height = y1 - y0;
        let min_dim = min_size.min(display_width).min(display_height);
        if width < min_dim || height < min_dim {
            return None;
        }
        Some(Rect::new(x0, y0, width, height))
    }
}

/// Geometry of a connected monitor in top-left logical desktop points.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayInfo {
    pub id: DisplayId,
    pub name: String,
    /// Full display frame in global desktop logical points.
    pub frame: Rect,
    /// Usable area excluding menu bar / dock in global desktop logical points.
    pub visible_frame: Rect,
    /// Physical backing scale factor (e.g. 1.0, 2.0).
    pub scale: f64,
    pub primary: bool,
}

impl DisplayInfo {
    /// Converts a global desktop point into display-local logical coordinates (`(0, 0)` at display top-left).
    #[cfg(test)]
    pub fn to_local(&self, global: Point) -> Point {
        Point::new(global.x - self.frame.x, global.y - self.frame.y)
    }

    /// Converts a display-local rectangle into global desktop logical coordinates.
    pub fn local_rect_to_global(&self, local: Rect) -> Rect {
        Rect::new(self.frame.x + local.x, self.frame.y + local.y, local.width, local.height)
    }
}

/// Uniform scale + translation that fits marks from a disconnected display into a target display
/// without distorting proportions (`README.md`: explicit reassignment with aspect fit).
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AspectFitTransform {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl AspectFitTransform {
    /// Computes uniform aspect-fit transform mapping `(0..from_w, 0..from_h)` centered inside `(0..to_w, 0..to_h)`.
    pub fn between(from_size: (f64, f64), to_size: (f64, f64)) -> Option<Self> {
        let (fw, fh) = from_size;
        let (tw, th) = to_size;
        if !(fw > 0.0 && fh > 0.0 && tw > 0.0 && th > 0.0) {
            return None;
        }
        let scale = (tw / fw).min(th / fh);
        let offset_x = (tw - fw * scale) / 2.0;
        let offset_y = (th - fh * scale) / 2.0;
        Some(Self { scale, offset_x, offset_y })
    }

    #[cfg(test)]
    pub fn apply_point(self, point: Point) -> Point {
        Point::new(point.x * self.scale + self.offset_x, point.y * self.scale + self.offset_y)
    }
}

/// Finds the connected display containing `point` (strict first, then inclusive boundary fallback).
pub fn display_at_point(displays: &[DisplayInfo], point: Point) -> Option<&DisplayInfo> {
    displays
        .iter()
        .find(|display| display.frame.contains(point))
        .or_else(|| displays.iter().find(|display| display.frame.contains_inclusive(point)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_origin_displays_map_global_and_local_coordinates_without_drift() {
        let left_external = DisplayInfo {
            id: DisplayId::new("display-2"),
            name: "External Left".into(),
            frame: Rect::new(-1920.0, -240.0, 1920.0, 1080.0),
            visible_frame: Rect::new(-1920.0, -215.0, 1920.0, 1055.0),
            scale: 1.0,
            primary: false,
        };
        let primary = DisplayInfo {
            id: DisplayId::new("display-1"),
            name: "Built-in".into(),
            frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
            visible_frame: Rect::new(0.0, 37.0, 1512.0, 900.0),
            scale: 2.0,
            primary: true,
        };
        let list = [primary.clone(), left_external.clone()];

        let hit = display_at_point(&list, Point::new(-100.0, -10.0)).expect("left display");
        assert_eq!(hit.id, left_external.id);
        let local = hit.to_local(Point::new(-100.0, -10.0));
        assert_eq!(local, Point::new(1820.0, 230.0));

        let region = Rect::new(100.0, 50.0, 400.0, 300.0);
        assert_eq!(hit.local_rect_to_global(region), Rect::new(-1820.0, -190.0, 400.0, 300.0));
    }

    #[test]
    fn centered_fraction_starts_floating_board_at_60_percent_clamped_to_visible_area() {
        let visible = Rect::new(-1280.0, 25.0, 1280.0, 775.0);
        let board = Rect::centered_fraction(visible, 0.60, 420.0, 320.0);
        assert_eq!(board.width, 768.0);
        assert_eq!(board.height, 465.0);
        assert!(board.x >= visible.x && board.right() <= visible.right());
        assert!(board.y >= visible.y && board.bottom() <= visible.bottom());

        // Small monitor clamps to available usable area.
        let tiny = Rect::new(0.0, 25.0, 360.0, 280.0);
        let clamped = Rect::centered_fraction(tiny, 0.60, 420.0, 320.0);
        assert_eq!(clamped, tiny);
    }

    #[test]
    fn aspect_fit_transform_preserves_proportions_and_centers_reassigned_work() {
        // Landscape 1920x1080 reassigned onto portrait 1080x1920.
        let fit = AspectFitTransform::between((1920.0, 1080.0), (1080.0, 1920.0)).unwrap();
        assert!((fit.scale - 0.5625).abs() < 1e-9);
        assert!((fit.offset_x - 0.0).abs() < 1e-9);
        assert!((fit.offset_y - 656.25).abs() < 1e-9);

        let top_left = fit.apply_point(Point::new(0.0, 0.0));
        let bottom_right = fit.apply_point(Point::new(1920.0, 1080.0));
        assert!((top_left.x - 0.0).abs() < 1e-9);
        assert!((bottom_right.x - 1080.0).abs() < 1e-9);
        assert!((bottom_right.y - top_left.y - 607.5).abs() < 1e-9);
    }
}
