//! Generic intrinsic leaf-measurement extension point ([`LeafMeasureHook`]) for capability tables
//! (e.g. `TextInput`, `Toggle`, `Gauge`, `Video`, `WebView`, `Camera`, or other capability modules).
//!
//! Hooks are stored in a [`SlotRegistry`](nativeview_engine::ext::slot_registry::SlotRegistry) on the
//! layout engine: an empty registry is 32 B inline and exits in 1 branch with zero heap
//! allocations, while populated registries dispatch in O(1) via the node's `TableSet` bitmask.

use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Typography, Visual};

use crate::{ResolvedTextStyle, TextMeasurer, TextStyle};

/// Two-dimensional `(width, height)` measurement pair passed to and returned by [`LeafMeasureHook`].
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub struct Size<T> {
    /// Horizontal component.
    pub width: T,
    /// Vertical component.
    pub height: T,
}

impl Size<f32> {
    /// Zero width and height (`0.0 × 0.0`).
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
    };
}

impl<T> Size<Option<T>> {
    /// Unspecified width and height (`None × None`).
    pub const NONE: Self = Self {
        width: None,
        height: None,
    };
}

impl<T> Size<T> {
    /// Constructs a [`Size`] from explicit `width` and `height` values.
    #[inline]
    pub const fn new(width: T, height: T) -> Self {
        Self { width, height }
    }
}

/// Available layout space along a single axis passed to [`LeafMeasureHook`].
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum AvailableSpace {
    /// Definite available space in logical points.
    Definite(f32),
    /// Indefinite space requesting the leaf's min-content intrinsic size.
    MinContent,
    /// Indefinite space requesting the leaf's max-content intrinsic size.
    MaxContent,
}

#[cfg(feature = "taffy")]
impl<T> From<taffy::geometry::Size<T>> for Size<T> {
    #[inline]
    fn from(s: taffy::geometry::Size<T>) -> Self {
        Self {
            width: s.width,
            height: s.height,
        }
    }
}

#[cfg(feature = "taffy")]
impl<T> From<Size<T>> for taffy::geometry::Size<T> {
    #[inline]
    fn from(s: Size<T>) -> Self {
        Self {
            width: s.width,
            height: s.height,
        }
    }
}

#[cfg(feature = "taffy")]
impl From<taffy::style::AvailableSpace> for AvailableSpace {
    #[inline]
    fn from(s: taffy::style::AvailableSpace) -> Self {
        match s {
            taffy::style::AvailableSpace::Definite(v) => Self::Definite(v),
            taffy::style::AvailableSpace::MinContent => Self::MinContent,
            taffy::style::AvailableSpace::MaxContent => Self::MaxContent,
        }
    }
}

#[cfg(feature = "taffy")]
impl From<AvailableSpace> for taffy::style::AvailableSpace {
    #[inline]
    fn from(s: AvailableSpace) -> Self {
        match s {
            AvailableSpace::Definite(v) => Self::Definite(v),
            AvailableSpace::MinContent => Self::MinContent,
            AvailableSpace::MaxContent => Self::MaxContent,
        }
    }
}

/// Compact, zero-allocation context passed to [`LeafMeasureHook::measure`] during leaf
/// measurement.
pub struct LeafMeasureContext<'a> {
    /// Live `NodeStore` for reading the leaf's own word tables and strings.
    pub store: &'a NodeStore,
    /// The leaf node being measured.
    pub node: NodeId,
    /// Definite border-box dimensions already known by the layout engine (if any).
    pub known_dimensions: Size<Option<f32>>,
    /// Available space from the parent container on each axis.
    pub available_space: Size<AvailableSpace>,
    /// Active text measurer installed on the layout engine (for `TextInput`, `Gauge`, etc.).
    pub text_measurer: &'a dyn TextMeasurer,
    /// Inherited resolved typography for [`Self::node`].
    pub resolved_text: &'a ResolvedTextStyle,
    /// Resolved explicit CSS `aspect-ratio` (`width / height`, finite and `> 0.0`), if authored.
    pub aspect_ratio: Option<f32>,
}

