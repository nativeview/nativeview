//! `Layout` (dense) and the CSS Grid tables.

use nativeview_store::{Length, NodeId, NodeStore, NvTable, Res, WordEnum};

pub use nativeview_abi::FlexDirection;
pub use nativeview_store::GridLine;

use super::resources::GridTracks;

/// Main-axis item distribution in Flexbox and Grid containers (CSS `justify-content`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum JustifyContent {
    /// Pack items toward the main-axis start edge.
    #[default]
    FlexStart = 0,
    /// Center items along the main axis.
    Center = 1,
    /// Pack items toward the main-axis end edge.
    FlexEnd = 2,
    /// Distribute items evenly with the first at start and last at end.
    SpaceBetween = 3,
    /// Distribute items with equal half-size space on outer edges.
    SpaceAround = 4,
    /// Distribute items with equal space between every pair and outer edges.
    SpaceEvenly = 5,
}

/// Default cross-axis alignment for children of a Flex/Grid container (CSS `align-items`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum AlignItems {
    /// Stretch items to fill the cross axis.
    #[default]
    Stretch = 0,
    /// Align items to the cross-axis start edge.
    FlexStart = 1,
    /// Center items along the cross axis.
    Center = 2,
    /// Align items to the cross-axis end edge.
    FlexEnd = 3,
    /// Align items along their text baseline.
    Baseline = 4,
}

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

/// Box geometry of every node (Flexbox / Grid item / absolute position). Dense: every node lays
/// out, and keeping insets here keeps the layout loop free of presence branches.
#[derive(NvTable)]
#[nv_table(
    name = "nv.layout",
    storage = "dense",
    flags = "publish",
    events = nativeview_abi::LayoutEvent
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
    /// Vertical gap between flex lines or grid rows (`row-gap`).
    #[effect(layout)]
    pub row_gap: Length,
    /// Horizontal gap between flex items or grid columns (`column-gap`).
    #[effect(layout)]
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
    /// Additive physical left padding in points (never flipped under RTL; combined with logical
    /// `padding-inline-*` when `direction == Inherit`).
    #[effect(layout)]
    pub padding_phys_left: f32,
    /// Additive physical right padding in points (never flipped under RTL; combined with logical
    /// `padding-inline-*` when `direction == Inherit`).
    #[effect(layout)]
    pub padding_phys_right: f32,
}

/// CSS Grid container templates (gaps live in `Layout`).
#[derive(NvTable)]
#[nv_table(name = "nv.grid", storage = "sparse", flags = "publish")]
pub struct GridLayout {
    /// Column track definitions (`grid-template-columns`).
    #[effect(layout)]
    pub template_columns: Res<GridTracks>,
    /// Row track definitions (`grid-template-rows`).
    #[effect(layout)]
    pub template_rows: Res<GridTracks>,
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

/// Single source of truth for bidirectional conversions and compile-time discriminant parity
/// between `nativeview_tables::tables` flex enums and their `nativeview_abi` counterparts.
macro_rules! abi_layout_enum_bridge {
    ($($table:ident <-> $abi:path { $($variant:ident),+ $(,)? })+) => {
        $(
            const _: () = {
                $(assert!($table::$variant as u8 == <$abi>::$variant as u8);)+
            };

            impl From<$abi> for $table {
                #[inline(always)]
                fn from(v: $abi) -> Self {
                    match v {
                        $(<$abi>::$variant => Self::$variant),+
                    }
                }
            }

            impl From<$table> for $abi {
                #[inline(always)]
                fn from(v: $table) -> Self {
                    match v {
                        $($table::$variant => Self::$variant),+
                    }
                }
            }
        )+
    };
}

abi_layout_enum_bridge! {
    JustifyContent <-> nativeview_abi::FlexJustify {
        FlexStart, Center, FlexEnd, SpaceBetween, SpaceAround, SpaceEvenly,
    }
    AlignItems <-> nativeview_abi::FlexAlign {
        Stretch, FlexStart, Center, FlexEnd, Baseline,
    }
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

const _: () = {
    assert!(Layout::DESC.defaults.len() == 28);
    assert!(GridItem::DESC.defaults.len() == 2);
};
