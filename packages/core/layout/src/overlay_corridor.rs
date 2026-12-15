//! Zero-allocation safe-polygon hover corridor geometry shared by layout, primitives, UI,
//! Skia, and Web cascading menus.

use crate::overlay::{Point, Rect};

const EPS: f32 = 1e-4;

#[inline]
fn cross_2d(a: Point, b: Point, p: Point) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

#[inline]
fn point_in_triangle(p: Point, a: Point, b: Point, c: Point) -> bool {
    if cross_2d(a, b, c).abs() <= EPS {
        return false;
    }
    let (d1, d2, d3) = (cross_2d(a, b, p), cross_2d(b, c, p), cross_2d(c, a, p));
    !((d1 < -EPS || d2 < -EPS || d3 < -EPS) && (d1 > EPS || d2 > EPS || d3 > EPS))
}

#[inline]
fn silhouette_corners(anchor: Point, r: Rect) -> (Point, Point) {
    let tl = Point::new(r.x, r.y);
    let tr = Point::new(r.right(), r.y);
    let br = Point::new(r.right(), r.bottom());
    let bl = Point::new(r.x, r.bottom());
    if anchor.x < r.x {
        if anchor.y < r.y {
            (tr, bl)
        } else if anchor.y > r.bottom() {
            (tl, br)
        } else {
            (tl, bl)
        }
    } else if anchor.x > r.right() {
        if anchor.y < r.y {
            (tl, br)
        } else if anchor.y > r.bottom() {
            (tr, bl)
        } else {
            (tr, br)
        }
    } else if anchor.y < r.y {
        (tl, tr)
    } else {
        (bl, br)
    }
}

/// Safe-triangle hover corridor test for cascading submenus.
pub fn point_in_safe_polygon(cursor: Point, prev_cursor: Point, submenu_rect: Rect) -> bool {
    if !submenu_rect.is_valid()
        || submenu_rect.width <= 0.0
        || submenu_rect.height <= 0.0
        || !cursor.is_finite()
        || !prev_cursor.is_finite()
    {
        return false;
    }
    if submenu_rect.contains_point(cursor) {
        return true;
    }
    if submenu_rect.contains_point(prev_cursor) {
        return false;
    }
    let (c1, c2) = silhouette_corners(prev_cursor, submenu_rect);
    point_in_triangle(cursor, prev_cursor, c1, c2)
}

/// Five-point buffered safe-polygon hover corridor test for cascading submenus and hover cards.
///
/// Expands `target_rect` by `buffer` (>= 0) and widens the `anchor` apex perpendicularly along
/// each silhouette edge's outward normal by `buffer` (plus a small back-cap) so grazing edges
/// or slight human-arc movements near the apex stay inside the corridor. Zero-allocation.
pub fn point_in_buffered_safe_polygon(
    cursor: Point,
    anchor: Point,
    target_rect: Rect,
    buffer: f32,
) -> bool {
    if !target_rect.is_valid()
        || target_rect.width <= 0.0
        || target_rect.height <= 0.0
        || !cursor.is_finite()
        || !anchor.is_finite()
    {
        return false;
    }
    let buf = if buffer.is_finite() && buffer > 0.0 {
        buffer
    } else {
        0.0
    };
    let expanded = Rect::new(
        target_rect.x - buf,
        target_rect.y - buf,
        target_rect.width + buf * 2.0,
        target_rect.height + buf * 2.0,
    );
    if expanded.contains_point(cursor) {
        return true;
    }
    if target_rect.contains_point(anchor) {
        return false;
    }
    if buf <= EPS {
        return point_in_safe_polygon(cursor, anchor, target_rect);
    }

    let poly_rect = if expanded.contains_point(anchor) {
        target_rect
    } else {
        expanded
    };
    let (c1, c2) = silhouette_corners(anchor, poly_rect);
    let mid = Point::new((c1.x + c2.x) * 0.5, (c1.y + c2.y) * 0.5);
    let outward_offset = |corner: Point, other: Point| -> Point {
        let (ex, ey) = (corner.x - anchor.x, corner.y - anchor.y);
        let elen = (ex * ex + ey * ey).sqrt();
        if elen <= EPS {
            return anchor;
        }
        let (mut nx, mut ny) = (-ey / elen, ex / elen);
        if cross_2d(anchor, corner, Point::new(anchor.x + nx, anchor.y + ny))
            * cross_2d(anchor, corner, other)
            > 0.0
        {
            nx = -nx;
            ny = -ny;
        }
        Point::new(anchor.x + nx * buf, anchor.y + ny * buf)
    };
    let a1 = outward_offset(c1, c2);
    let a2 = outward_offset(c2, c1);
    let (vx, vy) = (mid.x - anchor.x, mid.y - anchor.y);
    let len = (vx * vx + vy * vy).sqrt();
    let back = if len > EPS {
        Point::new(
            anchor.x - (vx / len) * (buf * 0.5),
            anchor.y - (vy / len) * (buf * 0.5),
        )
    } else {
        anchor
    };

    point_in_triangle(cursor, back, a1, a2)
        || point_in_triangle(cursor, a1, c1, c2)
        || point_in_triangle(cursor, a1, c2, a2)
}
