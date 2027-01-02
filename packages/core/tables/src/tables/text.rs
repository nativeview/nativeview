//! Inherited text styling (`Typography`), text leaf content (`TextContent`), list markers, and
//! their text enums.

use nativeview_store::{word_flags, Length, NvTable, Res, Rgba, Str, TextRes, WordEnum};

pub use super::list_marker::{GeneratedText, ListStylePosition, ListStyleType};
pub use super::text_transform::TextTransform;
use crate::font_settings::{FontFeatures, FontVariations};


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

/// Line wrapping algorithm for headings and prose blocks (CSS `text-wrap`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextWrap {
    /// Standard greedy line wrapping (`text-wrap: wrap`).
    #[default]
    Wrap = 0,
    /// Suppress soft line wrapping (`text-wrap: nowrap`).
    NoWrap = 1,
    /// Equalize line widths across headings and short multi-line blocks (`text-wrap: balance`).
    Balance = 2,
    /// Avoid short orphan words on the final line of a paragraph (`text-wrap: pretty`).
    Pretty = 3,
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

impl VerticalAlign {
    /// Font-size multiplier a synthesized superscript or subscript applies to the size it
    /// inherits (an explicit `font_size` on the same node wins).
    pub const SCRIPT_FONT_SCALE: f32 = 0.6;
    /// Baseline raise of [`Self::Super`] in em of the parent font size.
    pub const SUPER_SHIFT_EM: f32 = 0.3;
    /// Baseline drop of [`Self::Sub`] in em of the parent font size.
    pub const SUB_SHIFT_EM: f32 = 0.15;

    /// `true` for [`Self::Super`] and [`Self::Sub`], which core resolves into a smaller size and a
    /// baseline shift for text.
    #[inline]
    pub const fn is_script(self) -> bool {
        matches!(self, Self::Super | Self::Sub)
    }

    /// Baseline shift (logical points, positive raises) this value adds over a parent whose font
    /// size is `parent_font_size`.
    #[inline]
    pub fn baseline_shift(self, parent_font_size: f32) -> f32 {
        match self {
            Self::Super => parent_font_size * Self::SUPER_SHIFT_EM,
            Self::Sub => -parent_font_size * Self::SUB_SHIFT_EM,
            _ => 0.0,
        }
    }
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

/// What marks the cut where [`Typography::max_lines`] truncates text (CSS `text-overflow`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextOverflow {
    /// The platform's ellipsis (`…`), drawn by the host's own text engine.
    #[default]
    Ellipsis = 0,
    /// Nothing: the text ends at the last whole character that fits.
    Clip = 1,
    /// [`Typography::text_overflow_token`] (CSS `text-overflow: "<string>"`).
    Token = 2,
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

impl TextDecoration {
    /// The points an offset of an underline stands for: itself, or a percentage of the font size
    /// (CSS: of `1em`). `None` is `auto`, and so is a unit that a line of text has no size for.
    #[inline]
    pub fn underline_offset_points(offset: Length, font_size: f32) -> Option<f32> {
        let points = if offset.is_percent() {
            offset.value() * font_size / 100.0
        } else if offset.is_points() {
            offset.value()
        } else {
            return None;
        };
        points.is_finite().then_some(points)
    }

