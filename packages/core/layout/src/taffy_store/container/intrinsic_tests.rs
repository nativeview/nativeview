//! Linear-time scaling regressions for [`super`] (`D=11` binary Column/Row trees, `D=30` Column
//! chains, and `D=20` Row chains including alternating `Stretch`/`FlexStart`).

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, Position};

use crate::TaffyStoreLayout;

const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

fn px(v: f32) -> Length {
    Length::points(v)
}

/// Regression for Pass-1 P0 #1 & Pass-4 P0-1: 4,095-node pure-`flex1d` binary Column & Row trees
/// (`D=11`), `D=30` Column chains, and `D=20` Row chains (including alternating `Stretch`/`FlexStart`)
/// scale strictly linearly (`hits(D=11) <= 2.1 * hits(D=10)`) and match `force_taffy_flexbox`.
#[test]
fn pure_fixed_binary_tree_and_deep_chain_stay_linear_and_match_taffy() {
    fn build_binary(tx: &mut nativeview_store::Transaction<'_>, d: usize) -> NodeId {
        let n = tx.create();
        tx.edit::<Layout>(n)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .flex_shrink(0.0);
        if d == 0 {
            tx.edit::<Layout>(n).width(px(12.0)).height(px(8.0));
        } else {
            let (l, r) = (build_binary(tx, d - 1), build_binary(tx, d - 1));
            tx.set_children(n, &[l, r]);
        }
        n
    }
    let run_binary = |depth: usize| -> u64 {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let root_col = {
            let mut tx = store.tx();
            let r = build_binary(&mut tx, depth);
            tx.edit::<Layout>(r).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0));
            tx.set_children(NodeId::ROOT, &[r]);
            tx.commit_into(&mut changes);
            r
        };
        let mut fast = TaffyStoreLayout::new();
        fast.sync_changes(&store, &changes);
        assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
        let rect = fast.layout_of(root_col).expect("binary root");
        assert_eq!((rect.width, rect.height), (12.0, 8.0 * (1u32 << depth) as f32));
        fast.flex1d_hits
    };
    let hits_d10 = run_binary(10);
    let hits_d11 = run_binary(11);
    assert!(
        hits_d11 <= (hits_d10 * 21) / 10 && hits_d11 <= 22_000,
        "binary tree scaling non-linear: D=10 hits={hits_d10}, D=11 hits={hits_d11}"
    );

    // 2. D=30 chain with distinct sibling widths `50 + 15*(30-d)` (both pure fixed AND with
    //    a width-dependent `cover` at the bottom).
    for with_cover in [false, true] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (top, cover) = {
            let mut tx = store.tx();
            let top = tx.create();
            tx.edit::<Layout>(top)
                .position(Position::Fixed)
                .inset_left(px(0.0))
                .inset_top(px(0.0))
                .flex_direction(FlexDirection::Column);
            tx.set_children(NodeId::ROOT, &[top]);
            let mut cur = top;
            for d in 0..30usize {
                let sib = tx.create();
                tx.edit::<Layout>(sib)
                    .width(px(50.0 + 15.0 * (30 - d) as f32))
                    .height(px(10.0))
                    .flex_shrink(0.0);
                let next = tx.create();
                tx.edit::<Layout>(next).flex_direction(FlexDirection::Column).flex_shrink(0.0);
                tx.set_children(cur, &[sib, next]);
                cur = next;
            }
            let cover = if with_cover {
                let c = tx.create();
                tx.edit::<Layout>(c)
                    .width(Length::percent(100.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
                tx.set_children(cur, &[c]);
                Some(c)
            } else {
                None
            };
            tx.commit_into(&mut changes);
            (top, cover)
        };
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        fast.sync_changes(&store, &changes);
        reference.sync_changes(&store, &changes);
        assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
        assert!(reference.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(fast.layout_of(top), reference.layout_of(top), "with_cover={with_cover}");
        let r = fast.layout_of(top).expect("top");
        let expected_h = 300.0 + if with_cover { 250.0 } else { 0.0 };
        assert_eq!((r.width, r.height), (500.0, expected_h), "with_cover={with_cover}");
        if let Some(c) = cover {
            let cr = fast.layout_of(c).expect("cover");
            assert_eq!((cr.width, cr.height), (500.0, 250.0));
        }
        assert!(
            fast.flex1d_hits <= 400,
            "D=30 chain (with_cover={with_cover}) ran {} flex1d hits (expected O(D) <= 400)",
            fast.flex1d_hits
        );
    }

    // 3. Pass-4 P0-1 & Pass-5 P3-1: nested auto-height `Row` chains (`D=20`: `FlexStart`,
    //    `Stretch`, and alternating `Stretch`/`FlexStart`) and `D=11` binary tree of `Row`s.
    for mode in 0..3u8 {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let top = {
            let mut tx = store.tx();
            let top = tx.create();
            let pick = |d: usize| match mode {
                0 => AlignItems::FlexStart,
                1 => AlignItems::Stretch,
                _ => if d.is_multiple_of(2) { AlignItems::Stretch } else { AlignItems::FlexStart },
            };
            tx.edit::<Layout>(top)
                .flex_direction(FlexDirection::Row)
                .align_items(pick(0))
                .flex_shrink(0.0);
            tx.set_children(NodeId::ROOT, &[top]);
            let mut cur = top;
            for d in 1..=20 {
                let next = tx.create();
                tx.edit::<Layout>(next)
                    .flex_direction(FlexDirection::Row)
                    .align_items(pick(d))
                    .flex_shrink(0.0);
                tx.set_children(cur, &[next]);
                cur = next;
            }
            let leaf = tx.create();
            tx.edit::<Layout>(leaf).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
            tx.set_children(cur, &[leaf]);
            tx.commit_into(&mut changes);
            top
        };
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        fast.sync_changes(&store, &changes);
        reference.sync_changes(&store, &changes);
        let t0 = std::time::Instant::now();
        assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
        let elapsed = t0.elapsed();
        assert!(reference.compute_layout(&store, NodeId::ROOT, VP));
        assert_eq!(fast.layout_of(top), reference.layout_of(top), "D=20 row chain mode={mode}");
        let r = fast.layout_of(top).expect("row top");
        assert_eq!((r.width, r.height), (402.0, 10.0), "D=20 row chain mode={mode}");
        assert!(
            fast.flex1d_hits <= 300,
            "D=20 row chain (mode={mode}) blew up: hits={}, elapsed={elapsed:?}",
            fast.flex1d_hits
        );
        #[cfg(not(debug_assertions))]
        assert!(elapsed.as_millis() < 50, "D=20 row chain (mode={mode}) slow in release: {elapsed:?}");
    }

    fn build_row_binary(tx: &mut nativeview_store::Transaction<'_>, d: usize) -> NodeId {
        let n = tx.create();
        tx.edit::<Layout>(n)
            .flex_direction(FlexDirection::Row)
            .align_items(AlignItems::FlexStart)
            .flex_shrink(0.0);
        if d == 0 {
            tx.edit::<Layout>(n).width(px(2.0)).height(px(10.0));
        } else {
            let (l, r) = (build_row_binary(tx, d - 1), build_row_binary(tx, d - 1));
            tx.set_children(n, &[l, r]);
        }
        n
    }
    let run_row_binary = |depth: usize| -> (u64, std::time::Duration) {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let top = {
            let mut tx = store.tx();
            let r = build_row_binary(&mut tx, depth);
            tx.edit::<Layout>(r).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0));
            tx.set_children(NodeId::ROOT, &[r]);
            tx.commit_into(&mut changes);
            r
        };
        let mut fast = TaffyStoreLayout::new();
        fast.sync_changes(&store, &changes);
        let t0 = std::time::Instant::now();
        assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
        let dt = t0.elapsed();
        let r = fast.layout_of(top).expect("row binary root");
        assert_eq!((r.width, r.height), (2.0 * (1u32 << depth) as f32, 10.0));
        (fast.flex1d_hits, dt)
    };
    let (rh10, _) = run_row_binary(10);
    let (rh11, rdt11) = run_row_binary(11);
    assert!(
        rh11 <= (rh10 * 21) / 10 && rh11 <= 22_000,
        "row binary tree scaling non-linear: D=10 hits={rh10}, D=11 hits={rh11} ({rdt11:?})"
    );
    #[cfg(not(debug_assertions))]
    assert!(rdt11.as_millis() < 50, "D=11 row binary tree slow in release: {rdt11:?}");
    let _ = rdt11;
}

