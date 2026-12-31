//! `Visual` (dense), `Transform`, `Responsive`.

use nativeview_store::{NvTable, Res, Rgba, WordEnum};

use super::resources::{BackgroundFillRes, BoxBorders, BoxShadows, MaskImageRes, TextHighlights};
use super::ColorSchemeHint;
use crate::filter::FilterListRes;
use crate::shape::{BoxShapeRes, CornerKind};

/// Content clipping and scrolling behavior along a single axis (CSS `overflow-x` / `overflow-y`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Overflow {
    /// Content is not clipped and may render outside the box.
    #[default]
    Visible = 0,
    /// Overflowing content is clipped without scrollbars (creates a CSS scroll container).
    Hidden = 1,
    /// Overflowing content is clipped and scrollable with scrollbars.
    Scroll = 2,
    /// Overflowing content is clipped and scrollable when it overflows.
    Auto = 3,
    /// CSS Overflow 3 `overflow: clip`: clips paint and hit-testing without creating a scroll
    /// container or zeroing flexbox automatic minimum size (`min-width: auto` / `min-height: auto`).
    Clip = 4,
}

impl Overflow {
    /// Returns `true` when this overflow mode clips paint and hit-testing (`Hidden | Scroll | Auto | Clip`).
    #[inline(always)]
    pub const fn clips(self) -> bool {
        !matches!(self, Self::Visible)
    }

    /// Returns `true` when this overflow mode allows user scrolling (`Scroll | Auto`).
    #[inline(always)]
    pub const fn is_scrollable(self) -> bool {
        matches!(self, Self::Scroll | Self::Auto)
    }

    /// Returns `true` when this overflow mode establishes a CSS scroll container (`Hidden | Scroll | Auto`),
    /// which zeroes flexbox automatic minimum size (`Overflow::Clip` does **not**).
    #[inline(always)]
    pub const fn is_css_scroll_container(self) -> bool {
        matches!(self, Self::Hidden | Self::Scroll | Self::Auto)
    }
}

/// Corner rounding curve geometry (`Circular` standard arc vs `Continuous` G2 squircle).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CornerCurve {
    /// Standard circular corner arc (`CALayerCornerCurveCircular` / CSS `corner-shape: round`).
    #[default]
    Circular = 0,
    /// Continuous G2 curvature squircle (`kCACornerCurveContinuous` / CSS `corner-shape: squircle`).
    Continuous = 1,
}

/// Controls whether a box uses explicit radii or computes concentric radii from its enclosing
/// rounded container (`Visual::corner_radius_mode`, packed into W8 bit 12).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CornerRadiusMode {
    /// Use explicit `border_radius` / `border_shape` corners (default).
    #[default]
    Explicit = 0,
    /// Derive per-corner radii concentrically from the enclosing rounded container or hardware
    /// display corners (`(outer - inset).max(border_radius)`).
    Concentric = 1,
}

/// Controls how isolated one-sided / opposite-sided solid borders meet rounded box corners
/// (`Visual::border_corner_join`, packed into W8 bit 13).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BorderCornerJoin {
    /// Isolated 1-sided / opposite-sided solid borders clip straight and flush to the outer contour.
    #[default]
    FlatClip = 0,
    /// Raw CSS inner-arc curving around rounded corners even on isolated 1-sided borders.
    FollowCurve = 1,
}

/// Composable uniform corner shape keyword packed into `Visual` W8 (CSS `corner-shape`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CornerShapeKind {
    /// Standard circular quarter-arc (`corner-shape: round`, default).
    #[default]
    Round = 0,
    /// Apple-style G2 curvature-continuous squircle (`corner-shape: squircle`).
    Squircle = 1,
    /// Straight diagonal chamfer (`corner-shape: bevel`).
    Bevel = 2,
    /// Concave circular quarter-arc (`corner-shape: scoop`).
    Scoop = 3,
    /// Concave 90° rectangular step (`corner-shape: notch`).
    Notch = 4,
    /// Sharp 90° square corner (`corner-shape: square`).
    Square = 5,
}

