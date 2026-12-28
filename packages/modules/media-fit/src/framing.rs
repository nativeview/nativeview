//! How content is framed inside a box: [`Framing`] = [`ImageFit`] + [`ObjectPosition`] +
//! [`ViewBox`], the CSS `object-fit` / `object-position` / `object-view-box` triple.

use crate::ImageFit;

/// Alignment of fitted content inside its box (CSS `object-position` percentages), as fractions:
/// `0.0` aligns the content's left/top edge with the box's, `1.0` its right/bottom edge, `0.5`
/// centers it. Values outside `0..=1` are allowed and move the content past the box edge.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::ObjectPosition;
///
/// assert_eq!(ObjectPosition::default(), ObjectPosition::CENTER);
/// assert_eq!(ObjectPosition::new(0.0, 1.0), ObjectPosition::BOTTOM_LEFT);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectPosition {
    /// Horizontal alignment fraction.
    pub x: f32,
    /// Vertical alignment fraction.
    pub y: f32,
}

impl ObjectPosition {
    /// `50% 50%` (the CSS initial value).
    pub const CENTER: Self = Self::new(0.5, 0.5);
    /// `0% 0%`.
    pub const TOP_LEFT: Self = Self::new(0.0, 0.0);
    /// `50% 0%`.
    pub const TOP: Self = Self::new(0.5, 0.0);
    /// `100% 0%`.
    pub const TOP_RIGHT: Self = Self::new(1.0, 0.0);
    /// `0% 50%`.
    pub const LEFT: Self = Self::new(0.0, 0.5);
    /// `100% 50%`.
    pub const RIGHT: Self = Self::new(1.0, 0.5);
    /// `0% 100%`.
    pub const BOTTOM_LEFT: Self = Self::new(0.0, 1.0);
    /// `50% 100%`.
    pub const BOTTOM: Self = Self::new(0.5, 1.0);
    /// `100% 100%`.
    pub const BOTTOM_RIGHT: Self = Self::new(1.0, 1.0);

    /// Position at fractions `(x, y)`.
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// `self` with non-finite components replaced by `0.5` (centered).
    #[inline]
    pub fn sanitized(self) -> Self {
        let f = |v: f32| if v.is_finite() { v } else { 0.5 };
        Self::new(f(self.x), f(self.y))
    }
}

impl Default for ObjectPosition {
    #[inline]
    fn default() -> Self {
        Self::CENTER
    }
}

/// The part of the content that is framed (CSS `object-view-box`), as fractions of the content's
/// natural size: `x`/`y` its top-left corner, `w`/`h` its size. [`ViewBox::FULL`] frames the whole
/// content. Fractions keep a crop valid when the same picture is served at another resolution.
///
/// A view box may extend past the content (negative `x`, or `x + w > 1`): that area stays
/// transparent, as in CSS. A view box with a non-finite component frames the whole content; one
/// whose `w` or `h` is not positive frames nothing.
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::ViewBox;
///
/// // Frame 2 of a 4-frame horizontal sprite strip.
/// assert_eq!(ViewBox::grid_cell(4, 1, 1, 0), ViewBox::new(0.25, 0.0, 0.25, 1.0));
/// // The 64x64 px face of a 256x128 px photo.
/// assert_eq!(ViewBox::from_px(128.0, 32.0, 64.0, 64.0, 256.0, 128.0), ViewBox::new(0.5, 0.25, 0.25, 0.5));
/// assert!(ViewBox::FULL.is_full());
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewBox {
    /// Left edge, as a fraction of the natural width.
    pub x: f32,
    /// Top edge, as a fraction of the natural height.
    pub y: f32,
    /// Width, as a fraction of the natural width.
    pub w: f32,
    /// Height, as a fraction of the natural height.
    pub h: f32,
}

impl ViewBox {
    /// The whole content (`0 0 1 1`, CSS `object-view-box: none`).
    pub const FULL: Self = Self::new(0.0, 0.0, 1.0, 1.0);

    /// View box at fractions `(x, y)` of size `(w, h)`.
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// View box from insets (CSS `inset(top right bottom left)`), as fractions.
    #[inline]
    pub fn inset(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self::new(left, top, 1.0 - left - right, 1.0 - top - bottom)
    }

