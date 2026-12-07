//! `Visual` (dense), `Typography` / `TextContent` (sparse), `Transform`, `Responsive`.

use nativeview_store::{word_flags, Length, NvTable, Res, Rgba, Str, WordEnum};

use super::resources::{BackgroundFillRes, BoxShadows, ContainerRules, ResponsiveRules};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Overflow {
    #[default]
    Visible = 0,
    Hidden = 1,
    Scroll = 2,
    Auto = 3,
}

/// CSS-accurate inherited visibility (`Inherit` follows parent; explicit `Visible` overrides a
/// `Hidden` ancestor).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Visibility {
    #[default]
    Inherit = 0,
    Visible = 1,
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
    #[default]
    Auto = 0,
    Isolate = 1,
}

/// Paint + compositor inputs every node can have. Dense: read by every paint pass.
#[derive(NvTable)]
#[nv_table(name = "nv.visual", storage = "dense", flags = "publish")]
pub struct Visual {
    #[effect(paint)]
    pub background: Rgba,
    #[effect(paint)]
    pub border_color: Rgba,
    /// Border thickness also insets content (border-box layout).
    #[effect(layout, paint)]
    pub border_width: f32,
    #[effect(paint)]
    pub border_radius: f32,
    #[effect(composite)]
    #[default(1.0)]
    pub opacity: f32,
    #[effect(composite)]
    pub z_index: Option<i32>,
    #[effect(composite)]
    pub isolation: Isolation,
    /// Overflow affects scroll-container sizing (layout) and clipping (paint).
    #[effect(layout, paint)]
    pub overflow_x: Overflow,
    #[effect(layout, paint)]
    pub overflow_y: Overflow,
    #[effect(paint)]
    pub visibility: Visibility,
    #[effect(paint)]
    pub box_shadows: Res<BoxShadows>,
    /// Gradient fills (solid fills use `background`).
    #[effect(paint)]
    pub background_fill: Res<BackgroundFillRes>,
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
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub outer_radius: f32,
    pub stroke_width: f32,
}

