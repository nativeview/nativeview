//! `Layout` (dense) and the CSS Grid tables.

use nativeview_store::{Length, NodeId, NodeStore, NvTable, Res, WordEnum};

pub use nativeview_abi::{FlexAlign as AlignItems, FlexDirection, FlexJustify as JustifyContent};
pub use nativeview_store::GridLine;

use super::resources::{CalcTable, GridTracks};

/// Per-item cross-axis alignment override (CSS `align-self`); `Auto` defers to the parent's `align-items`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum AlignSelf {
    /// Inherit alignment from the parent container's [`AlignItems`].
    #[default]
    Auto = 0,
    /// Stretch the item to fill the cross axis.
    Stretch = 1,
    /// Align to the cross-axis start edge.
    FlexStart = 2,
    /// Center along the cross axis.
    Center = 3,
    /// Align to the cross-axis end edge.
    FlexEnd = 4,
    /// Align along the item's text baseline.
    Baseline = 5,
}

/// Multi-line cross-axis distribution in wrapping Flex and Grid containers (CSS `align-content`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum AlignContent {
    /// Stretch lines to fill the cross axis.
    #[default]
    Stretch = 0,
    /// Pack lines toward the cross-axis start edge.
    FlexStart = 1,
    /// Center lines along the cross axis.
    Center = 2,
    /// Pack lines toward the cross-axis end edge.
    FlexEnd = 3,
    /// Distribute lines evenly with first at start and last at end.
    SpaceBetween = 4,
    /// Distribute lines with half-size outer spacing.
    SpaceAround = 5,
    /// Distribute lines with equal spacing everywhere.
    SpaceEvenly = 6,
}

/// Line wrapping mode for Flexbox containers (CSS `flex-wrap`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum FlexWrap {
    /// Lay out all items on a single line.
    #[default]
    NoWrap = 0,
    /// Wrap overflowing items onto subsequent cross-axis lines.
    Wrap = 1,
    /// Wrap overflowing items in reverse cross-axis order.
    WrapReverse = 2,
}

/// Box layout formatting model (CSS `display`).
///
/// Native engines lay out `Block` / `Inline*` as their flex / block equivalents; web emits
/// them verbatim.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Display {
    /// Block-level Flex container (`display: flex`).
    #[default]
    Flex = 0,
    /// Removes the node and its entire subtree from layout, paint, and semantics (`display: none`).
    None = 1,
    /// CSS Grid container (`display: grid`).
    Grid = 2,
    /// Block-level flow container (`display: block`).
    Block = 3,
    /// Inline flow element (`display: inline`).
    Inline = 4,
    /// Inline-level block container (`display: inline-block`).
    InlineBlock = 5,
    /// Inline-level Flex container (`display: inline-flex`).
    InlineFlex = 6,
    /// Box-less container whose children participate directly in its parent (`display: contents`).
    Contents = 7,
}

impl Display {
    /// The `NV_BOX_KIND_*` that hosts read for a node with this effective `display`.
    pub const fn box_kind(self) -> u8 {
        match self {
            Self::None => nativeview_abi::NV_BOX_KIND_NONE,
            Self::Contents => nativeview_abi::NV_BOX_KIND_CONTENTS,
            Self::Flex | Self::Grid | Self::InlineFlex => nativeview_abi::NV_BOX_KIND_BOX,
            Self::Block | Self::Inline | Self::InlineBlock => nativeview_abi::NV_BOX_KIND_FLOW,
        }
    }
}

/// Positioning scheme (CSS `position`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Position {
    /// Normal document flow (`position: static`).
    #[default]
    Static = 0,
    /// Normal flow with visual inset offset (`position: relative`).
    Relative = 1,
    /// Removed from flow and positioned against nearest positioned ancestor (`position: absolute`).
    Absolute = 2,
    /// Hybrid flow/viewport-clamped positioning (`position: sticky`).
    Sticky = 3,
    /// Removed from flow and positioned against the viewport (`position: fixed`).
    Fixed = 4,
}

