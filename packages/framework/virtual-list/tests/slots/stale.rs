//! `RowContent`: slots move in the frame that scrolls them, content follows within the
//! frame budget, and nothing on screen is ever empty. Runs on a manual work clock.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::on_cleanup;
use nativeview_style::{PlatformKind, TypedStyle, scoped_runtime_platform_kind};
use nativeview_tables::tables::{Display, Layout};
use nativeview_view::{IntoAnyView, Node, Text};
use nativeview_virtual_list::{
    CellCoord, CellPin, Grid2DControllerConfig, ItemKey, PositioningMode, RecycledSlot, RowContent, Sliver, SliverScrollView, VirtualGrid2D, VirtualGrid2DController, VirtualList,
    VirtualListController, VirtualListControllerConfig,
};
use crate::support::{Host, NO_OVERSCAN, now_us, spend, text_of};

/// A canvas list of 40 px rows whose content costs `cost_us` to mount.
fn list(cost_us: u64) -> (Host, NodeId, NodeId, Rc<RefCell<Vec<usize>>>) {
    let mounts: Rc<RefCell<Vec<usize>>> = Rc::default();
    let sink = Rc::clone(&mounts);
    let host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            row_content: RowContent::Stale,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .render_item(move |i: usize| {
                spend(cost_us);
                sink.borrow_mut().push(i);
                Text(format!("row {i}")).into_any_view()
            })
            .build()
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    mounts.borrow_mut().clear();
    (host, scroller, canvas, mounts)
}

#[test]
fn an_overloaded_frame_shows_old_rows_at_the_new_place_and_catches_up() {
    let (mut host, scroller, canvas, mounts) = list(1_500);
    let before: Vec<String> = host.slots(canvas).into_iter().map(|s| s.1).collect();
    host.scroll(scroller, 0.0, 4_000.0);
    let mut slots = host.slots(canvas);
    slots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let tops: Vec<f32> = slots.iter().map(|s| s.0).collect();
    assert_eq!(tops, (100..110).map(|i| i as f32 * 40.0).collect::<Vec<_>>(), "every row place is covered at once");
    assert_eq!(mounts.borrow().len(), 3, "4 ms fit three rows of 1.5 ms");
    let fresh = slots.iter().filter(|s| s.1 == format!("row {}", s.0 as usize / 40)).count();
    assert_eq!(fresh, 3);
    assert!(slots.iter().all(|s| !s.1.is_empty()), "no empty row: {slots:?}");
    assert!(slots.iter().filter(|s| before.contains(&s.1)).count() == 7, "the rest shows old rows");
    assert_eq!(host.settle(), 3);
    for (top, text) in host.slots(canvas) {
        assert_eq!(text, format!("row {}", top as usize / 40));
    }
}

#[test]
fn a_scroll_that_fits_the_frame_never_shows_a_wrong_row() {
    let (mut host, scroller, canvas, _) = list(200);
    for step in (0..60).chain((0..60).rev()) {
        host.scroll(scroller, 0.0, step as f32 * 90.0);
        for (top, text) in host.slots(canvas) {
            assert_eq!(text, format!("row {}", top as usize / 40));
        }
    }
}

#[test]
fn a_fling_skips_the_rows_it_passes_and_a_reversal_reuses_what_is_shown() {
    let (mut host, scroller, canvas, mounts) = list(4_000);
    for step in 1..=50 {
        host.scroll(scroller, 0.0, step as f32 * 1_000.0);
        assert!(host.slots(canvas).iter().all(|s| !s.1.is_empty()));
    }
    // One step per run: the scroll's own and none for rows that already left.
    assert!(mounts.borrow().len() <= 60, "{} rows mounted for 500 passed", mounts.borrow().len());
    host.settle();
    mounts.borrow_mut().clear();
    // Away and back before the content could follow: nothing has to be mounted again.
    host.scroll(scroller, 0.0, 50_400.0);
    let during = mounts.borrow().len();
    host.scroll(scroller, 0.0, 50_000.0);
    host.settle();
    assert!(mounts.borrow().len() <= during + 2, "{:?}", mounts.borrow());
    for (top, text) in host.slots(canvas) {
        assert_eq!(text, format!("row {}", top as usize / 40));
    }
}