/// Explicit `Layout` padding and `Visual` border that a leaf's content box excludes: Taffy and
/// Yoga add them back around a [`LeafMeasureHook`]'s result, so hooks sizing a control's whole
/// border box subtract them first (the Rust mirror of `NvLeafMeasureInput::{padding_x,
/// padding_y, border_width}`).
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct LeafInsets {
    /// Sum of explicit positive point `padding_left + padding_right`.
    pub padding_x: f32,
    /// Sum of explicit positive point `padding_top + padding_bottom`.
    pub padding_y: f32,
    /// Explicit positive `Visual::border_width` (`0.0` when unset or `BorderStyle::None`).
    pub border_width: f32,
    /// Horizontal border inset (`left + right`) resolved from `Visual::box_borders` / `border_width`.
    pub border_x: f32,
    /// Vertical border inset (`top + bottom`) resolved from `Visual::box_borders` / `border_width`.
    pub border_y: f32,
}

impl LeafInsets {
    /// Reads `node`'s explicit padding and per-side border insets from `store` with zero allocations.
    #[must_use]
    pub fn of(store: &NodeStore, node: NodeId) -> Self {
        let pts = |len: Length| {
            if len.is_points() && len.value().is_finite() && len.value() > 0.0 { len.value() } else { 0.0 }
        };
        let (padding_x, padding_y) = store.try_row::<Layout>(node).map_or((0.0, 0.0), |l| {
            (pts(l.padding_left()) + pts(l.padding_right()), pts(l.padding_top()) + pts(l.padding_bottom()))
        });
        let (border_width, border_x, border_y) = store.try_row::<Visual>(node).map_or((0.0, 0.0, 0.0), |v| {
            let is_rtl = nativeview_tables::tables::is_node_rtl(store, node);
            let bb_id = v.box_borders();
            let bb = (!bb_id.is_none())
                .then(|| store.resource::<nativeview_tables::tables::BoxBorders>(bb_id).map(|b| b.to_owned()))
                .flatten();
            let [top, right, bottom, left] = nativeview_tables::tables::BoxBorders::resolve_layout_widths(
                v.border_width(),
                v.border_style(),
                bb.as_ref(),
                is_rtl,
            );
            let bx = left + right;
            let by = top + bottom;
            (bx.max(by) * 0.5, bx, by)
        });
        Self { padding_x, padding_y, border_width, border_x, border_y }
    }

    /// Horizontal inset: `padding_x + border_left + border_right`.
    #[inline]
    #[must_use]
    pub fn x(self) -> f32 {
        self.padding_x + self.border_x
    }

    /// Vertical inset: `padding_y + border_top + border_bottom`.
    #[inline]
    #[must_use]
    pub fn y(self) -> f32 {
        self.padding_y + self.border_y
    }
}

/// Widths of a newline-joined label list ([`LeafMeasureContext::measure_lines`]).
#[derive(Debug, Copy, Clone, PartialEq, Default)]
pub struct LineWidths {
    /// Widest line in points (rounded up).
    pub max_width: f32,
    /// Sum of all line widths in points (each rounded up).
    pub sum_width: f32,
    /// Tallest line in points (rounded up).
    pub max_height: f32,
    /// Number of lines, empty ones included (`0` for empty text).
    pub count: u32,
}

#[inline]
fn non_neg(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { 0.0 }
}

