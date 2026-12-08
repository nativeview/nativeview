//! Shared `NodeStore` preset scenes and Taffy-vs-Yoga `LayoutRect` parity computation.

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, FlexDirection, FlexWrap, Layout,
    Overflow, Position, Scroll, ScrollAxes, Visual, register_core_tables,
};

/// Logical width of each side-by-side preview stage.
pub const STAGE_WIDTH: f32 = 420.0;
/// Logical height of each side-by-side preview stage.
pub const STAGE_HEIGHT: f32 = 228.0;
/// Maximum acceptable per-coordinate `LayoutRect` delta in logical pixels.
pub const PARITY_TOLERANCE_PX: f32 = 0.5;

/// Interactive layout preset evaluated identically by `TaffyStoreLayout` and `YogaLayoutEngine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParityPreset {
    FlexRowWrap,
    RtlSafeArea,
    AspectRatioClamps,
    NestedScrollAbsolute,
}

impl ParityPreset {
    pub const ALL: [Self; 4] = [
        Self::FlexRowWrap,
        Self::RtlSafeArea,
        Self::AspectRatioClamps,
        Self::NestedScrollAbsolute,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FlexRowWrap => "Flex Row/Wrap",
            Self::RtlSafeArea => "RTL + SafeArea",
            Self::AspectRatioClamps => "Aspect + Clamps",
            Self::NestedScrollAbsolute => "Scroll & Absolute",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::FlexRowWrap => "preset-flex-wrap",
            Self::RtlSafeArea => "preset-rtl-safearea",
            Self::AspectRatioClamps => "preset-aspect-clamp",
            Self::NestedScrollAbsolute => "preset-scroll-abs",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::FlexRowWrap => {
                "Wrapping row container with row_gap != column_gap, align_content, align_self, ContentBox border, and flex_grow."
            }
            Self::RtlSafeArea => {
                "Inherited Direction::Rtl with logical inline padding folded together with physical left/right safe-area notch insets."
            }
            Self::AspectRatioClamps => {
                "Aspect-ratio transfer combined with percentage widths, min/max clamps, and flex distribution."
            }
            Self::NestedScrollAbsolute => {
                "Vertical Scroll container preserving child intrinsic height alongside Position::Absolute pinned overlays."
            }
        }
    }
}

/// Viewport scale factor option for checking subpixel grid rounding parity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalePreset {
    OneX,
    TwoX,
}

impl ScalePreset {
    pub const ALL: [Self; 2] = [Self::OneX, Self::TwoX];

    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::OneX => 1.0,
            Self::TwoX => 2.0,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OneX => "1x DPR",
            Self::TwoX => "2x DPR",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::OneX => "dpr-1x",
            Self::TwoX => "dpr-2x",
        }
    }
}

/// Visual role used to distinguish containers, flex leaves, scroll tracks, and absolute overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeRole {
    Container,
    SubContainer,
    LeafPrimary,
    LeafSecondary,
    LeafAccent,
    OverlayBadge,
}

/// Layout result for a single scene node across Taffy and (when built in) RN Yoga.
#[derive(Debug, Clone, PartialEq)]
pub struct ComparedNode {
    pub label: &'static str,
    pub role: NodeRole,
    pub taffy: LayoutRect,
    pub yoga: Option<LayoutRect>,
    pub delta_px: Option<f32>,
}

/// Availability state of [`YogaLayoutEngine`] for the current build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YogaEngineStatus {
    Available,
    Unavailable(String),
}

impl YogaEngineStatus {
    #[must_use]
    pub const fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// Complete comparison snapshot for one `(ParityPreset, ScalePreset)` configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct ParitySnapshot {
    pub preset: ParityPreset,
    pub scale: ScalePreset,
    pub yoga_status: YogaEngineStatus,
    pub nodes: Vec<ComparedNode>,
    pub max_delta_px: Option<f32>,
}

