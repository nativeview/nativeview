//! Pure normalized crop geometry, aspect-locked / freeform / circular clamping, 8-handle
//! anchor-preserving resize, focal-point zoom, and keyboard nudge math for [`crate::ImageCropper`].

#[cfg(feature = "image")]
use nativeview_image::NormalizedCrop;

/// Aspect ratio constraint for [`crate::ImageCropper`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum CropAspect {
    /// Unconstrained width and height.
    #[default]
    Freeform,
    /// Fixed positive `width / height` ratio in image pixel space (e.g. `16.0 / 9.0`, `4.0 / 3.0`, `1.0`).
    Locked(f32),
    /// Circular crop (implicitly locks `1:1` square aspect and enables circular mask preview).
    Circle,
}

impl CropAspect {
    /// Effective pixel-space aspect ratio (`width / height`), or `None` when freeform or invalid.
    #[inline]
    #[must_use]
    pub fn ratio(self) -> Option<f32> {
        match self {
            Self::Freeform => None,
            Self::Circle => Some(1.0),
            Self::Locked(r) if r.is_finite() && r > 0.0 => Some(r.clamp(0.05, 20.0)),
            Self::Locked(_) => None,
        }
    }

    /// Returns `true` for [`Self::Circle`].
    #[inline]
    #[must_use]
    pub const fn is_circle(self) -> bool {
        matches!(self, Self::Circle)
    }
}

/// Normalized `[0.0, 1.0]` crop rectangle in source-image coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRegion {
    /// Left edge normalized to `[0.0, 1.0]`.
    pub x: f32,
    /// Top edge normalized to `[0.0, 1.0]`.
    pub y: f32,
    /// Width normalized to `[0.0, 1.0]`.
    pub width: f32,
    /// Height normalized to `[0.0, 1.0]`.
    pub height: f32,
}

impl Default for CropRegion {
    fn default() -> Self {
        Self {
            x: 0.1,
            y: 0.1,
            width: 0.8,
            height: 0.8,
        }
    }
}

impl CropRegion {
    /// Full uncropped image (`0, 0, 1, 1`).
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// Right edge `x + width`.
    #[inline]
    #[must_use]
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge `y + height`.
    #[inline]
    #[must_use]
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Center `(cx, cy)` in normalized coordinates.
    #[inline]
    #[must_use]
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Converts this normalized region into integer pixel coordinates `(x, y, width, height)`
    /// clamped to `(img_w, img_h)`. Returns `None` when `img_w == 0`, `img_h == 0`, or the crop
    /// region is non-finite, zero-sized, or entirely outside the image.
    #[must_use]
    pub fn to_pixel_rect(self, img_w: u32, img_h: u32) -> Option<(u32, u32, u32, u32)> {
        #[cfg(feature = "image")]
        {
            let crop = NormalizedCrop {
                x: self.x,
                y: self.y,
                width: self.width,
                height: self.height,
            };
            crop.to_pixel_rect(img_w, img_h)
                .ok()
                .map(|r| (r.x, r.y, r.width, r.height))
        }
        #[cfg(not(feature = "image"))]
        {
            if img_w == 0
                || img_h == 0
                || !self.x.is_finite()
                || !self.y.is_finite()
                || !self.width.is_finite()
                || !self.height.is_finite()
                || self.width <= 0.0
                || self.height <= 0.0
                || self.x >= 1.0
                || self.y >= 1.0
                || self.x + self.width <= 0.0
                || self.y + self.height <= 0.0
            {
                return None;
            }
            let x0 = (self.x.clamp(0.0, 1.0) * img_w as f32).round() as u32;
            let y0 = (self.y.clamp(0.0, 1.0) * img_h as f32).round() as u32;
            let x1 = ((self.x + self.width).clamp(0.0, 1.0) * img_w as f32).round() as u32;
            let y1 = ((self.y + self.height).clamp(0.0, 1.0) * img_h as f32).round() as u32;
            let x = x0.min(img_w.saturating_sub(1));
            let y = y0.min(img_h.saturating_sub(1));
            let w = x1.saturating_sub(x).max(1).min(img_w - x);
            let h = y1.saturating_sub(y).max(1).min(img_h - y);
            Some((x, y, w, h))
        }
    }
}

/// Interactive drag/resize handle on [`crate::ImageCropper`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CropHandle {
    /// Drag the entire crop box without resizing.
    Move,
    /// Top-left corner handle.
    NorthWest,
    /// Top edge handle.
    North,
    /// Top-right corner handle.
    NorthEast,
    /// Right edge handle.
    East,
    /// Bottom-right corner handle.
    SouthEast,
    /// Bottom edge handle.
    South,
    /// Bottom-left corner handle.
    SouthWest,
    /// Left edge handle.
    West,
}