impl LeafMeasureContext<'_> {
    /// The leaf's explicit padding and border ([`LeafInsets::of`]).
    #[inline]
    #[must_use]
    pub fn insets(&self) -> LeafInsets {
        LeafInsets::of(self.store, self.node)
    }

    /// The leaf's authored `Typography` font size and weight, each falling back to the control's
    /// own default (`default_size`, `default_weight`) rather than the inherited text style, the
    /// way native controls ignore inherited body typography.
    #[must_use]
    pub fn authored_font_or(&self, default_size: f32, default_weight: u16) -> (f32, u16) {
        let typo = self.store.try_row::<Typography>(self.node);
        let size = typo
            .as_ref()
            .filter(|t| t.is_font_size_explicit() && t.font_size().is_finite() && t.font_size() > 0.0)
            .map_or(default_size, |t| t.font_size());
        let weight = typo
            .as_ref()
            .filter(|t| t.is_font_weight_explicit() && t.font_weight() > 0)
            .map_or(default_weight, |t| t.font_weight());
        (size, weight)
    }

    /// Measures each line of `lines` (labels joined by [`nativeview_store::lines::join_lines`])
    /// with this leaf's text measurer in `style`, unwrapped, widths rounded up to whole points.
    /// Mirrors C++ `nv::host::leaf_measure_lines`.
    #[must_use]
    pub fn measure_lines(&self, lines: &str, style: &TextStyle<&str>) -> LineWidths {
        let mut out = LineWidths::default();
        if lines.is_empty() {
            return out;
        }
        for line in lines.split('\n') {
            out.count += 1;
            if line.is_empty() {
                continue;
            }
            let (w, h) = self.text_measurer.measure(line, style, None);
            let w = non_neg(w).ceil();
            out.max_width = out.max_width.max(w);
            out.sum_width += w;
            out.max_height = out.max_height.max(non_neg(h).ceil());
        }
        out
    }

    /// Content-box size of a fixed `box_w × box_h` border box (a switch capsule, a checkbox);
    /// known dimensions win. Mirrors C++ `nv::host::leaf_measure_fixed_box`.
    #[must_use]
    pub fn fixed_box(&self, box_w: f32, box_h: f32) -> Size<f32> {
        let insets = self.insets();
        Size {
            width: self.known_dimensions.width.map_or((box_w - insets.x()).max(0.0), non_neg),
            height: self.known_dimensions.height.map_or((box_h - insets.y()).max(0.0), non_neg),
        }
    }

    /// Content-box size of a control whose border box prefers `preferred_w × preferred_h`, shrinks
    /// to a definite available width, and falls to `min_w` under `AvailableSpace::MinContent`;
    /// known dimensions win. Mirrors C++ `nv::host::leaf_measure_clamped_box`.
    #[must_use]
    pub fn clamped_box(&self, preferred_w: f32, preferred_h: f32, min_w: f32) -> Size<f32> {
        let insets = self.insets();
        let content_w = (preferred_w - insets.x()).max(0.0);
        let content_h = (preferred_h - insets.y()).max(0.0);
        let intrinsic_w = match self.available_space.width {
            AvailableSpace::Definite(w) => content_w.min(non_neg(w)),
            AvailableSpace::MinContent => (min_w - insets.x()).max(0.0),
            AvailableSpace::MaxContent => content_w,
        };
        Size {
            width: self.known_dimensions.width.map_or(intrinsic_w, non_neg),
            height: self.known_dimensions.height.map_or(content_h, non_neg),
        }
    }
}

/// Intrinsic content-box measurement hook registered per [`nativeview_store::TableSlot`] on
/// [`crate::StoreLayoutEngine::register_measure_hook`].
///
/// Returning `Some(size)` supplies the leaf's content-box dimensions in logical points (non-finite
/// or negative components clamp to `0.0`; explicit CSS `aspect-ratio` combines with a single known
/// axis matching standard replaced-element sizing); returning `None` falls through to the next
/// matching hook or default `aspect-ratio` / `Size::ZERO` sizing.
pub trait LeafMeasureHook: Send + Sync {
    /// Measures a leaf node's intrinsic content size `(width, height)` in logical points.
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>>;
}

/// Resolves a CSS replaced element's intrinsic `(intrinsic_w, intrinsic_h)` against definite
/// `known` dimensions and an optional explicit CSS `aspect-ratio` (`width / height`), returning
/// `None` when the intrinsic dimensions are non-positive or non-finite.
///
/// Shared by replaced-element [`LeafMeasureHook`] implementations (`Image`, `Svg`, `Video`, etc.)
/// so aspect-ratio transfer stays consistent across Taffy and Yoga with zero allocations.
#[inline]
pub fn replaced_intrinsic_size(
    intrinsic_w: f32,
    intrinsic_h: f32,
    known: Size<Option<f32>>,
    explicit_aspect_ratio: Option<f32>,
) -> Option<Size<f32>> {
    if !intrinsic_w.is_finite()
        || !intrinsic_h.is_finite()
        || intrinsic_w <= 0.0
        || intrinsic_h <= 0.0
    {
        return None;
    }
    let ratio = explicit_aspect_ratio
        .filter(|r| r.is_finite() && *r > 0.0)
        .unwrap_or(intrinsic_w / intrinsic_h);
    let known_w = known.width.filter(|v| v.is_finite());
    let known_h = known.height.filter(|v| v.is_finite());
    let (width, height) = match (known_w, known_h) {
        (Some(w), Some(h)) => (w.max(0.0), h.max(0.0)),
        (Some(w), None) => {
            let w = w.max(0.0);
            let h = w / ratio;
            (w, if h.is_finite() && h >= 0.0 { h } else { 0.0 })
        }
        (None, Some(h)) => {
            let h = h.max(0.0);
            let w = h * ratio;
            (if w.is_finite() && w >= 0.0 { w } else { 0.0 }, h)
        }
        (None, None) => (intrinsic_w, intrinsic_h),
    };
    Some(Size { width, height })
}
