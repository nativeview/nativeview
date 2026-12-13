//! `Visual` (dense), `Typography` / `TextContent` (sparse), `Transform`, `Responsive`.

use nativeview_store::{word_flags, Length, NvTable, Res, Rgba, Str, WordEnum};

pub use super::text_transform::TextTransform;
use super::resources::{BackgroundFillRes, BoxShadows};
use super::ColorSchemeHint;
use crate::font_variation::FontVariations;
use crate::shape::BoxShapeRes;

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
    /// Horizontal overflow clipping/scrolling mode (`overflow-x`).
    #[effect(layout, paint)]
    pub overflow_x: Overflow,
    /// Vertical overflow clipping/scrolling mode (`overflow-y`).
    #[effect(layout, paint)]
    pub overflow_y: Overflow,
    /// Inherited visibility (`visibility`).
    #[effect(paint)]
    pub visibility: Visibility,
    /// Corner curve geometry (`Circular` arc vs `Continuous` G2 squircle; packs into `visibility`'s paint word).
    #[effect(paint)]
    pub corner_curve: CornerCurve,
    /// Per-subtree color-scheme hint for native controls & scrollbars (packs into `visibility`'s paint word).
    #[effect(paint)]
    pub color_scheme: ColorSchemeHint,
    /// Optional drop/inset shadow stack (`box-shadow`).
    #[effect(paint)]
    pub box_shadows: Res<BoxShadows>,
    /// Gradient fills (solid fills use `background`).
    #[effect(paint)]
    pub background_fill: Res<BackgroundFillRes>,
    /// Optional CSS `clip-path` shape (`nv.res.box_shape`): clips paint and hit-testing of the
    /// node and its subtree to a [`crate::BoxShape`].
    #[effect(paint)]
    pub clip_path: Res<BoxShapeRes>,
    /// Optional unified box shape (`nv.res.box_shape`) redefining fill, border, shadow, outline,
    /// overflow clip, and hit-testing geometry.
    #[effect(paint)]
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

/// Font slant style (CSS `font-style`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum FontStyle {
    /// Upright roman glyphs.
    #[default]
    Normal = 0,
    /// True italic typeface glyphs.
    Italic = 1,
    /// Mechanically slanted oblique glyphs.
    Oblique = 2,
}

/// Horizontal text alignment within a line box (CSS `text-align`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextAlign {
    /// Align to the inline start edge (left in LTR, right in RTL).
    #[default]
    Start = 0,
    /// Align to the inline end edge (right in LTR, left in RTL).
    End = 1,
    /// Align to the physical left edge.
    Left = 2,
    /// Align to the physical right edge.
    Right = 3,
    /// Center text horizontally.
    Center = 4,
    /// Stretch inter-word spacing to flush both edges.
    Justify = 5,
}

/// Whitespace collapsing and line-wrapping policy (CSS `white-space`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum WhiteSpace {
    /// Collapse whitespace sequences and wrap lines at soft break opportunities.
    #[default]
    Normal = 0,
    /// Collapse whitespace sequences and suppress soft line wrapping.
    NoWrap = 1,
    /// Preserve whitespace and newlines verbatim without soft wrapping.
    Pre = 2,
    /// Preserve whitespace and newlines while allowing soft wrapping.
    PreWrap = 3,
    /// Collapse spaces/tabs, preserve explicit newlines, and allow soft wrapping.
    PreLine = 4,
    /// Like `PreWrap`, except every preserved space can wrap and take space at line end.
    BreakSpaces = 5,
}

/// Intra-word line-breaking rules (CSS `word-break`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum WordBreak {
    /// Default script-aware word breaking rules.
    #[default]
    Normal = 0,
    /// Allow line breaks between any two characters to prevent overflow.
    BreakAll = 1,
    /// Prevent intra-word breaks in CJK text.
    KeepAll = 2,
    /// Break overflowing unbreakable words arbitrarily.
    BreakWord = 3,
}