impl ParitySnapshot {
    /// Returns `true` when Yoga is available and every compared node stays within [`PARITY_TOLERANCE_PX`].
    #[must_use]
    pub fn within_tolerance(&self) -> bool {
        self.max_delta_px
            .is_some_and(|delta| delta.is_finite() && delta < PARITY_TOLERANCE_PX)
    }
}

struct SceneSpec {
    store: NodeStore,
    changes: ChangeSet,
    tracked: Vec<(NodeId, &'static str, NodeRole)>,
}

/// Computes the maximum absolute coordinate delta across `x`, `y`, `width`, and `height`.
#[must_use]
pub fn rect_max_delta(a: LayoutRect, b: LayoutRect) -> f32 {
    (a.x - b.x)
        .abs()
        .max((a.y - b.y).abs())
        .max((a.width - b.width).abs())
        .max((a.height - b.height).abs())
}

/// Runs the exact same `NodeStore` scene through [`TaffyStoreLayout`] and [`YogaLayoutEngine`].
#[must_use]
pub fn compute_parity(preset: ParityPreset, scale: ScalePreset) -> ParitySnapshot {
    register_core_tables();
    let scene = build_scene(preset);
    let vp = Viewport {
        width: STAGE_WIDTH,
        height: STAGE_HEIGHT,
        scale_factor: scale.factor(),
    };

    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&scene.store, &scene.changes);
    let _ = taffy.compute_layout(&scene.store, NodeId::ROOT, vp);

    let (yoga_status, mut yoga_engine) = match YogaLayoutEngine::new() {
        Ok(mut engine) => {
            engine.sync_changes(&scene.store, &scene.changes);
            let _ = engine.compute_layout(&scene.store, NodeId::ROOT, vp);
            (YogaEngineStatus::Available, Some(engine))
        }
        Err(err) => (YogaEngineStatus::Unavailable(err.message().to_owned()), None),
    };

    let mut max_delta: Option<f32> = None;
    let mut nodes = Vec::with_capacity(scene.tracked.len());
    for (id, label, role) in scene.tracked {
        let taffy_rect = taffy.layout_of(id).unwrap_or(LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        });
        let yoga_rect = yoga_engine.as_mut().and_then(|eng| eng.layout_of(id));
        let delta_px = yoga_rect.map(|yr| rect_max_delta(taffy_rect, yr));
        if let Some(d) = delta_px {
            max_delta = Some(max_delta.map_or(d, |cur| cur.max(d)));
        }
        nodes.push(ComparedNode {
            label,
            role,
            taffy: taffy_rect,
            yoga: yoga_rect,
            delta_px,
        });
    }

    ParitySnapshot {
        preset,
        scale,
        yoga_status,
        nodes,
        max_delta_px: max_delta,
    }
}

fn build_scene(preset: ParityPreset) -> SceneSpec {
    match preset {
        ParityPreset::FlexRowWrap => build_flex_row_wrap(),
        ParityPreset::RtlSafeArea => build_rtl_safe_area(),
        ParityPreset::AspectRatioClamps => build_aspect_ratio_clamps(),
        ParityPreset::NestedScrollAbsolute => build_nested_scroll_absolute(),
    }
}