    /// The points a thickness of a line stands for, like [`Self::underline_offset_points`]. A
    /// negative one is `auto`.
    #[inline]
    pub fn thickness_points(thickness: Length, font_size: f32) -> Option<f32> {
        Self::underline_offset_points(thickness, font_size).filter(|&points| points >= 0.0)
    }
}

/// Stroke style for text decoration lines (CSS `text-decoration-style`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum TextDecorationStyle {
    /// Single continuous line (`solid`).
    #[default]
    Solid = 0,
    /// Parallel double line (`double`).
    Double = 1,
    /// Dotted line pattern (`dotted`).
    Dotted = 2,
    /// Dashed line pattern (`dashed`).
    Dashed = 3,
    /// Sinusoidal wavy line (`wavy`).
    Wavy = 4,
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
    /// Comma-separated font family fallback list (`nv.res.text`; `NONE` / `""` = platform UI font).
    #[effect(measure)]
    pub font_family: Res<TextRes>,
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
    /// Line-wrapping algorithm (`Wrap`, `NoWrap`, `Balance`, `Pretty`; CSS `text-wrap`).
    #[effect(measure)]
    pub text_wrap: TextWrap,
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
    /// Decoration line stroke pattern (`Solid`, `Double`, `Dotted`, `Dashed`, `Wavy`; packs into
    /// W9 `paint` with 0 extra table words).
    #[effect(paint)]
    pub text_decoration_style: TextDecorationStyle,
    /// Inherited: an inline element's alignment must reach its separate text-run leaves.
    #[effect(paint)]
    pub vertical_align: VerticalAlign,
    /// Inherited text selectability for non-editable text (`auto` | `none` | `text` | `all`).
    #[effect(paint)]
    pub user_select: UserSelect,
    /// Inherited OpenType variable-font axis settings (`nv.res.font_variations`; CSS
    /// `font-variation-settings`).
    #[effect(measure)]
    #[witness(crate::usage::FONT_SETTINGS)]
    pub font_variations: Res<FontVariations>,
    /// Inherited OpenType feature settings (`nv.res.font_features`; CSS `font-feature-settings`).
    /// A node that sets them replaces the inherited list as a whole.
    #[effect(measure)]
    #[witness(crate::usage::FONT_SETTINGS)]
    pub font_features: Res<FontFeatures>,
    /// Inherited marker counter style of list items (CSS `list-style-type`).
    #[effect(measure)]
    #[witness(crate::usage::LIST_STYLE)]
    pub list_style_type: ListStyleType,
    /// Inherited marker placement of list items (CSS `list-style-position`).
    #[effect(measure)]
    #[witness(crate::usage::LIST_STYLE)]
    pub list_style_position: ListStylePosition,
    /// Inherited marker template (`::marker { content }`): replaces the default marker when
    /// non-empty; `{n}` is the item's counter in [`Self::list_style_type`] (`decimal` for `none`).
    #[effect(measure)]
    #[witness(crate::usage::LIST_STYLE)]
    pub list_marker: Res<TextRes>,
    /// Inherited marker color (`::marker { color }`; `None` = the item's text color).
    #[effect(paint)]
    #[witness(crate::usage::LIST_STYLE)]
    pub marker_color: Option<Rgba>,
    /// Inherited mark at the cut where [`Self::max_lines`] truncates text (CSS `text-overflow`).
    #[effect(paint)]
    pub text_overflow: TextOverflow,
    /// Inherited string [`TextOverflow::Token`] draws at the cut (an empty token clips).
    #[effect(paint)]
    pub text_overflow_token: Res<TextRes>,
    /// Inherited color of the decoration lines (CSS `text-decoration-color`; `None` = the color of
    /// the text, also where a state rule or the theme changes it).
    #[effect(paint)]
    pub text_decoration_color: Option<Rgba>,
    /// Inherited thickness of the decoration lines (CSS `text-decoration-thickness`): points, or a
    /// percentage of the font size; `auto` = the host's own.
    #[effect(paint)]
    #[default(Length::AUTO)]
    pub text_decoration_thickness: Length,
    /// Inherited distance from the baseline down to the top edge of an underline (CSS
    /// `text-underline-offset`): points, or a percentage of the font size; `auto` = the host's own.
    #[effect(paint)]
    #[default(Length::AUTO)]
    pub text_underline_offset: Length,
}

const _: () = {
    assert!(<Typography as nativeview_store::NvTable>::DESC.words() == 17);
};

/// Resolves explicitly set inherited text [`nativeview_abi::ColorRgba`] for `id` by walking
/// [`Typography`] rows up the ancestor chain (falling back to opaque black).
#[inline]
pub fn resolve_inherited_text_color(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> nativeview_abi::ColorRgba {
    let mut cur = Some(id);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else {
            break;
        };
        if let Some(row) = store.try_row::<Typography>(n)
            && row.is_color_explicit()
        {
            return nativeview_abi::ColorRgba::from(row.color());
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    nativeview_abi::ColorRgba::from(Rgba::BLACK)
}

/// Reads the owned [`TextContent`] string of the node matching `test_id` inside `store`.
pub fn text_of_test_id(
    store: &nativeview_store::NodeStore,
    test_id: &str,
) -> Result<String, String> {
    let id = crate::TestIdExt::find_by_test_id(store, test_id)
        .ok_or_else(|| format!("missing test_id '{test_id}'"))?;
    let row = store
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for '{test_id}'"))?;
    Ok(row.text().to_owned())
}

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

/// Resolves the inherited `(text_overflow, text_overflow_token_id)` of `id` by walking up the
/// ancestor chain (0-alloc; `(Ellipsis, ResourceId::NONE)` when no ancestor sets them).
#[inline]
pub fn resolve_inherited_text_overflow_ids(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> (TextOverflow, nativeview_store::ResourceId) {
    let (mut mode, mut token) = (None, None);
    let mut cur = Some(id);
    for _ in 0..nativeview_store::MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        if let Some(row) = store.try_row::<Typography>(n) {
            if mode.is_none() && row.is_text_overflow_explicit() {
                mode = Some(row.text_overflow());
            }
            if token.is_none() && row.is_text_overflow_token_explicit() {
                token = Some(row.text_overflow_token());
            }
            if mode.is_some() && token.is_some() {
                break;
            }
        }
        cur = store.parent(n).filter(|&p| p != n);
    }
    (mode.unwrap_or_default(), token.unwrap_or(nativeview_store::ResourceId::NONE))
}

/// Resolves the inherited `(text_overflow, text_overflow_token)` of `id` by walking up the
/// ancestor chain (0-alloc; `(Ellipsis, "")` when no ancestor sets them).
#[inline]
pub fn resolve_inherited_text_overflow(
    store: &nativeview_store::NodeStore,
    id: nativeview_store::NodeId,
) -> (TextOverflow, &str) {
    let (mode, token_id) = resolve_inherited_text_overflow_ids(store, id);
    (mode, store.text_res(token_id))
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
    /// Text generated in place of `text` (`ListMarker` = the parent list item's marker).
    #[effect(measure, paint, semantics, realize)]
    pub generated: GeneratedText,
}