impl CornerShapeKind {
    /// Single-source mapping from packed [`CornerShapeKind`] discriminant to [`CornerKind`].
    const KINDS: [(Self, CornerKind); 6] = [
        (Self::Round, CornerKind::Round),
        (Self::Squircle, CornerKind::Squircle),
        (Self::Bevel, CornerKind::Bevel),
        (Self::Scoop, CornerKind::Scoop),
        (Self::Notch, CornerKind::Notch),
        (Self::Square, CornerKind::Round),
    ];

    /// Maps this packed enum to the corresponding [`CornerKind`] (for `Square`, returns
    /// `CornerKind::Round` because square corners zero out the radius).
    #[inline(always)]
    pub const fn to_corner_kind(self) -> CornerKind {
        Self::KINDS[self as usize].1
    }

    /// Converts a keyword [`CornerKind`] into a packed [`CornerShapeKind`], returning `None`
    /// for parameterized `Superellipse(k)` / `Smooth(s)` values.
    #[inline(always)]
    pub const fn from_corner_kind(kind: CornerKind) -> Option<Self> {
        match kind {
            CornerKind::Round => Some(Self::Round),
            CornerKind::Squircle => Some(Self::Squircle),
            CornerKind::Bevel => Some(Self::Bevel),
            CornerKind::Scoop => Some(Self::Scoop),
            CornerKind::Notch => Some(Self::Notch),
            CornerKind::Superellipse(_) | CornerKind::Smooth(_) => None,
        }
    }

    /// Resolves the effective uniform [`CornerKind`] combining `self` with legacy
    /// [`CornerCurve::Continuous`] when `self == Self::Round`.
    #[inline(always)]
    pub const fn resolve_with_curve(self, curve: CornerCurve) -> CornerKind {
        match self {
            Self::Round => match curve {
                CornerCurve::Circular => CornerKind::Round,
                CornerCurve::Continuous => CornerKind::Squircle,
            },
            other => other.to_corner_kind(),
        }
    }
}

/// Border and outline stroke style (`solid`, `dashed`, `dotted`, `double`, `none`).
///
/// `Solid = 0` (`#[default]`) so unattached zero dense `Visual` rows default naturally to `Solid`
/// on every host.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BorderStyle {
    /// Continuous solid stroke (`solid`, default).
    #[default]
    Solid = 0,
    /// Dashed stroke (`dashed`).
    Dashed = 1,
    /// Dotted stroke (`dotted`).
    Dotted = 2,
    /// Double-line stroke (`double`).
    Double = 3,
    /// No stroke (`none`).
    None = 4,
}

/// CSS-accurate inherited visibility (`Inherit` follows parent; explicit `Visible` overrides a
/// `Hidden` ancestor).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Visibility {
    /// Inherit visibility from the parent node.
    #[default]
    Inherit = 0,
    /// Explicitly visible, even inside a `Hidden` ancestor.
    Visible = 1,
    /// Hidden from paint/hit-testing while preserving layout space.
    Hidden = 2,
}

impl Visibility {
    /// Resolves whether a node is effectively hidden under CSS visibility inheritance rules.
    #[inline(always)]
    pub const fn resolve(self, inherited_hidden: bool) -> bool {
        match self {
            Self::Hidden => true,
            Self::Visible => false,
            Self::Inherit => inherited_hidden,
        }
    }
}

/// Matches Web CSS emission threshold (`(opacity - 1.0).abs() > 1e-4`); seals NaN/Inf to opaque.
pub const OPACITY_OPAQUE_THRESHOLD: f32 = 1.0 - 1e-4;