fn build_flex_row_wrap() -> SceneSpec {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let tracked = {
        let mut tx = store.tx();
        let wrap = tx.create();
        tx.edit::<Layout>(wrap)
            .width(Length::points(396.0))
            .height(Length::points(204.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0))
            .flex_direction(FlexDirection::Row)
            .flex_wrap(FlexWrap::Wrap)
            .align_content(AlignContent::SpaceBetween)
            .align_items(AlignItems::FlexStart)
            .row_gap(Length::points(14.0))
            .column_gap(Length::points(10.0))
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(10.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(10.0));
        tx.edit::<Visual>(wrap)
            .border_width(2.0)
            .overflow_x(Overflow::Hidden);

        let a = tx.create();
        tx.edit::<Layout>(a)
            .width(Length::points(106.0))
            .height(Length::points(54.0))
            .align_self(AlignSelf::Center);

        let b = tx.create();
        tx.edit::<Layout>(b)
            .width(Length::points(110.0))
            .height(Length::points(64.0))
            .box_sizing(BoxSizing::ContentBox)
            .padding_top(Length::points(6.0))
            .padding_right(Length::points(6.0))
            .padding_bottom(Length::points(6.0))
            .padding_left(Length::points(6.0));
        tx.edit::<Visual>(b).border_width(2.0);

        let c = tx.create();
        tx.edit::<Layout>(c)
            .width(Length::points(104.0))
            .height(Length::points(48.0))
            .align_self(AlignSelf::FlexEnd);

        let d = tx.create();
        tx.edit::<Layout>(d)
            .width(Length::points(170.0))
            .height(Length::points(58.0))
            .flex_grow(1.0);

        let e = tx.create();
        tx.edit::<Layout>(e)
            .width(Length::points(142.0))
            .height(Length::points(58.0));

        tx.set_children(wrap, &[a, b, c, d, e]);
        tx.set_children(NodeId::ROOT, &[wrap]);
        tx.commit_into(&mut changes);
        vec![
            (wrap, "wrap_box", NodeRole::Container),
            (a, "card_center", NodeRole::LeafPrimary),
            (b, "content_box", NodeRole::LeafAccent),
            (c, "card_end", NodeRole::LeafSecondary),
            (d, "row2_grow", NodeRole::LeafPrimary),
            (e, "row2_fixed", NodeRole::LeafSecondary),
        ]
    };
    SceneSpec {
        store,
        changes,
        tracked,
    }
}

fn build_rtl_safe_area() -> SceneSpec {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let tracked = {
        let mut tx = store.tx();
        let rtl_root = tx.create();
        tx.edit::<Layout>(rtl_root)
            .width(Length::points(396.0))
            .height(Length::points(204.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0))
            .direction(Direction::Rtl)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(12.0))
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(10.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(10.0));

        // Left notch (52px) + logical inline start (18px) / end (6px) under inherited RTL.
        let top_bar = tx.create();
        tx.edit::<Layout>(top_bar)
            .width(Length::percent(100.0))
            .height(Length::points(78.0))
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .column_gap(Length::points(10.0))
            .padding_top(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(18.0))
            .padding_right(Length::points(6.0))
            .padding_inline_logical(true)
            .padding_phys_left(52.0)
            .padding_phys_right(0.0);

        let rtl_start = tx.create();
        tx.edit::<Layout>(rtl_start)
            .width(Length::points(106.0))
            .height(Length::points(46.0));

        let rtl_fill = tx.create();
        tx.edit::<Layout>(rtl_fill)
            .flex_grow(1.0)
            .height(Length::points(46.0));

        // Right notch (40px) + logical inline padding (14px start / 10px end) under inherited RTL.
        let bottom_bar = tx.create();
        tx.edit::<Layout>(bottom_bar)
            .width(Length::percent(100.0))
            .height(Length::points(94.0))
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::Center)
            .column_gap(Length::points(10.0))
            .padding_top(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(14.0))
            .padding_right(Length::points(10.0))
            .padding_inline_logical(true)
            .padding_phys_left(0.0)
            .padding_phys_right(40.0);

        let chip_a = tx.create();
        tx.edit::<Layout>(chip_a)
            .width(Length::points(88.0))
            .height(Length::points(54.0));

        let chip_b = tx.create();
        tx.edit::<Layout>(chip_b)
            .width(Length::points(88.0))
            .height(Length::points(40.0))
            .align_self(AlignSelf::FlexEnd);

        let chip_c = tx.create();
        tx.edit::<Layout>(chip_c)
            .flex_grow(1.0)
            .height(Length::points(54.0));

        tx.set_children(top_bar, &[rtl_start, rtl_fill]);
        tx.set_children(bottom_bar, &[chip_a, chip_b, chip_c]);
        tx.set_children(rtl_root, &[top_bar, bottom_bar]);
        tx.set_children(NodeId::ROOT, &[rtl_root]);
        tx.commit_into(&mut changes);
        vec![
            (rtl_root, "rtl_frame", NodeRole::Container),
            (top_bar, "left_notch_bar", NodeRole::SubContainer),
            (rtl_start, "rtl_start", NodeRole::LeafPrimary),
            (rtl_fill, "rtl_grow", NodeRole::LeafAccent),
            (bottom_bar, "right_notch_bar", NodeRole::SubContainer),
            (chip_a, "chip_start", NodeRole::LeafPrimary),
            (chip_b, "chip_mid_end", NodeRole::LeafSecondary),
            (chip_c, "chip_fill", NodeRole::LeafAccent),
        ]
    };
    SceneSpec {
        store,
        changes,
        tracked,
    }
}

