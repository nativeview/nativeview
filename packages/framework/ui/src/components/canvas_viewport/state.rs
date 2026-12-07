//! Pure, zero-allocation 2D camera math and frustum spatial culling for [`super::InfiniteCanvas`].
//!
//! Coordinates follow the exact compositor convention of
//! `Transform2D::translate(pan_x, pan_y).with_scale(zoom).with_origin(0.0, 0.0)`:
//! - `screen_x = world_x * zoom + pan_x`
//! - `screen_y = world_y * zoom + pan_y`
//! - `world_x = (screen_x - pan_x) / zoom`
//! - `world_y = (screen_y - pan_y) / zoom`

use nativeview_tables::Transform2D;

/// Default minimum zoom multiplier (`5%`).
pub const DEFAULT_MIN_ZOOM: f32 = 0.05;

/// Default maximum zoom multiplier (`3200%`).
pub const DEFAULT_MAX_ZOOM: f32 = 32.0;

/// Default keyboard arrow pan distance in logical viewport pixels.
pub const DEFAULT_KEYBOARD_PAN_STEP: f32 = 48.0;

/// Default multiplicative zoom step for keyboard `+`/`-` actions.
pub const DEFAULT_KEYBOARD_ZOOM_FACTOR: f32 = 1.25;

/// Default exponential sensitivity applied to wheel `delta_y` when zooming.
pub const DEFAULT_WHEEL_ZOOM_SENSITIVITY: f32 = 0.0025;

const FLOAT_EPS: f32 = 1e-6;
const MIN_POSITIVE_ZOOM: f32 = 1e-4;

#[inline]
pub(super) fn finite_or(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// 2D point in either world coordinates or viewport-local screen coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CanvasPoint {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}

impl CanvasPoint {
    /// Creates a new [`CanvasPoint`] sanitizing non-finite values to `0.0`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
        }
    }
}

/// Axis-aligned rectangle in world or screen space with non-negative extents.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CanvasRect {
    /// Left edge coordinate.
    pub x: f32,
    /// Top edge coordinate.
    pub y: f32,
    /// Non-negative horizontal width.
    pub width: f32,
    /// Non-negative vertical height.
    pub height: f32,
}

impl CanvasRect {
    /// Creates a [`CanvasRect`], clamping negative/non-finite dimensions to `0.0`.
    #[inline]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x: finite_or(x, 0.0),
            y: finite_or(y, 0.0),
            width: finite_or(width, 0.0).max(0.0),
            height: finite_or(height, 0.0).max(0.0),
        }
    }

    /// Creates a [`CanvasRect`] spanning `[min_x, max_x] x [min_y, max_y]`.
    #[inline]
    pub fn from_bounds(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Self {
        let x0 = finite_or(min_x, 0.0);
        let y0 = finite_or(min_y, 0.0);
        let x1 = finite_or(max_x, x0);
        let y1 = finite_or(max_y, y0);
        let left = x0.min(x1);
        let top = y0.min(y1);
        Self {
            x: left,
            y: top,
            width: (x0.max(x1) - left).max(0.0),
            height: (y0.max(y1) - top).max(0.0),
        }
    }

    /// Left edge (`x`).
    #[inline] pub const fn min_x(self) -> f32 { self.x }
    /// Top edge (`y`).
    #[inline] pub const fn min_y(self) -> f32 { self.y }
    /// Right edge (`x + width`).
    #[inline] pub const fn max_x(self) -> f32 { self.x + self.width }
    /// Bottom edge (`y + height`).
    #[inline] pub const fn max_y(self) -> f32 { self.y + self.height }
    /// Geometric midpoint of the rectangle.
    #[inline] pub fn center(self) -> CanvasPoint {
        CanvasPoint::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }
    /// Returns `true` when any coordinate or extent is non-finite or either dimension is `<= 0.0`.
    #[inline]
    pub fn is_empty(self) -> bool {
        !(self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0)
    }

    /// Expands all four sides outward by `margin` (negative or non-finite margins clamp to `0.0`).
    #[inline]
    pub fn expanded(self, margin: f32) -> Self {
        if !(self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite())
        {
            return self;
        }
        let m = finite_or(margin, 0.0).max(0.0);
        let x = self.x - m;
        let y = self.y - m;
        let width = self.width.max(0.0) + 2.0 * m;
        let height = self.height.max(0.0) + 2.0 * m;
        if x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite() {
            Self { x, y, width, height }
        } else {
            self
        }
    }

    /// Returns `true` if `self` and `other` share any overlapping area or touching boundary.
    #[inline]
    pub fn intersects(self, other: Self) -> bool {
        let ok = self.x.is_finite() && self.y.is_finite() && self.width.is_finite() && self.height.is_finite()
            && other.x.is_finite() && other.y.is_finite() && other.width.is_finite() && other.height.is_finite();
        ok && self.x <= other.x + other.width.max(0.0)
            && self.x + self.width.max(0.0) >= other.x
            && self.y <= other.y + other.height.max(0.0)
            && self.y + self.height.max(0.0) >= other.y
    }

    /// Returns `true` when `point` falls within `[min_x, max_x] x [min_y, max_y]`.
    #[inline]
    pub fn contains_point(self, point: CanvasPoint) -> bool {
        point.x >= self.x && point.x <= self.max_x() && point.y >= self.y && point.y <= self.max_y()
    }

    /// Returns the smallest bounding rectangle covering both `self` and `other`.
    #[inline]
    pub fn union(self, other: Self) -> Self {
        Self::from_bounds(
            self.min_x().min(other.min_x()),
            self.min_y().min(other.min_y()),
            self.max_x().max(other.max_x()),
            self.max_y().max(other.max_y()),
        )
    }
}