#[test]
fn rows_leave_the_tree_with_their_item_and_node_order_follows_when_the_scroll_settles() {
    let alive: Rc<Cell<i32>> = Rc::default();
    let count = Rc::clone(&alive);
    let mut host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 1_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            row_content: RowContent::Stale,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .render_item(move |i: usize| {
                count.set(count.get() + 1);
                let count = Rc::clone(&count);
                on_cleanup(move || count.set(count.get() - 1));
                Text(format!("row {i}")).into_any_view()
            })
            .build()
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    // The last offset is on a row boundary, so one slot fewer is needed than before.
    for y in [90.0, 210.0, 330.0, 1_000.0, 930.0, 960.0] {
        host.scroll(scroller, 0.0, y);
    }
    host.rest();
    let shown = host.slots(canvas).len() as i32;
    assert_eq!(alive.get(), shown, "pooled slots keep no content running");
    let store = host.surface.store();
    let named = store
        .children(canvas)
        .iter()
        .filter(|&&slot| {
            store
                .try_row::<nativeview_tables::tables::DebugId>(slot)
                .is_some_and(|d| d.test_id().starts_with("list-item-"))
        })
        .count();
    assert!(store.children(canvas).len() > named, "the test needs a pooled slot");
    assert_eq!(named as i32, shown, "a pooled slot is not named after an item");
    let tops: Vec<f32> = host.slots(canvas).into_iter().map(|s| s.0).collect();
    assert!(tops.is_sorted(), "Tab and screen readers follow the visual order: {tops:?}");
}

#[test]
fn a_reversed_scroll_never_shows_one_row_twice() {
    let (mut host, scroller, canvas, _) = list(3_000);
    let mut y = 4_000.0f32;
    for (i, dy) in [80.0, -40.0, 120.0, -160.0, 200.0, -80.0, 40.0, -200.0].iter().cycle().take(64).enumerate() {
        y += dy;
        host.scroll(scroller, 0.0, y);
        let mut texts: Vec<String> = host.slots(canvas).into_iter().map(|s| s.1).collect();
        let shown = texts.len();
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), shown, "step {i} shows a row twice");
    }
}

#[test]
fn inserting_rows_leaves_no_slot_with_an_outdated_index() {
    let slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
    let out = Rc::clone(&slot);
    let first: Rc<Cell<u64>> = Rc::new(Cell::new(1_000));
    let ids = Rc::clone(&first);
    let mut host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 1_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            row_content: RowContent::Stale,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .get_key(move |i: usize| ItemKey(ids.get() + i as u64))
            .render_recycled_item(|slot: RecycledSlot| {
                Text(move || {
                    spend(3_000);
                    format!("{}/{}", slot.index.get(), slot.key.get().raw())
                })
                .into_any_view()
            })
            .build()
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    host.scroll(scroller, 0.0, 8_000.0);
    assert_ne!(host.surface.tick_demand(0), TickDemand::Idle, "some rows are stale");
    first.set(990);
    host.surface.in_root_scope(|| slot.get().expect("controller").prepend(10));
    host.commit();
    for (_, text) in host.slots(canvas) {
        let (index, key) = text.split_once('/').expect("text");
        assert_eq!(index.parse::<u64>().expect("index") + 990, key.parse::<u64>().expect("key"), "{text}");
    }
}

#[test]
fn sliver_items_recycle_across_sections_and_catch_up() {
    let mut host = Host::new(|| {
        SliverScrollView::builder()
            .slivers(vec![
                Sliver::list(ItemKey(1), 300).fixed_item_size(40.0).render_item(|i: usize| {
                    spend(1_500);
                    Text(format!("a{i}")).into_any_view()
                }),
                Sliver::list(ItemKey(2), 300).fixed_item_size(20.0).render_item(|i: usize| {
                    spend(1_500);
                    Text(format!("b{i}")).into_any_view()
                }),
            ])
            .overscan_px(0.0)
            .row_content(RowContent::Stale)
            .viewport_override(400.0)
            .viewport_cross_override(400.0)
            .test_id("sl")
            .build()
    });
    let (scroller, canvas) = (host.find("sl"), host.find("sl-canvas"));
    for y in [0.0, 6_000.0, 11_800.0, 15_000.0, 11_900.0, 0.0] {
        host.scroll(scroller, 0.0, y);
        assert!(host.slots(canvas).iter().all(|s| !s.1.is_empty()), "no empty item at {y}");
        host.settle();
        for (top, text) in host.slots(canvas) {
            let expected = if top < 12_000.0 { format!("a{}", top as usize / 40) } else { format!("b{}", (top as usize - 12_000) / 20) };
            assert_eq!(text, expected);
        }
    }
}