/// Bounds and zoom constraints for [`crate::ImageCropper`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropConstraints {
    /// Aspect-ratio mode (`Freeform`, `Locked(r)`, or `Circle`).
    pub aspect: CropAspect,
    /// Minimum normalized width/height (`0.02..=1.0`, default `0.08`).
    pub min_size: f32,
    /// Minimum zoom factor (`>= 1.0`, default `1.0`).
    pub min_zoom: f32,
    /// Maximum zoom factor (default `8.0`).
    pub max_zoom: f32,
}

impl Default for CropConstraints {
    fn default() -> Self {
        Self {
            aspect: CropAspect::Freeform,
            min_size: 0.08,
            min_zoom: 1.0,
            max_zoom: 8.0,
        }
    }
}

/// Outcome of a keyboard interaction on [`crate::ImageCropper`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropKeyOutcome {
    /// Updated crop region.
    pub region: CropRegion,
    /// Whether the key was consumed.
    pub handled: bool,
    /// Whether the region changed.
    pub changed: bool,
}

#[inline]
fn safe_aspect(image_aspect: f32) -> f32 {
    if image_aspect.is_finite() && image_aspect > 0.0 {
        image_aspect.clamp(0.05, 20.0)
    } else {
        1.0
    }
}

#[inline]
pub(super) fn normalized_aspect(aspect: CropAspect, image_aspect: f32) -> Option<f32> {
    aspect
        .ratio()
        .map(|target| target / safe_aspect(image_aspect))
}

#[inline]
fn safe_min_size(min_size: f32) -> f32 {
    if min_size.is_finite() {
        min_size.clamp(0.02, 1.0)
    } else {
        0.08
    }
}

/// Computes effective normalized `(min_dim, max_dim)` honoring `min_size`, `min_zoom`, and
/// `max_zoom` consistently across clamping, resizing, and zooming.
#[inline]
pub(super) fn effective_dim_bounds(constraints: CropConstraints) -> (f32, f32) {
    let min_z = if constraints.min_zoom.is_finite() {
        constraints.min_zoom.clamp(1.0, 32.0)
    } else {
        1.0
    };
    let max_z = if constraints.max_zoom.is_finite() {
        constraints.max_zoom.clamp(min_z, 32.0)
    } else {
        min_z.max(8.0)
    };
    let max_dim = (1.0 / min_z).clamp(0.02, 1.0);
    let min_dim = safe_min_size(constraints.min_size)
        .max(1.0 / max_z)
        .min(max_dim);
    (min_dim, max_dim)
}

/// Normalized `(min_w, min_h, max_w, max_h)` for a locked normalized aspect `na = w / h`, so the
/// shorter side never drops below `min_sz` and the longer side never exceeds `max_sz`.
#[inline]
pub(super) fn locked_dim_bounds(na: f32, min_sz: f32, max_sz: f32) -> (f32, f32, f32, f32) {
    let (max_w, max_h) = if na >= 1.0 {
        (max_sz, max_sz / na)
    } else {
        (max_sz * na, max_sz)
    };
    let min_w = min_sz.max(min_sz * na).min(max_w);
    (min_w, min_w / na, max_w, max_h)
}

/// Computes the largest centered [`CropRegion`] matching `constraints.aspect` inside `[0, 1]^2`.
#[must_use]
pub fn default_crop_for_aspect(image_aspect: f32, constraints: CropConstraints) -> CropRegion {
    let (_, max_dim) = effective_dim_bounds(constraints);
    if let Some(na) = normalized_aspect(constraints.aspect, image_aspect) {
        let cap = (0.85f32).min(max_dim);
        let (w, h) = if na >= 1.0 {
            (cap, cap / na)
        } else {
            (cap * na, cap)
        };
        clamp_crop_region(
            CropRegion {
                x: (1.0 - w) * 0.5,
                y: (1.0 - h) * 0.5,
                width: w,
                height: h,
            },
            image_aspect,
            constraints,
        )
    } else {
        clamp_crop_region(CropRegion::default(), image_aspect, constraints)
    }
}