/// `P3-1`: `CacheSlot` separates `None` (`UNINIT`) from `Some(h)` and canonicalizes `-0.0` -> `0.0`
/// and alternate `NaN` payloads to a single bit pattern.
#[test]
fn cache_slot_canonicalizes_neg_zero_and_nan_and_separates_none() {
    use taffy::geometry::{Line, Size};
    use taffy::style::AvailableSpace;
    use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};

    let make_key = |ph: Option<f32>| LayoutInput {
        run_mode: RunMode::ComputeSize,
        sizing_mode: SizingMode::ContentSize,
        axis: RequestedAxis::Horizontal,
        known_dimensions: Size::NONE,
        known_dimensions_are_definite: Size { width: false, height: false },
        parent_size: Size { width: Some(100.0), height: ph },
        available_space: Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::MaxContent },
        vertical_margins_are_collapsible: Line::FALSE,
    };
    let out = LayoutOutput::from_outer_size(Size { width: 42.0, height: 10.0 });
    let mut slot = crate::taffy_store::view::CacheSlot::new();
    slot.store(&make_key(Some(-0.0)), out.clone(), false);
    assert_eq!(slot.get(&make_key(Some(0.0)), false).map(|o| o.size.width), Some(42.0));
    assert!(slot.get(&make_key(Some(150.0)), false).is_none());
    let nan_a = f32::from_bits(0x7fc0_0001);
    let nan_b = f32::from_bits(0x7fc0_1234);
    slot.store(&make_key(Some(nan_a)), out.clone(), false);
    assert_eq!(slot.get(&make_key(Some(nan_b)), false).map(|o| o.size.width), Some(42.0));
    slot.clear();
    slot.store(&make_key(None), out, false);
    assert_eq!(slot.get(&make_key(None), false).map(|o| o.size.width), Some(42.0));
    assert_eq!(slot.get(&make_key(Some(200.0)), false).map(|o| o.size.width), Some(42.0));
}
