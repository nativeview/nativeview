//! Deterministic `NodeStore` scene builders evaluated by both `TaffyStoreLayout` and
//! `YogaLayoutEngine`.

use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    AlignContent, AlignItems, AlignSelf, BoxSizing, Direction, FlexDirection, FlexWrap, Layout,
    Overflow, Position, Scroll, ScrollAxes, Visual,
};

use crate::state::{NodeRole, ParityPreset};

pub(crate) struct SceneSpec {
    pub(crate) store: NodeStore,
    pub(crate) changes: ChangeSet,
    pub(crate) tracked: Vec<(NodeId, &'static str, NodeRole)>,
}

pub(crate) fn build_scene(preset: ParityPreset) -> SceneSpec {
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

        // 150 / (16/9) = 84.375 logical px -> rounds to 84.0 at 1x DPR and 84.5 at 2x DPR
        // identically across TaffyStoreLayout and YogaLayoutEngine (no half-pixel ties).
        let hero_16x9 = tx.create();
        tx.edit::<Layout>(hero_16x9)
            .width(Length::points(150.0))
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