/// Overflow wrapping fallback when an unbreakable run exceeds the line width (CSS `overflow-wrap`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverflowWrap {
    /// Break only at normal word boundaries.
    #[default]
    Normal = 0,
    /// Break anywhere when needed, including during min-content intrinsic sizing.
    Anywhere = 1,
    /// Break an otherwise unbreakable word to prevent overflow.
    BreakWord = 2,
}

/// Vertical alignment of inline boxes within a line (CSS `vertical-align`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum VerticalAlign {
    /// Align element baseline with parent baseline.
    #[default]
    Baseline = 0,
    /// Align element top with line box top.
    Top = 1,
    /// Align element midpoint with parent baseline plus half x-height.
    Middle = 2,
    /// Align element bottom with line box bottom.
    Bottom = 3,
    /// Lower baseline to subscript position.
    Sub = 4,
    /// Raise baseline to superscript position.
    Super = 5,
    /// Align element top with parent font top.
    TextTop = 6,
    /// Align element bottom with parent font bottom.
    TextBottom = 7,
}

/// CSS `user-select` behavior for non-editable text nodes (inherited through [`Typography`]).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum UserSelect {
    /// Defer to default platform selection behavior.
    #[default]
    Auto = 0,
    /// Disallow text selection.
    None = 1,
    /// Allow user text selection.
    Text = 2,
    /// Select the entire element atomically on click.
    All = 3,
}

impl UserSelect {
    /// Parses a CSS `user-select` keyword (`auto` | `none` | `text` | `all`, case-insensitive).
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("auto") {
            Some(Self::Auto)
        } else if s.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else if s.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if s.eq_ignore_ascii_case("all") {
            Some(Self::All)
        } else {
            None
        }
    }
}

word_flags! {
    /// `text-decoration-line` bitflags packed into 3 bits.
    pub struct TextDecoration(u8) {
        /// Draw a line beneath the text baseline.
        const UNDERLINE = 1 << 0;
        /// Draw a line above the text ascent.
        const OVERLINE = 1 << 1;
        /// Draw a strikethrough line across the middle of the text.
        const LINE_THROUGH = 1 << 2;
    }
}

/// Inherited text styling. Hidden word 0 tracks per-field explicit overrides via
/// `#[nv_table(inherited)]`; unset fields inherit branchlessly through `ResolvedRow<Typography>`.
#[derive(NvTable)]
#[nv_table(name = "nv.typography", storage = "sparse", flags = "publish", inherited)]
pub struct Typography {
    /// Foreground text color (defaults to black).
    #[effect(paint)]
    #[default(Rgba::BLACK)]
    pub color: Rgba,
    /// Font size in logical pixels (defaults to `16.0`).
    #[effect(measure)]
    #[default(16.0)]
    pub font_size: f32,
    /// Points = px; percent = unit-less multiplier × 100; `auto` = `normal`.
    #[effect(measure)]
    #[default(Length::AUTO)]
    pub line_height: Length,
    /// Additional horizontal tracking between glyphs in logical pixels.
    #[effect(measure)]
    pub letter_spacing: f32,
    /// Comma-separated font family fallback list (`""` = platform UI font).
    #[effect(measure)]
    pub font_family: Str,
    /// Optional positive line clamp (`None` = unlimited; `0` is unrepresentable by type).
    /// Inherited: text runs are separate leaf nodes, so a container's clamp must reach them.
    #[effect(measure)]
    pub max_lines: Option<core::num::NonZeroU16>,
    /// Numeric OpenType font weight (`100..=900`, defaults to `400`).
    #[effect(measure)]
    #[default(400u16)]
    pub font_weight: u16,
    /// Font slant (`Normal`, `Italic`, or `Oblique`).
    #[effect(measure)]
    pub font_style: FontStyle,
    /// Whitespace collapsing and wrapping policy.
    #[effect(measure)]
    pub white_space: WhiteSpace,
    /// Intra-word line-breaking policy.
    #[effect(measure)]
    pub word_break: WordBreak,
    /// Fallback overflow wrapping policy.
    #[effect(measure)]
    pub overflow_wrap: OverflowWrap,
    /// Case transformation (`None`, `Uppercase`, `Lowercase`, or `Capitalize`).
    #[effect(measure)]
    pub text_transform: TextTransform,
    /// Horizontal paragraph alignment.
    #[effect(paint)]
    pub text_align: TextAlign,
    /// Active text decoration lines (`UNDERLINE`, `OVERLINE`, `LINE_THROUGH`).
    #[effect(paint)]
    pub text_decoration: TextDecoration,
    /// Inherited: an inline element's alignment must reach its separate text-run leaves.
    #[effect(paint)]
    pub vertical_align: VerticalAlign,
    /// Inherited text selectability for non-editable text (`auto` | `none` | `text` | `all`).
    #[effect(paint)]
    pub user_select: UserSelect,
    /// Inherited OpenType variable-font axis settings (`nv.res.font_variations`; CSS
    /// `font-variation-settings`).
    #[effect(measure)]
    pub font_variations: Res<FontVariations>,
}