/// Returns `true` when `opacity` is finite and strictly below [`OPACITY_OPAQUE_THRESHOLD`],
/// establishing a CSS stacking context and offscreen opacity group.
#[inline(always)]
pub const fn is_translucent_opacity(opacity: f32) -> bool {
    opacity.is_finite() && opacity < OPACITY_OPAQUE_THRESHOLD
}

/// CSS `isolation` mode (`auto` vs `isolate`, creating a stacking context).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Isolation {
    /// Do not force a new stacking context.
    #[default]
    Auto = 0,
    /// Always create a new isolated stacking context (`isolation: isolate`).
    Isolate = 1,
}

/// CSS `mix-blend-mode` compositing blend mode (packed into `Visual` W5 alongside `isolation`;
/// 5 bits, 0 extra words). Any non-[`Normal`](Self::Normal) mode establishes a stacking context.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BlendMode {
    /// Standard source-over compositing (`normal`, default; does not create a stacking context).
    #[default]
    Normal = 0,
    /// `multiply`
    Multiply = 1,
    /// `screen`
    Screen = 2,
    /// `overlay`
    Overlay = 3,
    /// `darken`
    Darken = 4,
    /// `lighten`
    Lighten = 5,
    /// `color-dodge`
    ColorDodge = 6,
    /// `color-burn`
    ColorBurn = 7,
    /// `hard-light`
    HardLight = 8,
    /// `soft-light`
    SoftLight = 9,
    /// `difference`
    Difference = 10,
    /// `exclusion`
    Exclusion = 11,
    /// `hue`
    Hue = 12,
    /// `saturation`
    Saturation = 13,
    /// `color`
    Color = 14,
    /// `luminosity`
    Luminosity = 15,
    /// `plus-lighter` (Porter-Duff additive lighter)
    PlusLighter = 16,
}

impl BlendMode {
    /// Returns `true` when this blend mode is [`BlendMode::Normal`].
    #[inline(always)]
    pub const fn is_normal(self) -> bool {
        matches!(self, Self::Normal)
    }
}