#[test]
fn recycled_views_update_in_place_and_lag_as_one() {
    let mut host = Host::new(|| {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(40.0),
            positioning: PositioningMode::PositionedCanvas,
            row_content: RowContent::Stale,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .render_recycled_item(|slot: RecycledSlot| {
                Text(move || {
                    spend(1_500);
                    format!("{}/{}", slot.index.get(), slot.key.get().raw())
                })
                .into_any_view()
            })
            .build()
    });
    let (scroller, canvas) = (host.find("list"), host.find("list-canvas"));
    host.scroll(scroller, 0.0, 8_000.0);
    let nodes = host.surface.store().stats().live_nodes;
    let slots = host.slots(canvas);
    for (_, text) in &slots {
        let (index, key) = text.split_once('/').expect("text");
        assert_eq!(index, key, "index and key belong to one item");
    }
    let stale = slots.iter().filter(|s| !s.1.starts_with(&format!("{}/", s.0 as usize / 40))).count();
    assert!(stale > 0, "updating text is paid from the same budget");
    host.settle();
    for (top, text) in host.slots(canvas) {
        let i = top as usize / 40;
        assert_eq!(text, format!("{i}/{i}"));
    }
    assert_eq!(host.surface.store().stats().live_nodes, nodes);
}

/// Rows of 60 and 30 px (`i % 3 == 0`) that size themselves.
fn measured_list(cost_us: u64, mode: RowContent) -> (Host, VirtualListController) {
    let slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
    let out = Rc::clone(&slot);
    let host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 2_000,
            item_size_estimate: 45.0,
            row_content: mode,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("list")
            .render_placeholder(|_: usize| {
                Node::new()
                    .style(TypedStyle::new().height_px(75.0).flex_shrink(0.0))
                    .child(Text("waiting"))
                    .into_any_view()
            })
            .render_item(move |i: usize| {
                spend(cost_us);
                let h = if i % 3 == 0 { 60.0 } else { 30.0 };
                Node::new()
                    .style(TypedStyle::new().height_px(h).flex_shrink(0.0))
                    .child(Text(format!("row {i}")))
                    .into_any_view()
            })
            .build()
    });
    (host, slot.get().expect("controller"))
}

/// Delivers the sizes the last commit laid out, like a resize observer.
fn deliver_sizes(host: &mut Host, sizes: &mut std::collections::HashMap<NodeId, (f32, f32)>) {
    let items = host.find("list-items");
    let mut batch = EventBatchBuf::new();
    let store = host.surface.store();
    let mark = *store.children(host.find("list")).last().expect("layout mark");
    for &slot in store.children(items).iter().chain([&mark]) {
        let Some(rect) = host.backend.layout_of(slot) else { continue };
        let size = (rect.width, rect.height);
        // An observer reports changes only.
        if size.1 > 0.0 && sizes.insert(slot, size) != Some(size) {
            batch.push_resize(SurfaceId::ROOT, slot, TimestampUs(now_us()), size.0, size.1);
        }
    }
    let _ = host.surface.dispatch_events(batch.as_validated());
}

/// Every row is measured as its own height, or not at all.
fn assert_own_sizes(host: &Host, ctrl: VirtualListController) {
    host.surface.in_root_scope(|| {
        for i in 0..300 {
            let (size, own) = (ctrl.item_size(i), if i % 3 == 0 { 60.0 } else { 30.0 });
            assert!(!ctrl.is_item_measured(i) || (size - own).abs() < 0.5, "row {i} measured as {size}, is {own}");
        }
    });
}