const _: () = {
    assert!(<Visual as nativeview_store::NvTable>::DESC.words() <= 32);
    assert!(<Typography as nativeview_store::NvTable>::DESC.words() == 11);
};

/// Resolves explicitly set inherited `(font_size, font_weight)` for `id` by walking [`Typography`]
/// rows up the ancestor chain using `InheritedTable` explicit-field bits (0-alloc).
#[inline]
pub fn resolve_inherited_font_explicit(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> (Option<f32>, Option<u16>) {
    use nativeview_store::NvTable;
    let size_bit = Typography::FONT_SIZE.explicit_mask();
    let weight_bit = Typography::FONT_WEIGHT.explicit_mask();
    let mut font_size = None;
    let mut font_weight = None;
    let mut cur = Some(id);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(words) = store.words(n, Typography::slot()) {
            let explicit = words.first().copied().unwrap_or(0);
            if (explicit & (size_bit | weight_bit)) != 0
                && let Some(row) = store.try_row::<Typography>(n)
            {
                if font_size.is_none() && (explicit & size_bit) != 0 {
                    let s = row.font_size();
                    if s.is_finite() && s > 0.0 {
                        font_size = Some(s);
                    }
                }
                if font_weight.is_none() && (explicit & weight_bit) != 0 {
                    let w = row.font_weight();
                    if w > 0 {
                        font_weight = Some(w);
                    }
                }
                if font_size.is_some() && font_weight.is_some() {
                    break;
                }
            }
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    (font_size, font_weight)
}

/// Resolves the nearest explicitly set inherited `Typography::font_variations` resource id for
/// `id` by walking up the ancestor chain (0-alloc; returns `ResourceId::NONE` if unset).
#[inline]
pub fn resolve_inherited_font_variations(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> nativeview_store::ResourceId {
    let mut cur = Some(id);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(row) = store.try_row::<Typography>(n)
            && row.is_font_variations_explicit()
        {
            return row.font_variations();
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    nativeview_store::ResourceId::NONE
}

/// Resolves inherited `(font_size, font_weight)` for `id`, falling back to
/// `(default_font_size, default_font_weight)` when neither `id` nor any ancestor sets them.
#[inline]
pub fn resolve_inherited_font(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
    default_font_size: f32,
    default_font_weight: u16,
) -> (f32, u16) {
    let (fs, fw) = resolve_inherited_font_explicit(store, id);
    (
        fs.unwrap_or(default_font_size),
        fw.unwrap_or(default_font_weight),
    )
}

/// Resolves a plugin's font size against an already-computed scene `resolved_size`: keeps explicit
/// store `Typography::FONT_SIZE` or non-default state-rule overrides, otherwise falls back to
/// `default_font_size` (e.g. `14.0`).
#[inline]
pub fn resolve_inherited_font_or_override(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
    resolved_size: f32,
    default_font_size: f32,
) -> f32 {
    if resolve_inherited_font_explicit(store, id).0.is_some()
        || (resolved_size - 16.0).abs() > f32::EPSILON
    {
        resolved_size
    } else {
        default_font_size
    }
}

/// Text run content. Presence makes a node a text leaf (DOM inline text, `UILabel`, measured
/// leaf in layout).
#[derive(NvTable)]
#[nv_table(
    name = "nv.text",
    storage = "sparse",
    flags = "publish | inline_context | inherits_typography",
    priority = 10
)]
pub struct TextContent {
    /// UTF-8 text payload rendered by this leaf node.
    #[effect(measure, paint, semantics)]
    pub text: Str,
}

/// 2D affine transform (compositor-only).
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
    /// Clockwise rotation angle in degrees.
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
}

/// Alpha-channel drop shadow (`filter: drop-shadow(...)` on web; alpha-aware layer shadow on
/// native hosts). Follows transparent image/SVG silhouettes instead of the rectangular border box.
#[derive(NvTable)]
#[nv_table(name = "nv.drop_shadow", storage = "sparse", flags = "publish")]
pub struct DropShadow {
    /// Horizontal shadow offset in logical pixels.
    #[effect(paint)]
    pub offset_x: f32,
    /// Vertical shadow offset in logical pixels.
    #[effect(paint)]
    pub offset_y: f32,
    /// Non-negative Gaussian blur radius in logical pixels.
    #[effect(paint)]
    pub blur_radius: f32,
    /// Shadow fill color (`a == 0` disables the drop shadow).
    #[effect(paint)]
    pub color: Rgba,
}

/// Repeating geometric background pattern kind.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum PatternKind {
    /// No background pattern (mask-only if `mask_end > mask_start`).
    #[default]
    None = 0,
    /// Repeating dot matrix (`radial-gradient` + `background-size`).
    Dots = 1,
    /// Repeating orthogonal line grid (`linear-gradient` horizontal + vertical + `background-size`).
    Grid = 2,
    /// Repeating diagonal stripes (`repeating-linear-gradient`).
    Stripes = 3,
    /// Repeating concentric rings (`repeating-radial-gradient`).
    Rings = 4,
}