/// Paint + compositor inputs every node can have. Dense: read by every paint pass.
#[derive(NvTable)]
#[nv_table(name = "nv.visual", storage = "dense", flags = "publish")]
pub struct Visual {
    /// Solid background fill color (transparent by default).
    #[effect(paint)]
    pub background: Rgba,
    /// Border stroke color.
    #[effect(paint)]
    pub border_color: Rgba,
    /// Border thickness also insets content (border-box layout).
    #[effect(layout, paint)]
    pub border_width: f32,
    /// Uniform corner radius in logical pixels.
    #[effect(paint)]
    pub border_radius: f32,
    /// Group opacity in `0.0..=1.0` (values below [`OPACITY_OPAQUE_THRESHOLD`] create a stacking context).
    #[effect(composite)]
    #[default(1.0)]
    pub opacity: f32,
    /// Optional explicit stacking order (`z-index`; `None` = `auto`).
    #[effect(composite)]
    pub z_index: Option<i32>,
    /// Stacking-context isolation mode (`isolation`).
    #[effect(composite)]
    pub isolation: Isolation,
    /// CSS `mix-blend-mode` compositing mode (packs into W5 alongside `isolation`; 0 extra words).
    #[effect(composite)]
    pub mix_blend_mode: BlendMode,
    /// Horizontal overflow clipping/scrolling mode (`overflow-x`).
    #[effect(layout, paint)]
    pub overflow_x: Overflow,
    /// Vertical overflow clipping/scrolling mode (`overflow-y`).
    #[effect(layout, paint)]
    pub overflow_y: Overflow,
    /// Uniform border stroke style (`solid`, `dashed`, `dotted`, `double`, `none`; `None` collapses
    /// layout border width to `0.0`, so it packs into W7 with `overflow_{x,y}` as `layout + paint`).
    #[effect(layout, paint)]
    pub border_style: BorderStyle,
    /// Inherited visibility (`visibility`).
    #[effect(paint)]
    pub visibility: Visibility,
    /// Corner curve geometry (`Circular` arc vs `Continuous` G2 squircle; packs into `visibility`'s paint word).
    #[effect(paint)]
    #[witness(crate::usage::BOX_SHAPE)]
    pub corner_curve: CornerCurve,
    /// Per-subtree color-scheme hint for native controls & scrollbars (packs into `visibility`'s paint word).
    #[effect(paint)]
    #[witness(crate::usage::COLOR_SCHEME)]
    pub color_scheme: ColorSchemeHint,
    /// Composable uniform corner shape (`round`, `squircle`, `bevel`, `scoop`, `notch`, `square`; packs into `visibility`'s paint word).
    #[effect(paint)]
    #[witness(crate::usage::BOX_SHAPE)]
    pub corner_shape: CornerShapeKind,
    /// Outline stroke style (`solid`, `dashed`, `dotted`, `double`, `none`; packs into `visibility`'s paint word).
    #[effect(paint)]
    pub outline_style: BorderStyle,
    /// When `true`, `border_shape` `BoxShape::Rect` corners encode logical `[SS, SE, EE, ES]` and mirror horizontally in RTL (packs into `visibility`'s paint word).
    #[effect(paint)]
    pub corners_logical: bool,
    /// Whether corner radii are explicit or concentrically derived from the enclosing container (packs into `visibility`'s paint word, W8 bit 12).
    #[effect(paint)]
    #[witness(crate::usage::CONCENTRIC_CORNERS)]
    pub corner_radius_mode: CornerRadiusMode,
    /// Whether isolated 1-sided / opposite-sided solid borders clip straight (`FlatClip`) or curve along inner arcs (`FollowCurve`, packs into `visibility`'s paint word, W8 bit 13).
    #[effect(paint)]
    pub border_corner_join: BorderCornerJoin,
    /// Optional per-side borders and decoupled layout-neutral focus ring (`nv.res.box_borders`).
    #[effect(layout, paint)]
    #[witness(crate::usage::BOX_BORDERS)]
    pub box_borders: Res<BoxBorders>,
    /// Optional drop/inset shadow stack (`box-shadow`).
    #[effect(paint)]
    #[witness(crate::usage::BOX_SHADOWS)]
    pub box_shadows: Res<BoxShadows>,
    /// Gradient fills (solid fills use `background`).
    #[effect(paint)]
    #[witness(crate::usage::BACKGROUND_FILL)]
    pub background_fill: Res<BackgroundFillRes>,
    /// Optional CSS `clip-path` shape (`nv.res.box_shape`): clips paint and hit-testing of the
    /// node and its subtree to a [`crate::BoxShape`].
    #[effect(paint)]
    #[witness(crate::usage::BOX_SHAPE)]
    pub clip_path: Res<BoxShapeRes>,
    /// Optional unified box shape (`nv.res.box_shape`) redefining fill, border, shadow, outline,
    /// overflow clip, and hit-testing geometry.
    #[effect(paint)]
    #[witness(crate::usage::BOX_SHAPE)]
    pub border_shape: Res<BoxShapeRes>,
    /// Layout-neutral outline color (never affects layout sizing).
    #[effect(paint)]
    pub outline_color: Rgba,
    /// Layout-neutral outline stroke thickness in logical pixels (never affects layout sizing).
    #[effect(paint)]
    pub outline_width: f32,
    /// Distance between border box edge and outline inner edge (positive = outward, negative = inward).
    #[effect(paint)]
    pub outline_offset: f32,
    /// Filter functions applied to the node and its subtree (`filter`, `nv.res.filter_list`); a
    /// present list creates a stacking context.
    #[effect(paint)]
    #[witness(crate::usage::FILTER)]
    pub filter: Res<FilterListRes>,
    /// Filter functions applied to what is painted behind the node, inside its border shape
    /// (`backdrop-filter`, `nv.res.filter_list`); a present list creates a stacking context.
    #[effect(paint)]
    #[witness(crate::usage::FILTER)]
    pub backdrop_filter: Res<FilterListRes>,
    /// Optional CSS `mask-image` / `mask-mode` (`nv.res.mask_image`); a present mask creates a
    /// stacking context.
    #[effect(paint)]
    #[witness(crate::usage::MASK_IMAGE)]
    pub mask_image: Res<MaskImageRes>,
    /// Optional active text selection & find-in-page highlight spans (`nv.res.text_highlights`).
    #[effect(paint)]
    #[witness(crate::usage::TEXT_HIGHLIGHTS)]
    pub text_highlights: Res<TextHighlights>,
}