/// Trait implemented by spatial items that expose an axis-aligned world-space [`CanvasRect`].
pub trait HasCanvasBounds {
    /// Returns this item's world-space bounding rectangle.
    fn canvas_bounds(&self) -> CanvasRect;
}

impl HasCanvasBounds for CanvasRect {
    #[inline] fn canvas_bounds(&self) -> CanvasRect { *self }
}

impl<T: HasCanvasBounds + ?Sized> HasCanvasBounds for &T {
    #[inline] fn canvas_bounds(&self) -> CanvasRect { (**self).canvas_bounds() }
}

/// Keyed spatial item placed on an [`super::InfiniteCanvas`] at world-space [`Self::bounds`].
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasItem<K> {
    /// Stable unique key identifying this item across pan/zoom reconciliation.
    pub key: K,
    /// Item position and size in world coordinates.
    pub bounds: CanvasRect,
}

impl<K> CanvasItem<K> {
    /// Creates a new [`CanvasItem`] with key `key` and world-space `bounds`.
    #[inline] pub const fn new(key: K, bounds: CanvasRect) -> Self { Self { key, bounds } }
}

impl<K> HasCanvasBounds for CanvasItem<K> {
    #[inline] fn canvas_bounds(&self) -> CanvasRect { self.bounds }
}

/// Action reported by [`CanvasCamera::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasKeyAction {
    /// Key was not handled by the canvas camera.
    None,
    /// Camera pan offset changed.
    Panned,
    /// Camera zoom changed.
    Zoomed,
    /// Camera reset to origin (`pan = (0, 0)`, `zoom = 1.0`).
    Reset,
}

/// Pure 2D pan/zoom camera state with frustum culling and minimap projection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasCamera {
    /// Horizontal translation in viewport logical pixels.
    pub pan_x: f32,
    /// Vertical translation in viewport logical pixels.
    pub pan_y: f32,
    /// Uniform zoom scale (`1.0` = 100%).
    pub zoom: f32,
    /// Minimum allowed zoom scale (strictly positive).
    pub min_zoom: f32,
    /// Maximum allowed zoom scale (`>= min_zoom`).
    pub max_zoom: f32,
    /// Viewport width in logical pixels.
    pub viewport_width: f32,
    /// Viewport height in logical pixels.
    pub viewport_height: f32,
}

/// Alias matching the [`super::InfiniteCanvas`] component state naming convention.
pub type InfiniteCanvasState = CanvasCamera;

impl Default for CanvasCamera {
    #[inline]
    fn default() -> Self {
        Self::new(800.0, 600.0)
    }
}