/// Repeating geometric background pattern and/or linear gradient fade mask (`mask-image`).
#[derive(NvTable)]
#[nv_table(name = "nv.background_pattern", storage = "sparse", flags = "publish")]
pub struct BackgroundPattern {
    /// Pattern geometry kind.
    #[effect(paint)]
    pub kind: PatternKind,
    /// Pattern foreground color.
    #[effect(paint)]
    pub color: Rgba,
    /// Cell spacing / repeat period in logical pixels (`> 0`).
    #[effect(paint)]
    pub spacing: f32,
    /// Dot radius or line thickness in logical pixels (`> 0`).
    #[effect(paint)]
    pub stroke: f32,
    /// Stripe angle in CSS degrees (`0°` = bottom->top, `45°` = diagonal).
    #[effect(paint)]
    pub angle_deg: f32,
    /// Normalized horizontal center (`0.0..=1.0`, default `0.5`) for concentric rings.
    #[effect(paint)]
    #[default(0.5)]
    pub center_x: f32,
    /// Normalized vertical center (`0.0..=1.0`, default `0.5`) for concentric rings.
    #[effect(paint)]
    #[default(0.5)]
    pub center_y: f32,
    /// Linear fade mask angle in CSS degrees.
    #[effect(paint)]
    pub mask_angle_deg: f32,
    /// Normalized transparent-end stop (`0.0..=1.0`) for `mask-image`.
    #[effect(paint)]
    pub mask_start: f32,
    /// Normalized opaque-start stop (`0.0..=1.0`) for `mask-image` (`> mask_start` enables mask).
    #[effect(paint)]
    pub mask_end: f32,
}

/// Backdrop filter effects (`backdrop-filter: blur(...) saturate(...)` on web; material blur on native).
#[derive(NvTable)]
#[nv_table(name = "nv.backdrop_filter", storage = "sparse", flags = "publish")]
pub struct BackdropFilter {
    /// Gaussian blur radius in logical pixels (`<= 0` disables blur).
    #[effect(paint)]
    pub blur_radius: f32,
    /// Color saturation multiplier (`1.0` = unchanged, `1.8` = `saturate(180%)`).
    #[effect(paint)]
    #[default(1.0)]
    pub saturate: f32,
}

pub use super::responsive::{Responsive, ResponsiveMut, ResponsiveRef};