/// Outward paint/damage expansion beyond a node's border box caused by an outline.
/// Returns `0.0` when `width` is non-positive/non-finite or when a negative `offset` keeps the
/// entire outline inside the border box (`offset + width <= 0`).
#[inline]
pub const fn outline_outset_extent(width: f32, offset: f32) -> f32 {
    if !width.is_finite() || width <= 0.0 {
        return 0.0;
    }
    let off = if offset.is_finite() { offset } else { 0.0 };
    let extent = off + width;
    if extent.is_finite() && extent > 0.0 { extent } else { 0.0 }
}

/// Resolved outer box + corner radius for painting a CSS-accurate layout-neutral outline around a
/// border box `(x, y, width, height)` with corner radius `border_radius`.
///
/// The outline fills the ring between `outer` (radius `outer_radius`) and `outer.inset(stroke_width)`
/// (radius `(outer_radius - stroke_width).max(0.0)`), matching CSS `outline` + `outline-offset`
/// for positive, zero, and negative offsets. Returns `None` when the outline is invisible or
/// collapses to an empty box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutlineOuterBox {
    /// Outer X coordinate of the outline ring in logical pixels.
    pub x: f32,
    /// Outer Y coordinate of the outline ring in logical pixels.
    pub y: f32,
    /// Outer width of the outline ring in logical pixels.
    pub width: f32,
    /// Outer height of the outline ring in logical pixels.
    pub height: f32,
    /// Outer corner radius matching the inset border box curvature.
    pub outer_radius: f32,
    /// Outline stroke thickness in logical pixels.
    pub stroke_width: f32,
}

impl OutlineOuterBox {
    /// Computes the outer ring geometry for a border box and outline parameters, returning `None`
    /// if the outline has zero/non-finite dimensions or collapses completely.
    #[inline]
    pub fn compute(
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        border_radius: f32,
        outline_width: f32,
        outline_offset: f32,
    ) -> Option<Self> {
        if !x.is_finite()
            || !y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
            || !outline_width.is_finite()
            || outline_width <= 0.0
        {
            return None;
        }
        let off = if outline_offset.is_finite() { outline_offset } else { 0.0 };
        let outset = off + outline_width;
        let mid = off + 0.5 * outline_width;
        let ox = x - outset;
        let oy = y - outset;
        let ow = width + 2.0 * outset;
        let oh = height + 2.0 * outset;
        let sw = width + 2.0 * mid;
        let sh = height + 2.0 * mid;
        if !outset.is_finite()
            || !mid.is_finite()
            || !ox.is_finite()
            || !oy.is_finite()
            || !ow.is_finite()
            || !oh.is_finite()
            || !sw.is_finite()
            || !sh.is_finite()
            || ow <= 0.0
            || oh <= 0.0
            || sw <= 0.0
            || sh <= 0.0
        {
            return None;
        }
        let br = if border_radius.is_finite() && border_radius > 0.0 {
            border_radius.min(width * 0.5).min(height * 0.5)
        } else {
            0.0
        };
        let outer_radius = if br > 0.0 {
            (br + outset).max(0.0).min(ow * 0.5).min(oh * 0.5)
        } else {
            0.0
        };
        if !outer_radius.is_finite() {
            return None;
        }
        Some(Self {
            x: ox,
            y: oy,
            width: ow,
            height: oh,
            outer_radius,
            stroke_width: outline_width,
        })
    }
}