impl CanvasCamera {
    /// Creates a camera centered at origin with `zoom = 1.0` for a `(viewport_width, viewport_height)` viewport.
    #[inline]
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            min_zoom: DEFAULT_MIN_ZOOM,
            max_zoom: DEFAULT_MAX_ZOOM,
            viewport_width: finite_or(viewport_width, 0.0).max(0.0),
            viewport_height: finite_or(viewport_height, 0.0).max(0.0),
        }
    }

    /// Sets the initial pan offset in logical viewport pixels.
    #[inline] pub fn with_pan(mut self, pan_x: f32, pan_y: f32) -> Self {
        self.pan_x = finite_or(pan_x, self.pan_x);
        self.pan_y = finite_or(pan_y, self.pan_y);
        self
    }

    /// Returns sanitized `(min_zoom, max_zoom)` guaranteed finite with
    /// `MIN_POSITIVE_ZOOM <= min <= max`, preventing `.clamp(...)` panics even if public fields
    /// were mutated directly to `NaN` or `min_zoom > max_zoom`.
    #[inline]
    pub fn zoom_bounds(&self) -> (f32, f32) {
        let min_z = finite_or(self.min_zoom, DEFAULT_MIN_ZOOM).max(MIN_POSITIVE_ZOOM);
        let max_z = finite_or(self.max_zoom, DEFAULT_MAX_ZOOM).max(min_z);
        (min_z, max_z)
    }

    /// Sets the initial zoom clamped into sanitized `[min_zoom, max_zoom]`.
    #[inline]
    pub fn with_zoom(mut self, zoom: f32) -> Self {
        if zoom.is_finite() && zoom > 0.0 {
            let (min_z, max_z) = self.zoom_bounds();
            self.zoom = zoom.clamp(min_z, max_z);
        }
        self
    }

    /// Configures `[min_zoom, max_zoom]` bounds (sanitizing invalid inputs) and clamps current zoom.
    #[inline]
    pub fn with_zoom_limits(mut self, min_zoom: f32, max_zoom: f32) -> Self {
        self.min_zoom = finite_or(min_zoom, DEFAULT_MIN_ZOOM).max(MIN_POSITIVE_ZOOM);
        self.max_zoom = finite_or(max_zoom, DEFAULT_MAX_ZOOM).max(self.min_zoom);
        let (min_z, max_z) = self.zoom_bounds();
        self.zoom = finite_or(self.zoom, 1.0).clamp(min_z, max_z);
        self
    }

    /// Updates viewport dimensions in logical pixels. Returns `true` when dimensions changed.
    #[inline] pub fn set_viewport(&mut self, width: f32, height: f32) -> bool {
        let w = finite_or(width, self.viewport_width).max(0.0);
        let h = finite_or(height, self.viewport_height).max(0.0);
        if (w - self.viewport_width).abs() <= FLOAT_EPS && (h - self.viewport_height).abs() <= FLOAT_EPS {
            return false;
        }
        self.viewport_width = w;
        self.viewport_height = h;
        true
    }

    /// Sets absolute screen-space pan offset `(pan_x, pan_y)`. Returns `true` when changed.
    #[inline] pub fn set_pan(&mut self, pan_x: f32, pan_y: f32) -> bool {
        if !pan_x.is_finite() || !pan_y.is_finite()
            || ((pan_x - self.pan_x).abs() <= FLOAT_EPS && (pan_y - self.pan_y).abs() <= FLOAT_EPS)
        {
            return false;
        }
        self.pan_x = pan_x;
        self.pan_y = pan_y;
        true
    }

    /// Translates the camera by screen-space delta `(dx, dy)`. Returns `true` when changed.
    #[inline]
    pub fn pan_by(&mut self, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() || (dx.abs() <= FLOAT_EPS && dy.abs() <= FLOAT_EPS) {
            return false;
        }
        let next_pan_x = self.pan_x + dx;
        let next_pan_y = self.pan_y + dy;
        if !next_pan_x.is_finite() || !next_pan_y.is_finite() {
            return false;
        }
        self.pan_x = next_pan_x;
        self.pan_y = next_pan_y;
        true
    }

    /// Sets zoom to `target_zoom` (clamped to `[min_zoom, max_zoom]`) while keeping the world point
    /// currently beneath viewport pixel `(screen_x, screen_y)` pinned at `(screen_x, screen_y)`.
    #[inline]
    pub fn set_zoom_at(&mut self, screen_x: f32, screen_y: f32, target_zoom: f32) -> bool {
        if !screen_x.is_finite()
            || !screen_y.is_finite()
            || !target_zoom.is_finite()
            || target_zoom <= 0.0
        {
            return false;
        }
        let (min_z, max_z) = self.zoom_bounds();
        let next_zoom = target_zoom.clamp(min_z, max_z);
        if (next_zoom - self.zoom).abs() <= FLOAT_EPS {
            return false;
        }
        let sx = f64::from(screen_x);
        let sy = f64::from(screen_y);
        let old_z = f64::from(finite_or(self.zoom, MIN_POSITIVE_ZOOM))
            .max(f64::from(MIN_POSITIVE_ZOOM));
        let new_z = f64::from(next_zoom);
        let world_x = (sx - f64::from(self.pan_x)) / old_z;
        let world_y = (sy - f64::from(self.pan_y)) / old_z;
        let next_pan_x = (sx - world_x * new_z) as f32;
        let next_pan_y = (sy - world_y * new_z) as f32;
        if !next_pan_x.is_finite() || !next_pan_y.is_finite() {
            return false;
        }
        self.zoom = next_zoom;
        self.pan_x = next_pan_x;
        self.pan_y = next_pan_y;
        true
    }

    /// Multiplies the current zoom by `factor` while keeping the world point beneath viewport pixel
    /// `(screen_x, screen_y)` fixed on screen.
    #[inline]
    pub fn zoom_at(&mut self, screen_x: f32, screen_y: f32, factor: f32) -> bool {
        if !factor.is_finite() || factor <= 0.0 || !self.zoom.is_finite() {
            return false;
        }
        let (min_z, max_z) = self.zoom_bounds();
        let base_z = f64::from(self.zoom).max(f64::from(MIN_POSITIVE_ZOOM));
        let target = (base_z * f64::from(factor))
            .clamp(f64::from(min_z), f64::from(max_z)) as f32;
        self.set_zoom_at(screen_x, screen_y, target)
    }

    /// Multiplies zoom by `factor` around the viewport center `(viewport_width / 2, viewport_height / 2)`.
    #[inline]
    pub fn zoom_around_center(&mut self, factor: f32) -> bool {
        self.zoom_at(self.viewport_width * 0.5, self.viewport_height * 0.5, factor)
    }

    /// Applies smooth exponential wheel zoom around `(screen_x, screen_y)`.
    ///
    /// Negative `delta_y` (scroll up / pinch out) zooms in; positive `delta_y` zooms out.
    #[inline]
    pub fn zoom_by_wheel(
        &mut self,
        screen_x: f32,
        screen_y: f32,
        delta_y: f32,
        sensitivity: f32,
    ) -> bool {
        if !delta_y.is_finite() || !sensitivity.is_finite() || sensitivity <= 0.0 || delta_y == 0.0 {
            return false;
        }
        let exponent = (-f64::from(delta_y) * f64::from(sensitivity)).clamp(-4.0, 4.0);
        let factor = exponent.exp() as f32;
        self.zoom_at(screen_x, screen_y, factor)
    }

    /// Resets pan to `(0.0, 0.0)` and zoom to `1.0` (clamped into `[min_zoom, max_zoom]`).
    #[inline]
    pub fn reset(&mut self) -> bool {
        let (min_z, max_z) = self.zoom_bounds();
        let target_zoom = 1.0f32.clamp(min_z, max_z);
        if self.pan_x.is_finite()
            && self.pan_y.is_finite()
            && self.zoom.is_finite()
            && self.pan_x.abs() <= FLOAT_EPS
            && self.pan_y.abs() <= FLOAT_EPS
            && (self.zoom - target_zoom).abs() <= FLOAT_EPS
        {
            return false;
        }
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.zoom = target_zoom;
        true
    }

    /// Centers and scales the camera so `world_rect` fits within the viewport with `padding` logical
    /// pixels on every edge.
    pub fn fit_bounds(&mut self, world_rect: CanvasRect, padding: f32) -> bool {
        if !self.viewport_width.is_finite()
            || !self.viewport_height.is_finite()
            || self.viewport_width <= 0.0
            || self.viewport_height <= 0.0
            || !world_rect.x.is_finite()
            || !world_rect.y.is_finite()
            || !world_rect.width.is_finite()
            || !world_rect.height.is_finite()
        {
            return false;
        }
        let (min_z, max_z) = self.zoom_bounds();
        let pad = finite_or(padding, 0.0).max(0.0);
        let avail_w = (self.viewport_width - 2.0 * pad).max(1.0);
        let avail_h = (self.viewport_height - 2.0 * pad).max(1.0);
        let next_zoom = if world_rect.width <= 0.0 && world_rect.height <= 0.0 {
            1.0f32.clamp(min_z, max_z)
        } else {
            let sx = if world_rect.width > 0.0 { avail_w / world_rect.width } else { f32::INFINITY };
            let sy = if world_rect.height > 0.0 { avail_h / world_rect.height } else { f32::INFINITY };
            let scale = sx.min(sy);
            if scale.is_finite() { scale.clamp(min_z, max_z) } else { max_z }
        };
        let cx = f64::from(world_rect.x) + f64::from(world_rect.width.max(0.0)) * 0.5;
        let cy = f64::from(world_rect.y) + f64::from(world_rect.height.max(0.0)) * 0.5;
        let next_pan_x = (f64::from(self.viewport_width) * 0.5 - cx * f64::from(next_zoom)) as f32;
        let next_pan_y = (f64::from(self.viewport_height) * 0.5 - cy * f64::from(next_zoom)) as f32;
        if !next_pan_x.is_finite() || !next_pan_y.is_finite() {
            return false;
        }
        if (next_zoom - self.zoom).abs() <= FLOAT_EPS
            && (next_pan_x - self.pan_x).abs() <= FLOAT_EPS
            && (next_pan_y - self.pan_y).abs() <= FLOAT_EPS
        {
            return false;
        }
        self.zoom = next_zoom;
        self.pan_x = next_pan_x;
        self.pan_y = next_pan_y;
        true
    }

    /// Projects a world-space point into viewport-local screen pixels.
    #[inline]
    pub fn world_to_screen(&self, point: CanvasPoint) -> CanvasPoint {
        CanvasPoint::new(
            (f64::from(point.x) * f64::from(self.zoom) + f64::from(self.pan_x)) as f32,
            (f64::from(point.y) * f64::from(self.zoom) + f64::from(self.pan_y)) as f32,
        )
    }

    /// Projects a viewport-local screen pixel coordinate into world space.
    #[inline]
    pub fn screen_to_world(&self, point: CanvasPoint) -> CanvasPoint {
        let inv_z = 1.0 / f64::from(self.zoom.max(MIN_POSITIVE_ZOOM));
        CanvasPoint::new(
            ((f64::from(point.x) - f64::from(self.pan_x)) * inv_z) as f32,
            ((f64::from(point.y) - f64::from(self.pan_y)) * inv_z) as f32,
        )
    }

    /// Projects a world-space rectangle into viewport-local screen pixels.
    #[inline]
    pub fn world_rect_to_screen(&self, rect: CanvasRect) -> CanvasRect {
        let top_left = self.world_to_screen(CanvasPoint::new(rect.x, rect.y));
        CanvasRect::new(
            top_left.x,
            top_left.y,
            rect.width * self.zoom,
            rect.height * self.zoom,
        )
    }

    /// Projects a viewport-local screen rectangle into world space.
    #[inline]
    pub fn screen_rect_to_world(&self, rect: CanvasRect) -> CanvasRect {
        let inv_z = 1.0 / self.zoom.max(MIN_POSITIVE_ZOOM);
        let top_left = self.screen_to_world(CanvasPoint::new(rect.x, rect.y));
        CanvasRect::new(
            top_left.x,
            top_left.y,
            rect.width * inv_z,
            rect.height * inv_z,
        )
    }

    /// Returns the compositor-only [`Transform2D`] applied to the canvas world layer.
    #[inline]
    pub fn transform(&self) -> Transform2D {
        Transform2D::translate(self.pan_x, self.pan_y)
            .with_scale(self.zoom)
            .with_origin(0.0, 0.0)
    }

    /// Returns the exact world-space rectangle currently visible inside the viewport.
    #[inline]
    pub fn visible_world_bounds(&self) -> CanvasRect {
        let inv_z = 1.0 / f64::from(self.zoom.max(MIN_POSITIVE_ZOOM));
        CanvasRect::new(
            (-f64::from(self.pan_x) * inv_z) as f32,
            (-f64::from(self.pan_y) * inv_z) as f32,
            (f64::from(self.viewport_width) * inv_z) as f32,
            (f64::from(self.viewport_height) * inv_z) as f32,
        )
    }

    /// Returns `true` when `rect` intersects the visible viewport expanded by `margin` world units.
    #[inline]
    pub fn is_rect_visible(&self, rect: CanvasRect, margin: f32) -> bool {
        self.visible_world_bounds().expanded(margin).intersects(rect)
    }

    /// Zero-allocation frustum culling writing visible item indices into caller-owned `out`.
    ///
    /// Clears `out` before appending so reusing a pre-reserved `Vec<usize>` performs strictly
    /// zero heap allocations. `margin` is measured in world units.
    pub fn cull_visible_indices<T: HasCanvasBounds>(
        &self,
        items: &[T],
        margin: f32,
        out: &mut Vec<usize>,
    ) {
        self.cull_visible_indices_by(items, margin, HasCanvasBounds::canvas_bounds, out);
    }

    /// Zero-allocation frustum culling with a custom bounds projection closure `bounds_of`.
    pub fn cull_visible_indices_by<T>(
        &self,
        items: &[T],
        margin: f32,
        bounds_of: impl Fn(&T) -> CanvasRect,
        out: &mut Vec<usize>,
    ) {
        out.clear();
        let frustum = self.visible_world_bounds().expanded(margin);
        for (idx, item) in items.iter().enumerate() {
            if frustum.intersects(bounds_of(item)) {
                out.push(idx);
            }
        }
    }

    /// Computes the visible viewport rectangle normalized into `[0.0, 1.0]` minimap space relative
    /// to `world_bounds`.
    ///
    /// Clamps output coordinates to `[0.0, 1.0]` so minimap viewport indicators never overflow.
    #[inline]
    pub fn minimap_viewport(&self, world_bounds: CanvasRect) -> CanvasRect {
        if world_bounds.is_empty() {
            return CanvasRect::new(0.0, 0.0, 1.0, 1.0);
        }
        let vis = self.visible_world_bounds();
        let inv_w = 1.0 / world_bounds.width;
        let inv_h = 1.0 / world_bounds.height;
        let x0 = ((vis.min_x() - world_bounds.min_x()) * inv_w).clamp(0.0, 1.0);
        let y0 = ((vis.min_y() - world_bounds.min_y()) * inv_h).clamp(0.0, 1.0);
        let x1 = ((vis.max_x() - world_bounds.min_x()) * inv_w).clamp(0.0, 1.0);
        let y1 = ((vis.max_y() - world_bounds.min_y()) * inv_h).clamp(0.0, 1.0);
        CanvasRect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    /// Applies standard keyboard navigation (`+`/`=` zoom in, `-`/`_` zoom out, `0` reset,
    /// `Arrow*` pan with `Shift` 3x multiplier).
    ///
    /// Keys with `alt` held are ignored (never hijacking `Alt+ArrowLeft` browser history), and
    /// `Arrow*` keys with `ctrl_or_meta` held are ignored so OS/browser shortcuts stay intact.
    pub fn handle_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl_or_meta: bool,
        alt: bool,
    ) -> CanvasKeyAction {
        if alt {
            return CanvasKeyAction::None;
        }
        let step = DEFAULT_KEYBOARD_PAN_STEP * if shift { 3.0 } else { 1.0 };
        match key {
            "+" | "=" | "Add" => if self.zoom_around_center(DEFAULT_KEYBOARD_ZOOM_FACTOR) { CanvasKeyAction::Zoomed } else { CanvasKeyAction::None },
            "-" | "_" | "Subtract" => if self.zoom_around_center(1.0 / DEFAULT_KEYBOARD_ZOOM_FACTOR) { CanvasKeyAction::Zoomed } else { CanvasKeyAction::None },
            "0" => if self.reset() { CanvasKeyAction::Reset } else { CanvasKeyAction::None },
            "ArrowLeft" if !ctrl_or_meta => if self.pan_by(step, 0.0) { CanvasKeyAction::Panned } else { CanvasKeyAction::None },
            "ArrowRight" if !ctrl_or_meta => if self.pan_by(-step, 0.0) { CanvasKeyAction::Panned } else { CanvasKeyAction::None },
            "ArrowUp" if !ctrl_or_meta => if self.pan_by(0.0, step) { CanvasKeyAction::Panned } else { CanvasKeyAction::None },
            "ArrowDown" if !ctrl_or_meta => if self.pan_by(0.0, -step) { CanvasKeyAction::Panned } else { CanvasKeyAction::None },
            _ => CanvasKeyAction::None,
        }
    }
}
