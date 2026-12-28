//! Cell geometry: the bridge between logical widget bounds and the
//! terminal grid. `cell_at` is deliberately unclamped — drags leave the
//! grid and the C ABI accepts out-of-range coordinates.

use iced::{Point, Rectangle};

/// Size of one terminal cell in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellMetrics {
    pub width: f32,
    pub height: f32,
}

/// Grid cell under a point, floored and **unclamped** (may be negative).
pub fn cell_at(bounds: Rectangle, m: CellMetrics, p: Point) -> (i32, i32) {
    (
        ((p.x - bounds.x) / m.width).floor() as i32,
        ((p.y - bounds.y) / m.height).floor() as i32,
    )
}

/// Logical rectangle of one cell.
pub fn cell_rect(bounds: Rectangle, m: CellMetrics, column: u16, row: u16) -> Rectangle {
    Rectangle {
        x: bounds.x + f32::from(column) * m.width,
        y: bounds.y + f32::from(row) * m.height,
        width: m.width,
        height: m.height,
    }
}

/// Whole cells that fit in the bounds, floored, at least 1×1.
pub fn grid_size(bounds: Rectangle, m: CellMetrics) -> (u16, u16) {
    (
        (bounds.width / m.width).floor().max(1.0) as u16,
        (bounds.height / m.height).floor().max(1.0) as u16,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Rectangle {
        Rectangle {
            x: 10.0,
            y: 20.0,
            width: 800.0,
            height: 600.0,
        }
    }

    fn metrics() -> CellMetrics {
        CellMetrics {
            width: 8.0,
            height: 16.0,
        }
    }

    #[test]
    fn cell_at_floors_inside() {
        // (38-10)/8 = 3.5 -> 3 ; (55-20)/16 = 2.1875 -> 2
        assert_eq!(cell_at(bounds(), metrics(), Point::new(38.0, 55.0)), (3, 2));
        // exact cell origin
        assert_eq!(cell_at(bounds(), metrics(), Point::new(10.0, 20.0)), (0, 0));
    }

    #[test]
    fn cell_at_negative_outside() {
        let (c, r) = cell_at(bounds(), metrics(), Point::new(5.0, 10.0));
        assert!(c < 0 && r < 0, "expected negative, got ({c}, {r})");
        assert_eq!((c, r), (-1, -1));
    }

    #[test]
    fn cell_rect_positions() {
        let rect = cell_rect(bounds(), metrics(), 3, 2);
        assert_eq!(rect.x, 10.0 + 3.0 * 8.0);
        assert_eq!(rect.y, 20.0 + 2.0 * 16.0);
        assert_eq!((rect.width, rect.height), (8.0, 16.0));
    }

    #[test]
    fn grid_size_floored_at_least_one() {
        assert_eq!(grid_size(bounds(), metrics()), (100, 37));
        let tiny = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        assert_eq!(grid_size(tiny, metrics()), (1, 1));
    }
}