/// CSS `transform-style` mode controlling whether children render in the element's 3D space or
/// flatten onto its 2D plane.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TransformStyle {
    /// Flatten children into the element's 2D plane (`transform-style: flat`).
    #[default]
    Flat = 0,
    /// Preserve children in the element's 3D space (`transform-style: preserve-3d`).
    Preserve3d = 1,
}

/// CSS `backface-visibility` mode controlling whether a box remains visible and hit-testable when
/// rotated to face away from the viewer.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BackfaceVisibility {
    /// Back face remains visible (`backface-visibility: visible`).
    #[default]
    Visible = 0,
    /// Back face is hidden from paint and hit-testing (`backface-visibility: hidden`).
    Hidden = 1,
}

/// 2D/3D affine & projective transform (compositor-only).
#[derive(NvTable)]
#[nv_table(name = "nv.transform", storage = "sparse", flags = "publish")]
pub struct Transform {
    /// Horizontal translation in logical pixels.
    #[effect(composite)]
    pub translate_x: f32,
    /// Vertical translation in logical pixels.
    #[effect(composite)]
    pub translate_y: f32,
    /// Horizontal scale factor (`1.0` = identity).
    #[effect(composite)]
    #[default(1.0)]
    pub scale_x: f32,
    /// Vertical scale factor (`1.0` = identity).
    #[effect(composite)]
    #[default(1.0)]
    pub scale_y: f32,
    /// Clockwise Z-axis rotation angle in degrees (`rotate` / `rotateZ`).
    #[effect(composite)]
    pub rotate_deg: f32,
    /// Horizontal transform origin as a fraction of the box (`0.5` = center).
    #[effect(composite)]
    #[default(0.5)]
    pub origin_x: f32,
    /// Vertical transform origin as a fraction of the box (`0.5` = center).
    #[effect(composite)]
    #[default(0.5)]
    pub origin_y: f32,
    /// X-axis rotation angle in degrees (`rotateX`).
    #[effect(composite)]
    pub rotate_x: f32,
    /// Y-axis rotation angle in degrees (`rotateY`).
    #[effect(composite)]
    pub rotate_y: f32,
    /// Z-axis translation in logical pixels (`translateZ`, positive = toward viewer).
    #[effect(composite)]
    pub translate_z: f32,
    /// Perspective distance in logical pixels (`<= 0.0` = none / orthographic).
    #[effect(composite)]
    pub perspective: f32,
    /// Horizontal perspective origin as a fraction of the box (`0.5` = center).
    #[effect(composite)]
    #[default(0.5)]
    pub perspective_origin_x: f32,
    /// Vertical perspective origin as a fraction of the box (`0.5` = center).
    #[effect(composite)]
    #[default(0.5)]
    pub perspective_origin_y: f32,
    /// Whether children share this node's 3D rendering space (`Flat` vs `Preserve3d`).
    #[effect(composite)]
    pub transform_style: TransformStyle,
    /// Whether the back face is visible or culled from paint and hit-testing (`Visible` vs `Hidden`).
    #[effect(composite)]
    pub backface_visibility: BackfaceVisibility,
    /// Horizontal shear angle in degrees (`skewX`).
    #[effect(composite)]
    pub skew_x: f32,
    /// Vertical shear angle in degrees (`skewY`).
    #[effect(composite)]
    pub skew_y: f32,
}

/// Number of `u32` words occupied by one [`Transform`] table row.
pub const TRANSFORM_WORDS: usize = <Transform as NvTable>::DESC.words();

pub use super::responsive::{Responsive, ResponsiveMut, ResponsiveRef};

const _: () = assert!(<Visual as NvTable>::DESC.words() <= 32);
const _: () = assert!(TRANSFORM_WORDS <= 16);
