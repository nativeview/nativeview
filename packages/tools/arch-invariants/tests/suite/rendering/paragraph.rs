//! Mechanical architectural invariant guards for Option A Multi-Run Inline Attributed `text {}`:
//! - `[INV:no-legacy-single-run-text-abi]`
//! - `[INV:local-paint-op-44b]`
//! - `[INV:inline-zero-boxes]`
//! - `[INV:inline-wire-determinism]`
//! - `[INV:paragraph-run-partition]`
//! - `[INV:inline-hover-zero-relayout]`
//! - `[INV:bidi-hit-test-no-clamp]`

use nativeview_abi::{NodeId, SurfaceId};
use nativeview_arch_invariants::{assert_no_violations, repo_index, scene_abi_guard};
use nativeview_backend_skia::retained::LocalPaintOp;
use nativeview_backend_skia::{CosmicTextEngine, CursorKind, SkiaBackend};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_layout::{
    heuristic_hit_test_paragraph, paragraph_runs, paragraph_text_str, ParagraphStore,
    StoreLayoutEngine, TaffyStoreLayout, TextMeasurer,
};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba, RowPatch};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::tables::{
    Accessibility, AriaRole, Direction, Display, Interaction, Layout, StateRules, TextContent,
    TextDecoration, Typography, Visibility, Visual,
};

/// Enforces [INV:no-legacy-single-run-text-abi].
#[test]
fn no_legacy_single_run_text_abi_repo_wide() {
    assert_no_violations(
        "Zero retired single-run text ABI symbols (`NvRuntimeMeasureTextFn`, `NvRuntimeTextStyle`, `realized_kind`)",
        &scene_abi_guard::check_no_legacy_single_run_text_abi(repo_index()),
    );
}

/// Enforces [INV:local-paint-op-44b] (locked strictly at current 40 bytes).
#[test]
fn skia_local_paint_op_size_locked_at_most_44_bytes() {
    let actual = core::mem::size_of::<LocalPaintOp>();
    assert_eq!(
        actual, 40,
        "[INV:local-paint-op-44b] `LocalPaintOp` size changed from 40 bytes to {actual} bytes"
    );
    let chunks_src = repo_index()
        .read_text("packages/core/compositor/src/chunks/op.rs")
        .expect("chunks/op.rs must exist");
    assert!(
        chunks_src.contains("size_of::<LocalPaintOp>() == 40"),
        "[INV:local-paint-op-44b] `chunks/op.rs` must keep a compile-time `size_of::<LocalPaintOp>() == 40` lock"
    );
}

/// Enforces [INV:inline-zero-boxes] and [INV:paragraph-run-partition].
#[test]
fn inline_nodes_create_zero_layout_boxes_and_runs_partition_utf8_text() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let vp = Viewport {
        width: 400.0,
        height: 240.0,
        scale_factor: 1.0,
    };

    let (para, inline_a, inline_b, inline_hidden, inline_none) = {
        let mut tx = store.tx();
        let p = tx.create();
        let a = tx.create();
        let b = tx.create();
        let hid = tx.create();
        let none = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[a, hid, none]);
        tx.set_children(a, &[b]);
        tx.edit::<Layout>(p).width(Length::points(320.0));
        tx.edit::<TextContent>(p).text("");
        tx.edit::<Accessibility>(a).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(a).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<Typography>(a).font_family("monospace");
        tx.edit::<TextContent>(b).text("Café 🚀 مرحبا ");
        tx.edit::<Visual>(hid).visibility(Visibility::Hidden);
        tx.edit::<TextContent>(hid).text("ghost");
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<TextContent>(none).text("SKIP");
        tx.commit_into(&mut changes);
        (p, a, b, hid, none)
    };

    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));

    let yoga_opt = YogaLayoutEngine::is_available().then(|| {
        let mut y = YogaLayoutEngine::new().expect("yoga engine");
        y.sync_changes(&store, &changes);
        assert!(y.compute_layout(&store, NodeId::ROOT, vp));
        y
    });

    assert!(taffy.layout_of(para).is_some());
    if let Some(ref yoga) = yoga_opt {
        assert!(yoga.layout_of(para).is_some());
    }
    for inline_id in [inline_a, inline_b, inline_hidden, inline_none] {
        assert!(store.is_inline(inline_id));
        assert!(taffy.layout_of(inline_id).is_none());
        if let Some(ref yoga) = yoga_opt {
            assert!(yoga.layout_of(inline_id).is_none());
        }
    }

    let paras = taffy.paragraphs();
    let span = paras.paragraph_of(para).expect("paragraph span");
    let view = paras.paragraph_view(&store, para).expect("paragraph view");
    let text = paragraph_text_str(&view);
    let runs = paragraph_runs(&view);
    assert_eq!(text.len() as u32, span.text_len.raw());
    assert_eq!(runs.len() as u32, span.run_len.raw());

    let mut cursor = 0u32;
    let slab_len = store.text_slab().len();
    for run in runs {
        assert!(store.is_live(run.node_id));
        assert_eq!(run.text_off.raw(), cursor);
        let end = run.text_off.raw().checked_add(run.text_len.raw()).expect("no overflow");
        assert!(text.is_char_boundary(run.text_off.as_usize()));
        assert!(text.is_char_boundary(end as usize));
        let fam_end = run
            .font_family_off
            .as_usize()
            .checked_add(run.font_family_len.as_usize())
            .expect("family range");
        assert!(fam_end <= slab_len);
        cursor = end;
    }
    assert_eq!(cursor, span.text_len.raw());
}

