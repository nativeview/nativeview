//! Zero-allocation steady-state inline `:hover` guard (`[INV:inline-hover-zero-relayout]`):
//! hovering into and out of an inline `a { href }` inside a 10-run rich paragraph performs
//! **0 heap allocations**, **0 layout passes**, and repaints strictly **1 paragraph chunk**.

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::{CursorKind, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Interaction, Layout, Responsive, TextContent, TextDecoration,
    Typography,
};

use nativeview_test_support::{AllocStats, measure_process_allocs};
nativeview_test_support::install_counting_allocator!();

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn counting_alloc_positive_probe() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        let v = black_box(vec![9u8; 64]);
        black_box(v);
    });
    assert!(allocs >= 1, "CountingAlloc must detect heap allocations");
}

#[test]
fn inline_link_hover_toggle_is_zero_alloc_zero_relayout_single_chunk() {
    let _guard = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 600.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (para, link_node) = {
        let mut tx = store.tx();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.edit::<Layout>(p).width(Length::points(560.0));
        tx.edit::<Typography>(p).font_size(16.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(p).text("");

        let mut hover_patch = RowPatch::new();
        hover_patch
            .set(Typography::COLOR, Rgba::rgb(220, 38, 38))
            .set(Typography::TEXT_DECORATION, TextDecoration::UNDERLINE)
            .set(Typography::TEXT_DECORATION_COLOR, Some(Rgba::rgb(37, 99, 235)))
            .set(Typography::TEXT_DECORATION_THICKNESS, Length::percent(10.0))
            .set(Typography::TEXT_UNDERLINE_OFFSET, Length::points(4.0));
        let rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::HOVER,
            hover_patch,
        )]);

        let mut children = Vec::with_capacity(10);
        let mut link_id = NodeId::NULL;
        for i in 0..10usize {
            let child = tx.create();
            if i == 5 {
                tx.edit::<Accessibility>(child).role(Some(AriaRole::Link));
                tx.edit::<Interaction>(child)
                    .cursor(CursorKind::Pointer)
                    .focusable(true);
                tx.edit::<Responsive>(child).style_rules(Some(&rules));
                tx.edit::<Typography>(child).color(Rgba::rgb(37, 99, 235));
                tx.edit::<TextContent>(child).text("docs-link");
                link_id = child;
            } else {
                tx.edit::<TextContent>(child).text("word ");
            }
            children.push(child);
        }
        tx.set_children(p, &children);
        tx.commit_into(&mut changes);
        (p, link_id)
    };

    backend
        .commit(&store, &changes)
        .expect("commit 10-run paragraph");

    let link_bounds = backend
        .inline_node_bounds(&store, para, link_node)
        .expect("inline link must have non-empty visual bounds");
    let link_x = link_bounds.x + link_bounds.width * 0.5;
    let link_y = link_bounds.y + link_bounds.height * 0.5;
    let outside_x = 590.0f32;
    let outside_y = 190.0f32;

    // Warm up hit-test cache, hover chain, in-place paragraph snapshot buffers and the resolved
    // event batch; every move goes through the core pointer stage.
    let mut out = nativeview_abi::EventBatchBuf::new();
    let mut hover = |backend: &mut SkiaBackend, x: f32, y: f32| {
        out.clear();
        backend.resolve_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, x, y, &mut out).changed
    };
    assert!(hover(&mut backend, link_x, link_y));
    assert_eq!(backend.current_cursor(&store), CursorKind::Pointer);
    assert!(hover(&mut backend, outside_x, outside_y));
    assert_eq!(backend.current_cursor(&store), CursorKind::Default);

    let stats_before = backend.scene().stats();
    let ((), AllocStats { allocs, .. }) = measure_process_allocs(|| {
        for _ in 0..100 {
            let enter_dirty = hover(&mut backend, link_x, link_y);
            black_box(enter_dirty);
            let leave_dirty = hover(&mut backend, outside_x, outside_y);
            black_box(leave_dirty);
        }
    });
    let stats_after = backend.scene().stats();

    assert_eq!(
        allocs, 0,
        "200x inline `:hover` enter/leave toggles must perform 0 heap allocations, got {allocs}"
    );
    assert_eq!(
        stats_after.layout_tree_syncs - stats_before.layout_tree_syncs,
        0,
        "inline `:hover` color/underline toggle must trigger 0 layout passes"
    );
    assert_eq!(
        stats_after.chunks_emitted - stats_before.chunks_emitted,
        200,
        "each hover enter/leave must repaint strictly 1 paragraph chunk"
    );
}