/// Sanitizes and clamps `region` strictly inside `[0.0, 1.0]^2`, honoring `min_size`, `min_zoom`,
/// `max_zoom`, and any locked aspect ratio.
#[must_use]
pub fn clamp_crop_region(
    region: CropRegion,
    image_aspect: f32,
    constraints: CropConstraints,
) -> CropRegion {
    let (min_sz, max_sz) = effective_dim_bounds(constraints);
    let mut x = if region.x.is_finite() { region.x } else { 0.0 };
    let mut y = if region.y.is_finite() { region.y } else { 0.0 };
    let mut w = if region.width.is_finite() {
        region.width.clamp(min_sz, max_sz)
    } else {
        0.8f32.clamp(min_sz, max_sz)
    };
    let mut h = if region.height.is_finite() {
        region.height.clamp(min_sz, max_sz)
    } else {
        0.8f32.clamp(min_sz, max_sz)
    };

    if let Some(na) = normalized_aspect(constraints.aspect, image_aspect) {
        let (min_w, min_h, max_w, max_h) = locked_dim_bounds(na, min_sz, max_sz);
        let cx = (x + w * 0.5).clamp(0.0, 1.0);
        let cy = (y + h * 0.5).clamp(0.0, 1.0);
        w = w.clamp(min_w, max_w);
        h = (w / na).clamp(min_h, max_h);
        w = (h * na).clamp(min_w, max_w);
        x = cx - w * 0.5;
        y = cy - h * 0.5;
    }

    x = x.clamp(0.0, (1.0 - w).max(0.0));
    y = y.clamp(0.0, (1.0 - h).max(0.0));
    CropRegion {
        x,
        y,
        width: w,
        height: h,
    }
}

/// Translates `region` by normalized `(dx, dy)` while keeping dimensions constant and clamped
/// inside `[0.0, 1.0]^2`.
#[must_use]
pub fn move_crop_region(
    region: CropRegion,
    dx: f32,
    dy: f32,
    image_aspect: f32,
    constraints: CropConstraints,
) -> CropRegion {
    let base = clamp_crop_region(region, image_aspect, constraints);
    let dx = if dx.is_finite() { dx } else { 0.0 };
    let dy = if dy.is_finite() { dy } else { 0.0 };
    CropRegion {
        x: (base.x + dx).clamp(0.0, (1.0 - base.width).max(0.0)),
        y: (base.y + dy).clamp(0.0, (1.0 - base.height).max(0.0)),
        width: base.width,
        height: base.height,
    }
}

/// Resizes or moves `region` from `handle` by normalized `(dx, dy)`, pinning the opposite anchor
/// edge/corner and honoring both image bounds and locked aspect ratios.
#[must_use]
pub fn resize_crop_region(
    region: CropRegion,
    handle: CropHandle,
    dx: f32,
    dy: f32,
    image_aspect: f32,
    constraints: CropConstraints,
) -> CropRegion {
    if handle == CropHandle::Move {
        return move_crop_region(region, dx, dy, image_aspect, constraints);
    }
    let base = clamp_crop_region(region, image_aspect, constraints);
    let dx = if dx.is_finite() { dx } else { 0.0 };
    let dy = if dy.is_finite() { dy } else { 0.0 };
    let (min_sz, max_sz) = effective_dim_bounds(constraints);

    let mut left = base.x;
    let mut right = base.right();
    let mut top = base.y;
    let mut bottom = base.bottom();

    if let Some(na) = normalized_aspect(constraints.aspect, image_aspect) {
        return resize_aspect_locked(base, handle, dx, dy, na, min_sz, max_sz);
    }

    match handle {
        CropHandle::NorthWest => {
            left = (left + dx).clamp((right - max_sz).max(0.0), right - min_sz);
            top = (top + dy).clamp((bottom - max_sz).max(0.0), bottom - min_sz);
        }
        CropHandle::North => {
            top = (top + dy).clamp((bottom - max_sz).max(0.0), bottom - min_sz);
        }
        CropHandle::NorthEast => {
            right = (right + dx).clamp(left + min_sz, (left + max_sz).min(1.0));
            top = (top + dy).clamp((bottom - max_sz).max(0.0), bottom - min_sz);
        }
        CropHandle::East => {
            right = (right + dx).clamp(left + min_sz, (left + max_sz).min(1.0));
        }
        CropHandle::SouthEast => {
            right = (right + dx).clamp(left + min_sz, (left + max_sz).min(1.0));
            bottom = (bottom + dy).clamp(top + min_sz, (top + max_sz).min(1.0));
        }
        CropHandle::South => {
            bottom = (bottom + dy).clamp(top + min_sz, (top + max_sz).min(1.0));
        }
        CropHandle::SouthWest => {
            left = (left + dx).clamp((right - max_sz).max(0.0), right - min_sz);
            bottom = (bottom + dy).clamp(top + min_sz, (top + max_sz).min(1.0));
        }
        CropHandle::West => {
            left = (left + dx).clamp((right - max_sz).max(0.0), right - min_sz);
        }
        CropHandle::Move => {}
    }

    CropRegion {
        x: left,
        y: top,
        width: (right - left).clamp(min_sz, max_sz),
        height: (bottom - top).clamp(min_sz, max_sz),
    }
}