    /// View box from a pixel rectangle `(x, y, w, h)` of content whose natural size is
    /// `(natural_w, natural_h)` pixels ([`Self::FULL`] when either natural size is not positive).
    #[inline]
    pub fn from_px(x: f32, y: f32, w: f32, h: f32, natural_w: f32, natural_h: f32) -> Self {
        if !(natural_w > 0.0 && natural_h > 0.0) {
            return Self::FULL;
        }
        Self::new(x / natural_w, y / natural_h, w / natural_w, h / natural_h)
    }

    /// Cell `(col, row)` of a `cols x rows` grid (sprite sheets, tile atlases); [`Self::FULL`] when
    /// either count is zero.
    #[inline]
    pub fn grid_cell(cols: u32, rows: u32, col: u32, row: u32) -> Self {
        if cols == 0 || rows == 0 {
            return Self::FULL;
        }
        let (w, h) = (1.0 / cols as f32, 1.0 / rows as f32);
        Self::new(col as f32 * w, row as f32 * h, w, h)
    }

    /// Whether `self` frames the whole content (bit-exact [`Self::FULL`], or any non-finite
    /// component).
    #[inline]
    pub fn is_full(self) -> bool {
        self == Self::FULL || !self.is_finite()
    }

    #[inline]
    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.w.is_finite() && self.h.is_finite()
    }

    /// The framed pixel rectangle `[x, y, w, h]` of content with natural size `(nat_w, nat_h)`;
    /// `None` when it frames nothing.
    #[inline]
    pub fn resolve(self, nat_w: f32, nat_h: f32) -> Option<[f32; 4]> {
        let vb = if self.is_finite() { self } else { Self::FULL };
        let rect = [vb.x * nat_w, vb.y * nat_h, vb.w * nat_w, vb.h * nat_h];
        (rect[2] > 0.0 && rect[3] > 0.0 && rect.iter().all(|v| v.is_finite())).then_some(rect)
    }

    /// The size `(w, h)` a decoder must target so the framed part fills `(dst_w, dst_h)` at full
    /// resolution: `dst / view-box size` per axis (view boxes larger than the content count as `1`).
    ///
    /// ```rust
    /// use nativeview_media_fit::ViewBox;
    ///
    /// assert_eq!(ViewBox::new(0.25, 0.0, 0.25, 0.5).decode_target(100.0, 100.0), (400.0, 200.0));
    /// assert_eq!(ViewBox::FULL.decode_target(100.0, 50.0), (100.0, 50.0));
    /// ```
    #[inline]
    pub fn decode_target(self, dst_w: f32, dst_h: f32) -> (f32, f32) {
        if self.is_full() || !(self.w > 0.0 && self.h > 0.0) {
            return (dst_w, dst_h);
        }
        (dst_w / self.w.min(1.0), dst_h / self.h.min(1.0))
    }
}

impl Default for ViewBox {
    #[inline]
    fn default() -> Self {
        Self::FULL
    }
}

/// How content is framed inside a box: which part ([`ViewBox`]) is scaled how ([`ImageFit`]) and
/// aligned where ([`ObjectPosition`]). Converts from a bare [`ImageFit`] (whole content, centered).
///
/// # Examples
///
/// ```rust
/// use nativeview_media_fit::{Framing, ImageFit, ObjectPosition, ViewBox};
///
/// let avatar = Framing::new(ImageFit::Cover)
///     .with_view_box(ViewBox::new(0.5, 0.25, 0.25, 0.5))
///     .with_position(ObjectPosition::TOP);
/// assert_eq!(Framing::from(ImageFit::Contain), Framing::new(ImageFit::Contain));
/// assert!(!avatar.is_plain());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Framing {
    /// How the framed part scales into the box.
    pub fit: ImageFit,
    /// Where the scaled part sits in the box.
    pub position: ObjectPosition,
    /// Which part of the content is framed.
    pub view_box: ViewBox,
}

impl Framing {
    /// The whole content under `fit`, centered.
    #[inline]
    pub const fn new(fit: ImageFit) -> Self {
        Self { fit, position: ObjectPosition::CENTER, view_box: ViewBox::FULL }
    }

    /// `self` aligned at `position`.
    #[inline]
    #[must_use]
    pub const fn with_position(mut self, position: ObjectPosition) -> Self {
        self.position = position;
        self
    }

    /// `self` framing `view_box`.
    #[inline]
    #[must_use]
    pub const fn with_view_box(mut self, view_box: ViewBox) -> Self {
        self.view_box = view_box;
        self
    }