impl OutlineOuterBox {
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

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum FontStyle {
    #[default]
    Normal = 0,
    Italic = 1,
    Oblique = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextAlign {
    #[default]
    Start = 0,
    End = 1,
    Left = 2,
    Right = 3,
    Center = 4,
    Justify = 5,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum WhiteSpace {
    #[default]
    Normal = 0,
    NoWrap = 1,
    Pre = 2,
    PreWrap = 3,
    PreLine = 4,
    BreakSpaces = 5,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum WordBreak {
    #[default]
    Normal = 0,
    BreakAll = 1,
    KeepAll = 2,
    BreakWord = 3,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum OverflowWrap {
    #[default]
    Normal = 0,
    Anywhere = 1,
    BreakWord = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum VerticalAlign {
    #[default]
    Baseline = 0,
    Top = 1,
    Middle = 2,
    Bottom = 3,
    Sub = 4,
    Super = 5,
    TextTop = 6,
    TextBottom = 7,
}

/// CSS `user-select` behavior for non-editable text nodes (inherited through [`Typography`]).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum UserSelect {
    #[default]
    Auto = 0,
    None = 1,
    Text = 2,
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
        const UNDERLINE = 1 << 0;
        const OVERLINE = 1 << 1;
        const LINE_THROUGH = 1 << 2;
    }
}

/// Inherited text styling. Hidden word 0 tracks per-field explicit overrides via
/// `#[nv_table(inherited)]`; unset fields inherit branchlessly through `ResolvedRow<Typography>`.
#[derive(NvTable)]
#[nv_table(name = "nv.typography", storage = "sparse", flags = "publish", inherited)]
pub struct Typography {
    #[effect(paint)]
    #[default(Rgba::BLACK)]
    pub color: Rgba,
    #[effect(measure)]
    #[default(16.0)]
    pub font_size: f32,
    /// Points = px; percent = unit-less multiplier × 100; `auto` = `normal`.
    #[effect(measure)]
    #[default(Length::AUTO)]
    pub line_height: Length,
    #[effect(measure)]
    pub letter_spacing: f32,
    #[effect(measure)]
    pub font_family: Str,
    /// Optional positive line clamp (`None` = unlimited; `0` is unrepresentable by type).
    /// Inherited: text runs are separate leaf nodes, so a container's clamp must reach them.
    #[effect(measure)]
    pub max_lines: Option<core::num::NonZeroU16>,
    #[effect(measure)]
    #[default(400u16)]
    pub font_weight: u16,
    #[effect(measure)]
    pub font_style: FontStyle,
    #[effect(measure)]
    pub white_space: WhiteSpace,
    #[effect(measure)]
    pub word_break: WordBreak,
    #[effect(measure)]
    pub overflow_wrap: OverflowWrap,
    #[effect(paint)]
    pub text_align: TextAlign,
    #[effect(paint)]
    pub text_decoration: TextDecoration,
    /// Inherited: an inline element's alignment must reach its separate text-run leaves.
    #[effect(paint)]
    pub vertical_align: VerticalAlign,
    /// Inherited text selectability for non-editable text (`auto` | `none` | `text` | `all`).
    #[effect(paint)]
    pub user_select: UserSelect,
}

const _: () = {
    assert!(<Typography as nativeview_store::NvTable>::DESC.words() == 10);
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
    #[effect(measure, paint, semantics)]
    pub text: Str,
}

/// 2D affine transform (compositor-only).
#[derive(NvTable)]
#[nv_table(name = "nv.transform", storage = "sparse", flags = "publish")]
pub struct Transform {
    #[effect(composite)]
    pub translate_x: f32,
    #[effect(composite)]
    pub translate_y: f32,
    #[effect(composite)]
    #[default(1.0)]
    pub scale_x: f32,
    #[effect(composite)]
    #[default(1.0)]
    pub scale_y: f32,
    #[effect(composite)]
    pub rotate_deg: f32,
    /// Transform origin as a fraction of the box (`0.5` = center).
    #[effect(composite)]
    #[default(0.5)]
    pub origin_x: f32,
    #[effect(composite)]
    #[default(0.5)]
    pub origin_y: f32,
}

/// `@media` visibility gate, responsive `@media` / `@container` rule patches, and `container-name`.
#[derive(NvTable)]
#[nv_table(name = "nv.responsive", storage = "sparse", flags = "publish")]
pub struct Responsive {
    /// `MediaQuery` bytes 0..4 (`min_width_px | max_width_px << 16`); `0` = unconstrained.
    #[effect(layout, paint)]
    pub show_on_widths: u32,
    /// `MediaQuery` bytes 4..8 (`flags | color_scheme << 8 | pointer << 16`).
    #[effect(layout, paint)]
    pub show_on_env: u32,
    #[effect(layout, paint, composite)]
    pub rules: Res<ResponsiveRules>,
    #[effect(layout, paint, composite)]
    pub container_rules: Res<ContainerRules>,
    /// CSS `container-name` (`<custom-ident>` validated by `is_valid_container_name`; empty = unnamed).
    #[effect(layout, paint)]
    pub container_name: Str,
}

const _: () = {
    assert!(Responsive::DESC.defaults.len() == 6);
};

impl Responsive {
    /// Packs a [`crate::media::MediaQuery`] into `(show_on_widths, show_on_env)` words.
    #[inline]
    pub const fn pack_media_query(q: crate::media::MediaQuery) -> (u32, u32) {
        let widths = (q.min_width_px as u32) | ((q.max_width_px as u32) << 16);
        let env = (q.flags as u32)
            | ((q.color_scheme as u32) << 8)
            | ((q.pointer as u32) << 16);
        (widths, env)
    }

    /// Unpacks `(show_on_widths, show_on_env)` back into a [`crate::media::MediaQuery`], returning
    /// `None` when no constraints are active.
    #[inline]
    pub const fn unpack_media_query(widths: u32, env: u32) -> Option<crate::media::MediaQuery> {
        let q = crate::media::MediaQuery {
            min_width_px: (widths & 0xFFFF) as u16,
            max_width_px: ((widths >> 16) & 0xFFFF) as u16,
            flags: (env & 0xFF) as u8,
            color_scheme: ((env >> 8) & 0xFF) as u8,
            pointer: ((env >> 16) & 0xFF) as u8,
            _pad: 0,
        };
        if q.flags == 0 && q.color_scheme == 0 && q.pointer == 0 {
            None
        } else {
            Some(q)
        }
    }
}

impl ResponsiveRef<'_> {
    /// Decodes the packed `show_on` visibility [`crate::media::MediaQuery`], if any.
    #[inline]
    pub fn show_on(&self) -> Option<crate::media::MediaQuery> {
        Responsive::unpack_media_query(self.show_on_widths(), self.show_on_env())
    }
}