#[test]
fn measured_rows_get_their_own_size_and_never_that_of_the_row_shown_before() {
    // A browser can run a frame between a commit and its layout, so sizes come late.
    let modes = [RowContent::Exact, RowContent::Stale, RowContent::Placeholder];
    let runs = modes.into_iter().flat_map(|mode| [100, 1_500].map(|cost_us| (mode, cost_us)));
    for (mode, cost_us, late) in runs.flat_map(|(mode, cost)| [(mode, cost, false), (mode, cost, true)]) {
        let (mut host, ctrl) = measured_list(cost_us, mode);
        let scroller = host.find("list");
        let mut sizes = std::collections::HashMap::new();
        for step in 0..40u32 {
            host.scroll(scroller, 0.0, step as f32 * 230.0);
            if late {
                spend(16_000);
                host.surface.tick(0);
                host.commit();
            }
            // Also before the sizes arrive: a grid row never gets smaller again.
            assert_own_sizes(&host, ctrl);
            deliver_sizes(&mut host, &mut sizes);
        }
        for _ in 0..30 {
            spend(16_000);
            host.surface.tick(0);
            host.commit();
            deliver_sizes(&mut host, &mut sizes);
        }
        let visible = host.surface.in_root_scope(|| nativeview_reactive::untrack(|| ctrl.visible_range().get()));
        assert!(visible.len() >= 8, "{visible:?}");
        host.surface.in_root_scope(|| {
            for i in 0..visible.end {
                let measured = ctrl.is_item_measured(i);
                let size = ctrl.item_size(i);
                let own = if i % 3 == 0 { 60.0 } else { 30.0 };
                assert!(!measured || (size - own).abs() < 0.5, "row {i} measured as {size}, is {own} ({mode:?}, cost {cost_us}, late {late})");
                assert!(measured || !visible.contains(&i), "visible row {i} was never measured ({mode:?}, cost {cost_us}, late {late})");
            }
        });
    }
}

fn grid(cost_us: u64, frozen: usize) -> (Host, NodeId, NodeId) {
    let host = Host::new(move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 5_000,
            col_count: 60,
            default_row_height: 40.0,
            default_col_width: 100.0,
            overscan_rows: 1,
            overscan_cols: 1,
            frozen_rows: frozen,
            frozen_cols: frozen,
            row_content: RowContent::Stale,
            ..Grid2DControllerConfig::default()
        });
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(400.0)
            .test_id("grid")
            .render_cell(move |(cell, pin): (CellCoord, CellPin)| {
                spend(cost_us);
                Text(format!("{pin:?} r{}c{}", cell.row, cell.col)).into_any_view()
            })
            .build()
    });
    let (scroller, canvas) = (host.find("grid"), host.find("grid-canvas"));
    (host, scroller, canvas)
}

#[test]
fn grid_cells_stay_in_their_column_while_stale_and_catch_up() {
    let (mut host, scroller, canvas) = grid(500, 1);
    for (x, y) in [(0.0, 3_000.0), (0.0, 9_000.0), (0.0, 400.0), (2_000.0, 400.0), (0.0, 0.0), (1_500.0, 90_000.0)] {
        let vertical = x == 0.0 && y > 0.0;
        host.scroll(scroller, x, y);
        let store = host.surface.store();
        let mut shown = 0;
        for &slot in store.children(canvas) {
            let layout = store.try_row::<Layout>(slot).expect("layout");
            if layout.display() == Display::None {
                continue;
            }
            shown += 1;
            let text = text_of(store, slot);
            assert!(!text.is_empty(), "blank cell at {:?}", layout.inset_top().value());
            if vertical {
                let col = layout.inset_left().value() as usize / 100;
                assert!(text.ends_with(&format!("c{col}")), "a stale cell keeps its column: {text} in {col}");
            }
        }
        assert!(shown >= 9 * 3, "{shown} cells cover the viewport");
        host.settle();
        let store = host.surface.store();
        for band in ["grid-canvas", "grid-frozen-rows", "grid-frozen-cols", "grid-frozen-corner"] {
            assert_cells_match(store, host.find(band));
        }
    }
}

fn assert_cells_match(store: &nativeview_store::NodeStore, node: NodeId) {
    for &child in store.children(node) {
        let tid = store.try_row::<nativeview_tables::tables::DebugId>(child).map(|d| d.test_id().to_owned()).unwrap_or_default();
        if let Some(cell) = tid.strip_prefix("grid-cell-") {
            let (row, col) = cell.split_once('-').expect("row-col");
            let text = text_of(store, child);
            assert!(text.ends_with(&format!(" r{row}c{col}")), "{tid} shows {text}");
        } else {
            assert_cells_match(store, child);
        }
    }
}

#[test]
fn steady_grid_scrolling_creates_no_wrapper_nodes() {
    let (mut host, scroller, canvas) = grid(0, 0);
    for step in 0..6 {
        host.scroll(scroller, 0.0, step as f32 * 90.0);
    }
    let mut before: Vec<NodeId> = host.surface.store().children(canvas).to_vec();
    before.sort_unstable();
    for step in (6..80).chain((6..80).rev()) {
        host.scroll(scroller, 0.0, step as f32 * 90.0);
    }
    let mut after: Vec<NodeId> = host.surface.store().children(canvas).to_vec();
    after.sort_unstable();
    assert_eq!(before, after, "the same wrappers show every row");
}