/// Inline reading and layout direction (CSS `direction`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum Direction {
    /// Inherit writing direction from the nearest ancestor.
    #[default]
    Inherit = 0,
    /// Left-to-right inline direction (`dir="ltr"`).
    Ltr = 1,
    /// Right-to-left inline direction (`dir="rtl"`).
    Rtl = 2,
}

/// Box model sizing basis (CSS `box-sizing`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum BoxSizing {
    /// `width` and `height` include padding and border (`box-sizing: border-box`).
    #[default]
    BorderBox = 0,
    /// `width` and `height` measure content area only (`box-sizing: content-box`).
    ContentBox = 1,
}

/// CSS `container-type` containment mode for `@container` size queries.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ContainerType {
    /// Not a query container (`container-type: normal`).
    #[default]
    Normal = 0,
    /// Inline-axis size containment + layout containment (`container-type: inline-size`).
    InlineSize = 1,
    /// Dual-axis (inline + block) size containment + layout containment (`container-type: size`).
    Size = 2,
}

/// Child item alignment within an ancestor scroll-snap container (CSS `scroll-snap-align`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollSnapAlign {
    /// This box does not define a snap position (`scroll-snap-align: none`).
    #[default]
    None = 0,
    /// Align this box's start edge with the snapport's start edge (`scroll-snap-align: start`).
    Start = 1,
    /// Align this box's center with the snapport's center (`scroll-snap-align: center`).
    Center = 2,
    /// Align this box's end edge with the snapport's end edge (`scroll-snap-align: end`).
    End = 3,
}

impl ScrollSnapAlign {
    /// Flips [`Self::Start`] and [`Self::End`] for RTL inline axes; preserves `None` and `Center`.
    #[inline(always)]
    pub const fn flip_start_end(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::End => Self::Start,
            other => other,
        }
    }
}

/// Whether a scroll container may skip past this snap item during a fast fling (CSS `scroll-snap-stop`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum ScrollSnapStop {
    /// Fast flings may pass over this item to land on a further snap target (`scroll-snap-stop: normal`).
    #[default]
    Normal = 0,
    /// Scroll gestures must stop on this item rather than skipping past it (`scroll-snap-stop: always`).
    Always = 1,
}