/// Selects the active signed delta along a corner's aspect-locked diagonal so single-axis inputs
/// (e.g. `Alt+ArrowLeft` / `Alt+ArrowUp` shrinking a square crop) and diagonal drags both grow
/// and shrink smoothly without getting stuck at `max(shrunk, unchanged)`.
#[inline]
fn corner_width_delta(dw_x: f32, dw_y: f32) -> f32 {
    if dw_x.abs() > 1e-6 && dw_y.abs() <= 1e-6 {
        dw_x
    } else if dw_y.abs() > 1e-6 && dw_x.abs() <= 1e-6 {
        dw_y
    } else if dw_x.abs() >= dw_y.abs() {
        dw_x
    } else {
        dw_y
    }
}

fn resize_aspect_locked(
    base: CropRegion,
    handle: CropHandle,
    dx: f32,
    dy: f32,
    na: f32,
    min_sz: f32,
    max_sz: f32,
) -> CropRegion {
    let (min_w, _, max_w_zoom, _) = locked_dim_bounds(na, min_sz, max_sz);
    let (ax, ay) = match handle {
        CropHandle::NorthWest => (base.right(), base.bottom()),
        CropHandle::NorthEast => (base.x, base.bottom()),
        CropHandle::SouthEast => (base.x, base.y),
        CropHandle::SouthWest => (base.right(), base.y),
        CropHandle::North => (base.center().0, base.bottom()),
        CropHandle::South => (base.center().0, base.y),
        CropHandle::East => (base.x, base.center().1),
        CropHandle::West => (base.right(), base.center().1),
        CropHandle::Move => base.center(),
    };

    let desired_w = match handle {
        CropHandle::NorthWest => base.width + corner_width_delta(-dx, -dy * na),
        CropHandle::NorthEast => base.width + corner_width_delta(dx, -dy * na),
        CropHandle::SouthEast => base.width + corner_width_delta(dx, dy * na),
        CropHandle::SouthWest => base.width + corner_width_delta(-dx, dy * na),
        CropHandle::East => base.width + dx,
        CropHandle::West => base.width - dx,
        CropHandle::North => (base.height - dy) * na,
        CropHandle::South => (base.height + dy) * na,
        CropHandle::Move => base.width,
    };

    let max_w_by_x = match handle {
        CropHandle::NorthWest | CropHandle::SouthWest | CropHandle::West => ax,
        CropHandle::NorthEast | CropHandle::SouthEast | CropHandle::East => 1.0 - ax,
        CropHandle::North | CropHandle::South => (ax.min(1.0 - ax) * 2.0).min(1.0),
        CropHandle::Move => 1.0,
    };
    let max_h_by_y = match handle {
        CropHandle::NorthWest | CropHandle::NorthEast | CropHandle::North => ay,
        CropHandle::SouthWest | CropHandle::SouthEast | CropHandle::South => 1.0 - ay,
        CropHandle::East | CropHandle::West => (ay.min(1.0 - ay) * 2.0).min(1.0),
        CropHandle::Move => 1.0,
    };
    let max_w = max_w_by_x.min(max_h_by_y * na).min(max_w_zoom).max(min_w);
    let w = desired_w.clamp(min_w, max_w);
    let h = w / na;

    let x = match handle {
        CropHandle::NorthWest | CropHandle::SouthWest | CropHandle::West => ax - w,
        CropHandle::NorthEast | CropHandle::SouthEast | CropHandle::East => ax,
        CropHandle::North | CropHandle::South => ax - w * 0.5,
        CropHandle::Move => base.x,
    };
    let y = match handle {
        CropHandle::NorthWest | CropHandle::NorthEast | CropHandle::North => ay - h,
        CropHandle::SouthWest | CropHandle::SouthEast | CropHandle::South => ay,
        CropHandle::East | CropHandle::West => ay - h * 0.5,
        CropHandle::Move => base.y,
    };

    CropRegion {
        x: x.clamp(0.0, (1.0 - w).max(0.0)),
        y: y.clamp(0.0, (1.0 - h).max(0.0)),
        width: w,
        height: h,
    }
}

pub use super::controls::{
    apply_crop_key, crop_handle_numeric_delta, format_crop_valuetext, zoom_crop_region,
};