    /// Whether `self` is a bare fit: whole content, centered (expressible as CSS `object-fit`
    /// alone or a platform's built-in scale mode).
    #[inline]
    pub fn is_plain(self) -> bool {
        self.view_box.is_full() && self.position.sanitized() == ObjectPosition::CENTER
    }

    /// Appends CSS `object-position` (when not centered) and `object-view-box` (when not the whole
    /// content) for `self` into `out`. Writes nothing and allocates nothing when [`Self::is_plain`].
    #[inline]
    pub fn write_css_position_and_view_box(self, out: &mut String) {
        if self.is_plain() {
            return;
        }
        let pos = self.position.sanitized();
        if pos != ObjectPosition::CENTER {
            out.push_str("object-position:");
            write_css_pct(pos.x * 100.0, out);
            out.push(' ');
            write_css_pct(pos.y * 100.0, out);
            out.push(';');
        }
        let vb = self.view_box;
        if !vb.is_full() {
            out.push_str("object-view-box:xywh(");
            write_css_pct(vb.x * 100.0, out);
            out.push(' ');
            write_css_pct(vb.y * 100.0, out);
            out.push(' ');
            write_css_pct(vb.w.max(0.0) * 100.0, out);
            out.push(' ');
            write_css_pct(vb.h.max(0.0) * 100.0, out);
            out.push_str(");");
        }
    }

    /// Size `(w, h)` of a `(content_w, content_h)` framed part scaled into a `(box_w, box_h)` box.
    #[inline]
    pub(crate) fn fitted_size(self, box_w: f32, box_h: f32, content_w: f32, content_h: f32) -> (f32, f32) {
        let uniform = |s: f32| (content_w * s, content_h * s);
        match self.fit {
            ImageFit::Fill => (box_w, box_h),
            ImageFit::Contain => uniform((box_w / content_w).min(box_h / content_h)),
            ImageFit::Cover => uniform((box_w / content_w).max(box_h / content_h)),
            ImageFit::None => (content_w, content_h),
            ImageFit::ScaleDown => uniform((box_w / content_w).min(box_h / content_h).min(1.0)),
        }
    }
}

impl From<ImageFit> for Framing {
    #[inline]
    fn from(fit: ImageFit) -> Self {
        Self::new(fit)
    }
}

/// Formats `pct` as a compact CSS percentage (`0%`, `-12.5%`, `33.33%`) with at most 2 decimals.
fn write_css_pct(pct: f32, out: &mut String) {
    use core::fmt::Write as _;
    let scaled = (f64::from(pct) * 100.0).round() as i64;
    if scaled == 0 {
        out.push_str("0%");
        return;
    }
    if scaled < 0 {
        out.push('-');
    }
    let abs = scaled.unsigned_abs();
    let whole = abs / 100;
    let frac = abs % 100;
    let _ = write!(out, "{whole}");
    if frac != 0 {
        out.push('.');
        if frac % 10 == 0 {
            let _ = write!(out, "{}", frac / 10);
        } else {
            let _ = write!(out, "{frac:02}");
        }
    }
    out.push('%');
}

#[cfg(test)]
mod css_tests {
    use super::*;

    fn css(framing: Framing) -> String {
        let mut out = String::new();
        framing.write_css_position_and_view_box(&mut out);
        out
    }

    #[test]
    fn write_css_position_and_view_box_handles_plain_aligned_cropped_and_non_finite() {
        assert_eq!(css(Framing::new(ImageFit::Cover)), "");
        assert_eq!(
            css(Framing::new(ImageFit::Cover).with_position(ObjectPosition::new(0.0, 1.0))),
            "object-position:0% 100%;"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Contain).with_view_box(ViewBox::grid_cell(4, 2, 1, 1))),
            "object-view-box:xywh(25% 50% 25% 50%);"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Fill)
                .with_view_box(ViewBox::new(-0.125, 0.0, 1.25, 0.5))
                .with_position(ObjectPosition::new(0.25, 0.5))),
            "object-position:25% 50%;object-view-box:xywh(-12.5% 0% 125% 50%);"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Fill).with_view_box(ViewBox::new(0.0, 0.0, -1.0, 1.0))),
            "object-view-box:xywh(0% 0% 0% 100%);"
        );
        assert_eq!(
            css(Framing::new(ImageFit::Fill)
                .with_view_box(ViewBox::new(f32::NAN, 0.0, 0.5, 0.5))
                .with_position(ObjectPosition::new(f32::INFINITY, 0.5))),
            ""
        );
    }
}