/// Box geometry of every node (Flexbox / Grid item / absolute position). Dense: every node lays
/// out, and keeping insets here keeps the layout loop free of presence branches.
#[derive(NvTable)]
#[nv_table(
    name = "nv.layout",
    storage = "dense",
    flags = "publish",
    events = nativeview_abi::LayoutEvent,
    events_witness = crate::usage::mark_layout_events
)]
pub struct Layout {
    /// Preferred box width (`Length::AUTO` by default).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub width: Length,
    /// Preferred box height (`Length::AUTO` by default).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub height: Length,
    /// Minimum box width constraint.
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub min_width: Length,
    /// Minimum box height constraint.
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub min_height: Length,
    /// Maximum box width constraint.
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub max_width: Length,
    /// Maximum box height constraint.
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub max_height: Length,
    /// Initial main-axis size before flex grow/shrink distribution (`flex-basis`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub flex_basis: Length,
    /// Top positioning inset (`top`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub inset_top: Length,
    /// Right positioning inset (`right`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub inset_right: Length,
    /// Bottom positioning inset (`bottom`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub inset_bottom: Length,
    /// Left positioning inset (`left`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub inset_left: Length,
    /// Flex growth factor (`flex-grow`).
    #[effect(layout)]
    pub flex_grow: f32,
    /// Flex shrink factor (`flex-shrink`, defaults to `1.0`).
    #[effect(layout)]
    #[default(1.0)]
    pub flex_shrink: f32,
    /// Vertical gap between flex lines or grid rows (`row-gap`, `Length::AUTO` = CSS `normal`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub row_gap: Length,
    /// Horizontal gap between flex items or grid columns (`column-gap`, `Length::AUTO` = CSS `normal`).
    #[effect(layout)]
    #[default(Length::AUTO)]
    pub column_gap: Length,
    /// Top inner padding (`padding-top`).
    #[effect(layout)]
    pub padding_top: Length,
    /// Physical right, or inline-end when `padding_inline_logical`.
    #[effect(layout)]
    pub padding_right: Length,
    /// Bottom inner padding (`padding-bottom`).
    #[effect(layout)]
    pub padding_bottom: Length,
    /// Physical left, or inline-start when `padding_inline_logical`.
    #[effect(layout)]
    pub padding_left: Length,
    /// Top outer margin (`margin-top`).
    #[effect(layout)]
    pub margin_top: Length,
    /// Physical right, or inline-end when `margin_inline_logical`.
    #[effect(layout)]
    pub margin_right: Length,
    /// Bottom outer margin (`margin-bottom`).
    #[effect(layout)]
    pub margin_bottom: Length,
    /// Physical left, or inline-start when `margin_inline_logical`.
    #[effect(layout)]
    pub margin_left: Length,
    /// Optional `width / height` ratio (`None` = unconstrained).
    #[effect(layout)]
    pub aspect_ratio: Option<f32>,
    /// Main axis direction of a Flex container (`flex-direction`).
    #[effect(layout)]
    pub flex_direction: FlexDirection,
    /// Main-axis item distribution (`justify-content`).
    #[effect(layout)]
    pub justify_content: JustifyContent,
    /// Default cross-axis item alignment (`align-items`).
    #[effect(layout)]
    pub align_items: AlignItems,
    /// Per-item cross-axis alignment override (`align-self`).
    #[effect(layout)]
    pub align_self: AlignSelf,
    /// Multi-line cross-axis distribution (`align-content`).
    #[effect(layout)]
    pub align_content: AlignContent,
    /// Flex line wrapping behavior (`flex-wrap`).
    #[effect(layout)]
    pub flex_wrap: FlexWrap,
    /// Formatting model (`display`).
    #[effect(layout)]
    pub display: Display,
    /// Positioning scheme (`position`).
    #[effect(layout)]
    pub position: Position,
    /// Writing/layout direction (`direction`).
    #[effect(layout)]
    pub direction: Direction,
    /// Box sizing basis (`box-sizing`).
    #[effect(layout)]
    pub box_sizing: BoxSizing,
    /// `padding_left/right` are inline-start/end (flip under RTL).
    #[effect(layout)]
    pub padding_inline_logical: bool,
    /// `margin_left/right` are inline-start/end (flip under RTL).
    #[effect(layout)]
    pub margin_inline_logical: bool,
    /// CSS `container-type` containment mode (2 bits packed into existing Word 24; 0 extra words).
    #[effect(layout)]
    pub container_type: ContainerType,
    /// Child scroll-snap alignment (`scroll-snap-align`, packed with `scroll_snap_stop`).
    #[effect(paint, composite)]
    pub scroll_snap_align: ScrollSnapAlign,
    /// Child scroll-snap stop behavior (`scroll-snap-stop`, packed with `scroll_snap_align`).
    #[effect(paint, composite)]
    pub scroll_snap_stop: ScrollSnapStop,
    /// Additive physical left padding in points (never flipped under RTL; combined with logical
    /// `padding-inline-*` when `direction == Inherit`).
    #[effect(layout)]
    pub padding_phys_left: f32,
    /// Additive physical right padding in points (never flipped under RTL; combined with logical
    /// `padding-inline-*` when `direction == Inherit`).
    #[effect(layout)]
    pub padding_phys_right: f32,
    /// Keyed RPN `calc()` expression table (`nv.res.calc_table`), referenced by `Length::calc(slot)`.
    #[effect(layout)]
    #[witness(crate::usage::CALC_EXPRS)]
    pub calc_exprs: Res<CalcTable>,
    /// CSS Flex/Grid item visual & paint order (`order`, defaults to `0`; DOM/a11y order unchanged).
    #[effect(layout)]
    pub order: i32,
}