fn build_aspect_ratio_clamps() -> SceneSpec {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let tracked = {
        let mut tx = store.tx();
        let deck = tx.create();
        tx.edit::<Layout>(deck)
            .width(Length::points(396.0))
            .height(Length::points(204.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0))
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .column_gap(Length::points(12.0))
            .padding_top(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_bottom(Length::points(12.0))
            .padding_left(Length::points(12.0));

        let hero_16x9 = tx.create();
        tx.edit::<Layout>(hero_16x9)
            .width(Length::points(160.0))
            .aspect_ratio(Some(16.0 / 9.0));

        let clamped_sq = tx.create();
        tx.edit::<Layout>(clamped_sq)
            .width(Length::percent(40.0))
            .max_width(Length::points(104.0))
            .min_height(Length::points(72.0))
            .aspect_ratio(Some(1.0));

        let clamp_col = tx.create();
        tx.edit::<Layout>(clamp_col)
            .flex_grow(1.0)
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(10.0));

        let min_tile = tx.create();
        tx.edit::<Layout>(min_tile)
            .width(Length::percent(100.0))
            .height(Length::points(24.0))
            .min_height(Length::points(56.0));

        let max_tile = tx.create();
        tx.edit::<Layout>(max_tile)
            .width(Length::percent(100.0))
            .flex_grow(1.0)
            .max_height(Length::points(72.0));

        tx.set_children(clamp_col, &[min_tile, max_tile]);
        tx.set_children(deck, &[hero_16x9, clamped_sq, clamp_col]);
        tx.set_children(NodeId::ROOT, &[deck]);
        tx.commit_into(&mut changes);
        vec![
            (deck, "clamp_deck", NodeRole::Container),
            (hero_16x9, "ratio_16x9", NodeRole::LeafPrimary),
            (clamped_sq, "clamped_1x1", NodeRole::LeafAccent),
            (clamp_col, "clamp_col", NodeRole::SubContainer),
            (min_tile, "min_h_56", NodeRole::LeafSecondary),
            (max_tile, "max_h_72", NodeRole::LeafPrimary),
        ]
    };
    SceneSpec {
        store,
        changes,
        tracked,
    }
}

