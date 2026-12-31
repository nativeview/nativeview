//! Integration tests for [`AnchoredMargin`] covering block `y`-alignment, downward collision
//! resolution, unanchored sequential flow, empty-state omission, and selective passive-pane
//! scrolling on selection change.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, FrameId, LayoutEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::LocalSignal;
use nativeview_store::{Length, NodeId};
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Layout, Scroll};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

use nativeview_ui::components::reading::{
    AnchoredMargin, AnchoredMarginEntry, MarginSelectSource, use_anchored_margin,
};

fn find_by_test_id(surface: &ReactiveSurface, tid: &str) -> Option<NodeId> {
    surface.store().live_nodes().find(|&id| {
        surface
            .store()
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
    })
}

fn push_layout(
    events: &mut EventBatchBuf,
    node: NodeId,
    y: f32,
    height: f32,
    ts: u64,
) {
    events.push_layout(LayoutEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ts),
        x: 0.0,
        y,
        width: 320.0,
        height,
    });
}

#[test]
fn anchored_margin_aligns_to_blocks_resolves_collisions_and_scrolls_only_passive_pane() {
    let entries_cell: Rc<Cell<Option<LocalSignal<Vec<AnchoredMarginEntry>>>>> = Rc::new(Cell::new(None));
    let entries_cap = Rc::clone(&entries_cell);
    let handle_cell = Rc::new(Cell::new(None));
    let handle_cap = Rc::clone(&handle_cell);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let entries_sig = LocalSignal::new(vec![
            AnchoredMarginEntry::new("m1", "b1", |active| {
                AnyView::new(Text(if active { "Note 1 (active)" } else { "Note 1" }))
            })
            .with_estimated_height_px(60.0),
            AnchoredMarginEntry::new("m2", "b2", |active| {
                AnyView::new(Text(if active { "Note 2 (active)" } else { "Note 2" }))
            })
            .with_estimated_height_px(60.0),
            AnchoredMarginEntry::new("m-global", "", |_active| {
                AnyView::new(Text("Page-wide note"))
            })
            .with_estimated_height_px(40.0),
        ]);
        entries_cap.set(Some(entries_sig));
        let handle = use_anchored_margin();
        handle_cap.set(Some(handle));
        let primary_content = handle.primary_content(
            Node::new()
                .test_id("primary-content")
                .child(handle.target_block("b1", Node::new().test_id("block-b1").child(Text("P1"))))
                .child(handle.target_block("b2", Node::new().test_id("block-b2").child(Text("P2")))),
        );
        let primary = handle.primary_surface(
            Node::new().test_id("primary-surface").child(primary_content),
        );
        Node::new().child(primary).child(
            AnchoredMargin::builder()
                .handle(handle)
                .entries(move || entries_sig.get())
                .min_gap_px(8.0)
                .width_px(336.0)
                .test_id("margin")
                .build(),
        )
    });

    let mut backend = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let primary_surface = find_by_test_id(&surface, "primary-surface").expect("primary surface");
    let primary_content = find_by_test_id(&surface, "primary-content").expect("primary content");
    let margin_surface = find_by_test_id(&surface, "margin").expect("margin surface");
    let b1 = find_by_test_id(&surface, "block-b1").expect("b1");
    let b2 = find_by_test_id(&surface, "block-b2").expect("b2");
    let m1 = find_by_test_id(&surface, "margin-item-m1").expect("m1");
    let m2 = find_by_test_id(&surface, "margin-item-m2").expect("m2");
    let m_global = find_by_test_id(&surface, "margin-item-m-global").expect("unanchored item");

    assert_eq!(
        surface.store().try_row::<Accessibility>(margin_surface).and_then(|a| a.role()),
        Some(AriaRole::Complementary)
    );

    // Deliver primary layout: surface at y=0, height=600; b1 at y=100, b2 at y=130 (colliding).
    let mut ev = EventBatchBuf::new();
    push_layout(&mut ev, primary_surface, 0.0, 600.0, 1);
    push_layout(&mut ev, primary_content, 0.0, 2000.0, 2);
    push_layout(&mut ev, margin_surface, 0.0, 600.0, 3);
    push_layout(&mut ev, b1, 100.0, 40.0, 4);
    push_layout(&mut ev, b2, 130.0, 40.0, 5);
    push_layout(&mut ev, m1, 100.0, 60.0, 6);
    push_layout(&mut ev, m2, 500.0, 60.0, 7);
    surface.dispatch_events(ev.as_validated());
    surface.commit_to(FrameId(2), &mut backend).expect("frame 2");

    // b1 at 100, b2 collides (130 < 100 + 60 + 8) -> pushed to 168; unanchored flows to 236.
    assert_eq!(
        surface.store().try_row::<Layout>(m1).map(|l| l.inset_top()),
        Some(Length::points(100.0))
    );
    assert_eq!(
        surface.store().try_row::<Layout>(m2).map(|l| l.inset_top()),
        Some(Length::points(168.0))
    );
    assert_eq!(
        surface.store().try_row::<Layout>(m_global).map(|l| l.inset_top()),
        Some(Length::points(236.0))
    );

    // Selecting b2 from Primary scrolls ONLY the passive margin pane (primary stays unmoved).
    surface.in_root_scope(|| {
        handle_cell
            .get()
            .unwrap()
            .select(Some("b2"), MarginSelectSource::Primary);
    });
    surface.commit_to(FrameId(3), &mut backend).expect("frame 3");
    let primary_scroll = surface.store().try_row::<Scroll>(primary_surface).expect("primary scroll");
    let margin_scroll = surface.store().try_row::<Scroll>(margin_surface).expect("margin scroll");
    assert_eq!(primary_scroll.requested_scroll_seq(), 0, "active primary pane must not scroll");
    assert!(margin_scroll.requested_scroll_seq() > 0, "passive margin pane aligns to selection");

    // When entries become empty with hide_when_empty = true, no empty margin box remains mounted.
    surface.in_root_scope(|| {
        entries_cell.get().expect("entries signal").set(Vec::new());
    });
    surface.commit_to(FrameId(4), &mut backend).expect("frame 4");
    assert!(find_by_test_id(&surface, "margin").is_none());
}