/// CSS `grid-auto-flow` placement algorithm for auto-placed grid items.
#[repr(u8)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, WordEnum)]
pub enum GridAutoFlow {
    /// Place items by filling each row in turn (`row`).
    #[default]
    Row = 0,
    /// Place items by filling each column in turn (`column`).
    Column = 1,
    /// Row placement with dense hole-filling (`row dense`).
    RowDense = 2,
    /// Column placement with dense hole-filling (`column dense`).
    ColumnDense = 3,
}

/// CSS Grid container templates and auto-placement settings (gaps live in `Layout`).
#[derive(NvTable)]
#[nv_table(name = "nv.grid", storage = "sparse", flags = "publish")]
pub struct GridLayout {
    /// Column track definitions (`grid-template-columns`).
    #[effect(layout)]
    pub template_columns: Res<GridTracks>,
    /// Row track definitions (`grid-template-rows`).
    #[effect(layout)]
    pub template_rows: Res<GridTracks>,
    /// Implicit column track sizing (`grid-auto-columns`).
    #[effect(layout)]
    pub auto_columns: Res<GridTracks>,
    /// Implicit row track sizing (`grid-auto-rows`).
    #[effect(layout)]
    pub auto_rows: Res<GridTracks>,
    /// Auto-placement flow direction and density (`grid-auto-flow`).
    #[effect(layout)]
    pub auto_flow: GridAutoFlow,
}

/// CSS Grid item placement.
#[derive(NvTable)]
#[nv_table(name = "nv.grid_item", storage = "sparse", flags = "publish")]
pub struct GridItem {
    /// Starting grid column line (`grid-column-start`).
    #[effect(layout)]
    pub column_start: GridLine,
    /// Ending grid column line (`grid-column-end`).
    #[effect(layout)]
    pub column_end: GridLine,
    /// Starting grid row line (`grid-row-start`).
    #[effect(layout)]
    pub row_start: GridLine,
    /// Ending grid row line (`grid-row-end`).
    #[effect(layout)]
    pub row_end: GridLine,
}

/// Returns `true` if `node` has at least one direct child that is not hidden with `Display::None`.
#[inline]
pub fn has_visual_children(store: &NodeStore, node: NodeId) -> bool {
    store.children(node).iter().any(|&child| {
        !store
            .try_row::<Layout>(child)
            .is_some_and(|l| l.display() == Display::None)
    })
}

/// Resolves whether `node` or its nearest explicit ancestor sets `Layout::direction` to
/// [`Direction::Rtl`] (`Some(true)`) or [`Direction::Ltr`] (`Some(false)`), returning `None` when
/// no ancestor specifies an explicit direction.
#[inline]
pub fn resolve_node_rtl(store: &NodeStore, mut node: NodeId) -> Option<bool> {
    loop {
        if let Some(layout) = store.try_row::<Layout>(node) {
            match layout.direction() {
                Direction::Rtl => return Some(true),
                Direction::Ltr => return Some(false),
                Direction::Inherit => {}
            }
        }
        let parent = store.parent(node)?;
        if parent == node {
            return None;
        }
        node = parent;
    }
}

/// Returns `true` when `node` or its nearest explicit ancestor resolves `Layout::direction` to
/// [`Direction::Rtl`].
#[inline]
pub fn is_node_rtl(store: &NodeStore, node: NodeId) -> bool {
    resolve_node_rtl(store, node).unwrap_or(false)
}

/// Canonical word count of the dense [`Layout`] table.
pub const LAYOUT_WORDS: usize = Layout::DESC.defaults.len();

const _: () = {
    assert!(LAYOUT_WORDS == 31);
    assert!(GridItem::DESC.defaults.len() == 2);
};