#[test]
fn the_web_defaults_to_stale_rows_and_other_platforms_to_exact_ones() {
    {
        let _web = scoped_runtime_platform_kind(PlatformKind::Web);
        assert_eq!(RowContent::default(), RowContent::Stale);
        assert_eq!(VirtualListControllerConfig::default().row_content, RowContent::Stale);
        assert_eq!(Grid2DControllerConfig::default().row_content, RowContent::Stale);
    }
    let _ios = scoped_runtime_platform_kind(PlatformKind::Ios);
    assert_eq!(RowContent::default(), RowContent::Exact);
}

#[test]
fn slots_that_leave_before_their_layout_is_reported_are_forgotten() {
    let slot: Rc<Cell<Option<VirtualListController>>> = Rc::default();
    let out = Rc::clone(&slot);
    let mut host = Host::new(move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 2_000,
            item_size_estimate: 40.0,
            overscan: NO_OVERSCAN,
            ..VirtualListControllerConfig::default()
        });
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            // More slots than the pool keeps.
            .viewport_override(8_000.0)
            .test_id("list")
            .render_item(|i: usize| Text(format!("row {i}")).into_any_view())
            .build()
    });
    let ctrl = slot.get().expect("controller");
    let mounted = |host: &Host| host.surface.store().children(host.find("list-items")).len();
    let before = mounted(&host);
    host.surface.in_root_scope(|| ctrl.set_count(0));
    host.commit();
    assert!(mounted(&host) < before, "slots left while all of them wait");
    let mark = *host.surface.store().children(host.find("list")).last().expect("layout mark");
    let width = host.surface.store().try_row::<Layout>(mark).expect("mark").width().value();
    let mut batch = EventBatchBuf::new();
    batch.push_resize(SurfaceId::ROOT, mark, TimestampUs(now_us()), width, 1.0);
    assert!(!crate::support::panics(|| {
        let _ = host.surface.dispatch_events(batch.as_validated());
        host.commit();
    }));
}

fn mark_width(host: &Host, mark: NodeId) -> f32 {
    host.surface.store().try_row::<Layout>(mark).expect("mark").width().value()
}

fn report_mark(host: &mut Host, mark: NodeId, width: f32, height: f32) {
    let mut batch = EventBatchBuf::new();
    batch.push_resize(SurfaceId::ROOT, mark, TimestampUs(now_us()), width, height);
    let _ = host.surface.dispatch_events(batch.as_validated());
    host.commit();
}

#[test]
fn the_mark_moves_on_by_the_commit_however_many_cells_it_binds() {
    for mode in [RowContent::Exact, RowContent::Stale] {
        let mut host = Host::new(move || {
            let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
                row_count: 5_000,
                col_count: 20,
                default_row_height: 40.0,
                default_col_width: 40.0,
                row_content: mode,
                ..Grid2DControllerConfig::default()
            });
            VirtualGrid2D::builder()
                .controller(ctrl)
                .viewport_width_override(400.0)
                .viewport_height_override(400.0)
                .auto_measure_rows(true)
                .test_id("grid")
                .render_cell(|(c, _): (CellCoord, CellPin)| Text(format!("{}:{}", c.row, c.col)).into_any_view())
                .build()
        });
        let scroller = host.find("grid");
        let mark = *host.surface.store().children(scroller).last().expect("layout mark");
        assert_eq!(mark_width(&host, mark), 2.0, "the first commit binds more than 64 cells");
        for step in 1..200u32 {
            host.scroll(scroller, 0.0, step as f32 * 2_000.0 % 190_000.0);
            assert_eq!(mark_width(&host, mark), ((step + 1) % 64 + 1) as f32, "{mode:?}");
        }
    }
}

#[test]
fn a_hidden_view_does_not_settle_what_waits() {
    let (mut host, ctrl) = measured_list(100, RowContent::Stale);
    let scroller = host.find("list");
    let mark = *host.surface.store().children(scroller).last().expect("layout mark");
    let mut sizes = std::collections::HashMap::new();
    for step in 0..130u32 {
        host.scroll(scroller, 0.0, step as f32 * 230.0);
        // `display: none` reports every node as empty.
        report_mark(&mut host, mark, 0.0, 0.0);
        assert_own_sizes(&host, ctrl);
        deliver_sizes(&mut host, &mut sizes);
    }
}