fn build_nested_scroll_absolute() -> SceneSpec {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let tracked = {
        let mut tx = store.tx();
        let shell = tx.create();
        tx.edit::<Layout>(shell)
            .width(Length::points(396.0))
            .height(Length::points(204.0))
            .margin_left(Length::points(12.0))
            .margin_top(Length::points(12.0))
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(12.0))
            .padding_top(Length::points(10.0))
            .padding_right(Length::points(10.0))
            .padding_bottom(Length::points(10.0))
            .padding_left(Length::points(10.0));

        let v_scroll = tx.create();
        tx.edit::<Layout>(v_scroll)
            .width(Length::points(196.0))
            .height(Length::points(184.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(8.0))
            .padding_top(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .padding_left(Length::points(8.0));
        tx.edit::<Scroll>(v_scroll).axes(ScrollAxes::Vertical);

        // Auto-height wrapper inside vertical scroll container preserves intrinsic height (208 > 184).
        let scroll_content = tx.create();
        tx.edit::<Layout>(scroll_content)
            .width(Length::percent(100.0))
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(8.0));

        let row_1 = tx.create();
        tx.edit::<Layout>(row_1)
            .width(Length::percent(100.0))
            .height(Length::points(64.0));

        let row_2 = tx.create();
        tx.edit::<Layout>(row_2)
            .width(Length::percent(100.0))
            .height(Length::points(64.0));

        let row_3 = tx.create();
        tx.edit::<Layout>(row_3)
            .width(Length::percent(100.0))
            .height(Length::points(64.0));

        let abs_card = tx.create();
        tx.edit::<Layout>(abs_card)
            .position(Position::Relative)
            .flex_grow(1.0)
            .height(Length::points(184.0))
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::Center)
            .padding_top(Length::points(64.0));

        let center_box = tx.create();
        tx.edit::<Layout>(center_box)
            .width(Length::points(92.0))
            .height(Length::points(54.0));

        let pin_tr = tx.create();
        tx.edit::<Layout>(pin_tr)
            .position(Position::Absolute)
            .inset_top(Length::points(10.0))
            .inset_right(Length::points(10.0))
            .width(Length::points(64.0))
            .height(Length::points(26.0));

        let pin_bl = tx.create();
        tx.edit::<Layout>(pin_bl)
            .position(Position::Absolute)
            .inset_bottom(Length::points(10.0))
            .inset_left(Length::points(10.0))
            .width(Length::points(84.0))
            .height(Length::points(26.0));

        tx.set_children(scroll_content, &[row_1, row_2, row_3]);
        tx.set_children(v_scroll, &[scroll_content]);
        tx.set_children(abs_card, &[center_box, pin_tr, pin_bl]);
        tx.set_children(shell, &[v_scroll, abs_card]);
        tx.set_children(NodeId::ROOT, &[shell]);
        tx.commit_into(&mut changes);
        vec![
            (shell, "split_shell", NodeRole::Container),
            (v_scroll, "v_scroll", NodeRole::SubContainer),
            (scroll_content, "scroll_inner", NodeRole::SubContainer),
            (row_1, "scroll_row_1", NodeRole::LeafPrimary),
            (row_2, "scroll_row_2", NodeRole::LeafSecondary),
            (row_3, "scroll_row_3", NodeRole::LeafPrimary),
            (abs_card, "abs_host", NodeRole::SubContainer),
            (center_box, "flow_center", NodeRole::LeafAccent),
            (pin_tr, "pin_top_right", NodeRole::OverlayBadge),
            (pin_bl, "pin_bot_left", NodeRole::OverlayBadge),
        ]
    };
    SceneSpec {
        store,
        changes,
        tracked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_match_between_taffy_and_yoga_when_available() {
        for preset in ParityPreset::ALL {
            for scale in ScalePreset::ALL {
                let snap = compute_parity(preset, scale);
                assert!(!snap.nodes.is_empty(), "{preset:?} produced no tracked nodes");
                if YogaLayoutEngine::is_available() {
                    assert!(
                        snap.yoga_status.is_available(),
                        "{preset:?} expected available Yoga engine"
                    );
                    let max_d = snap.max_delta_px.expect("max_delta_px present when Yoga enabled");
                    assert!(
                        max_d < PARITY_TOLERANCE_PX,
                        "{preset:?} ({scale:?}) exceeded parity tolerance: max_delta_px={max_d}"
                    );
                } else {
                    assert!(
                        !snap.yoga_status.is_available(),
                        "{preset:?} expected YogaUnavailableError fallback"
                    );
                    assert!(snap.max_delta_px.is_none());
                }
            }
        }
    }
}