/// Enforces [INV:inline-wire-determinism].
#[test]
fn inline_flags_and_paragraph_runs_are_deterministic_across_nv02_wire() {
    let mut src = NodeStore::new();
    let mut dst = NodeStore::replica();
    let mut src_ch = ChangeSet::default();
    let mut dst_ch = ChangeSet::default();
    let mut src_ps = ParagraphStore::new();
    let mut dst_ps = ParagraphStore::new();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut wire = Vec::new();

    let (holder, para, movable) = {
        let mut tx = src.tx();
        let h = tx.create();
        let p = tx.create();
        let m = tx.create();
        let l = tx.create();
        tx.set_children(NodeId::ROOT, &[h, p]);
        tx.set_children(h, &[m]);
        tx.set_children(m, &[l]);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(l).text("span");
        tx.commit_into(&mut src_ch);
        (h, p, m)
    };

    for step in 0..3u8 {
        if step == 1 {
            let mut tx = src.tx();
            tx.set_children(holder, &[]);
            tx.set_children(para, &[movable]);
            tx.commit_into(&mut src_ch);
        } else if step == 2 {
            let mut tx = src.tx();
            tx.set_children(para, &[]);
            tx.set_children(holder, &[movable]);
            tx.commit_into(&mut src_ch);
        }
        wire.clear();
        enc.encode(&src, &src_ch, &mut wire);
        {
            let mut tx = dst.tx();
            dec.apply(&mut tx, &wire).expect("decode NV02");
            tx.commit_into(&mut dst_ch);
        }
        src_ps.sync_changes(&src, &src_ch, nativeview_layout::InheritedText::default(), None, false);
        dst_ps.sync_changes(&dst, &dst_ch, nativeview_layout::InheritedText::default(), None, false);
        assert_eq!(src.capacity(), dst.capacity());
        for idx in 0..src.capacity() {
            assert_eq!(
                src.id_at(idx).is_some_and(|id| src.is_inline(id)),
                dst.id_at(idx).is_some_and(|id| dst.is_inline(id))
            );
        }
        assert_eq!(src_ps.spans(), dst_ps.spans());
        for span in src_ps.spans() {
            assert_eq!(
                src_ps.paragraph_runs_slice(span.owner_node_id),
                dst_ps.paragraph_runs_slice(span.owner_node_id)
            );
        }
    }
}

/// Enforces [INV:inline-hover-zero-relayout].
#[test]
fn inline_hover_toggle_causes_zero_relayout_and_single_chunk_repaint() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 500.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (para, link_node) = {
        let mut tx = store.tx();
        let p = tx.create();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[a, b]);
        tx.edit::<Layout>(p).width(Length::points(400.0));
        tx.edit::<Typography>(p).font_size(16.0).color(Rgba::BLACK);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(a).text("Click ");
        let mut hover = RowPatch::new();
        hover
            .set(Typography::COLOR, Rgba::rgb(220, 38, 38))
            .set(Typography::TEXT_DECORATION, TextDecoration::UNDERLINE);
        let rules = StateRules::new(vec![StateStyleRule::new(InteractionState::HOVER, hover)]);
        tx.edit::<Accessibility>(b).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(b)
            .cursor(CursorKind::Pointer)
            .focusable(true)
            .state_rules(Some(&rules));
        tx.edit::<TextContent>(b).text("here");
        tx.commit_into(&mut changes);
        (p, b)
    };
    backend.commit(&store, &changes).expect("commit");
    let bounds = backend
        .inline_node_bounds(&store, para, link_node)
        .expect("inline bounds");

    let stats_before = backend.scene().stats();
    let changed = backend
        .resolve_mouse(
            &store,
            nativeview_abi::InteractionEvent::PointerMove,
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height * 0.5,
            &mut nativeview_abi::EventBatchBuf::new(),
        )
        .changed;
    let stats_after = backend.scene().stats();
    assert!(changed, "entering inline hover link must repaint");
    assert_eq!(
        stats_after.layout_tree_syncs - stats_before.layout_tree_syncs,
        0
    );
    assert_eq!(
        stats_after.chunks_emitted - stats_before.chunks_emitted,
        1
    );
}

/// Enforces [INV:bidi-hit-test-no-clamp].
#[test]
fn bidi_paragraph_hit_test_never_clamps_trailing_whitespace() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para, rtl_node) = {
        let mut tx = store.tx();
        let p = tx.create();
        let l1 = tx.create();
        let rtl = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[l1, rtl]);
        tx.edit::<Layout>(p)
            .width(Length::points(480.0))
            .direction(Direction::Ltr);
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(l1).text("Hi ");
        tx.edit::<Accessibility>(rtl).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(rtl).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<TextContent>(rtl).text("مرحبا");
        tx.commit_into(&mut changes);
        (p, rtl)
    };

    let mut ps = ParagraphStore::new();
    ps.sync_changes(&store, &changes, nativeview_layout::InheritedText::default(), None, false);
    let view = ps.paragraph_view(&store, para).expect("view");
    let engine = CosmicTextEngine::shared();

    assert_eq!(engine.hit_test_paragraph(&view, 480.0, 460.0, 8.0), None);
    assert_eq!(heuristic_hit_test_paragraph(&view, 480.0, 460.0, 8.0), None);

    if let Some(bounds) = engine.inline_node_bounds(&view, 480.0, rtl_node, &store) {
        assert_eq!(
            engine.hit_test_paragraph(
                &view,
                480.0,
                bounds.x + bounds.width * 0.5,
                bounds.y + bounds.height * 0.5
            ),
            Some(rtl_node)
        );
    }
}
