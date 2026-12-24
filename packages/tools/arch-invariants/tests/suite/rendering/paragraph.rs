//! Mechanical architectural invariant guards for Option A Multi-Run Inline Attributed `text {}`:
//! - `[INV:no-legacy-single-run-text-abi]`
//! - `[INV:local-paint-op-44b]`
//! - `[INV:inline-zero-boxes]`
//! - `[INV:inline-wire-determinism]`
//! - `[INV:paragraph-run-partition]`
//! - `[INV:inline-hover-zero-relayout]`
//! - `[INV:bidi-hit-test-no-clamp]`
//! - `[INV:out-of-flow-overlays]`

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
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRole, DebugId, Direction, Display, Interaction, Layout, Overlay, OverlayFlags,
    OverlayLayer, Responsive, TextContent,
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
        tx.edit::<Typography>(a)
            .font_family(Some(&nativeview_store::TextRes::from("monospace")));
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

    assert_runs_partition_paragraph_text(&store, taffy.paragraphs(), para);
}

/// [INV:paragraph-run-partition]: `para`'s runs are contiguous, cover `0..text_len` on UTF-8 char
/// boundaries, name live nodes, and keep their font family inside the text slab.
fn assert_runs_partition_paragraph_text(store: &NodeStore, paras: &ParagraphStore, para: NodeId) {
    let span = paras.paragraph_of(para).expect("paragraph span");
    let view = paras.paragraph_view(store, para).expect("paragraph view");
    let text = paragraph_text_str(&view);
    let runs = paragraph_runs(&view);
    assert_eq!(text.len() as u32, span.text_len.raw());
    assert_eq!(runs.len() as u32, span.run_len.raw());

    let mut cursor = 0u32;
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
        assert!(fam_end <= view.font_families_slab.len);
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
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::state(InteractionState::HOVER),
            hover,
        )]);
        tx.edit::<Accessibility>(b).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(b)
            .cursor(CursorKind::Pointer)
            .focusable(true);
        tx.edit::<Responsive>(b).style_rules(Some(&rules));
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

/// Enforces [INV:out-of-flow-overlays]: an `nv.overlay` node inside a paragraph (a hover card anchored to
/// a link run) leaves the inline formatting context: it and its subtree are never `INLINE`, add
/// no runs to the paragraph, and lay out as a hoisted box; detaching the table turns it back into
/// inline runs. Flags replay bit-identically over NV02.
#[test]
fn overlays_inside_paragraphs_are_out_of_flow_boxes() {
    let mut store = NodeStore::new();
    let mut replica = NodeStore::replica();
    let mut changes = ChangeSet::default();
    let mut replica_changes = ChangeSet::default();
    let (mut enc, mut dec, mut wire) = (WireEncoder::default(), WireDecoder::default(), Vec::new());
    let mut layout = TaffyStoreLayout::new();
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };

    let (para, link, card, card_text) = {
        let mut tx = store.tx();
        let [p, before, link, label, card, card_text, after] = [(); 7].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[before, link, after]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<Layout>(p).width(Length::points(320.0));
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(before).text("and ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<DebugId>(link).id("api-link");
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<TextContent>(after).text(", without");
        tx.edit::<Overlay>(card)
            .layer(OverlayLayer::Popover)
            .anchor_id("api-link")
            .options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<TextContent>(card_text).text("Quick doc");
        tx.commit_into(&mut changes);
        (p, link, card, card_text)
    };

    let mut frame = |store: &NodeStore,
                     changes: &ChangeSet,
                     replica: &mut NodeStore,
                     replica_changes: &mut ChangeSet,
                     layout: &mut TaffyStoreLayout| {
        wire.clear();
        enc.encode(store, changes, &mut wire);
        let mut tx = replica.tx();
        dec.apply(&mut tx, &wire).expect("NV02 decode");
        tx.commit_into(replica_changes);
        for idx in 0..store.capacity() {
            assert_eq!(
                store.id_at(idx).is_some_and(|id| store.is_inline(id)),
                replica.id_at(idx).is_some_and(|id| replica.is_inline(id)),
                "slot {idx} INLINE diverged across NV02"
            );
        }
        layout.sync_changes(store, changes);
        assert!(layout.compute_layout(store, NodeId::ROOT, vp));
        for span in layout.paragraphs().spans() {
            assert_runs_partition_paragraph_text(store, layout.paragraphs(), span.owner_node_id);
        }
    };

    frame(&store, &changes, &mut replica, &mut replica_changes, &mut layout);
    assert!(store.is_inline(link));
    assert!(store.is_out_of_flow(card) && !store.is_inline(card) && !store.is_inline(card_text));
    assert_eq!(
        layout.paragraphs().paragraph_text_str(&store, para),
        Some("and MemoryCameraBackend, without"),
        "the card's text never joins the paragraph"
    );
    assert!(layout.layout_of(link).is_none(), "[INV:inline-zero-boxes]");
    let card_box = layout.layout_of(card).expect("the open card lays out as a box");
    assert_eq!(card_box.width, 200.0);
    assert!(card_box.height > 0.0, "the card wraps its compiled paragraph");
    assert_eq!(
        layout.paragraphs().paragraph_text_str(&store, card_text),
        Some("Quick doc"),
        "a paragraph inside the hoisted card compiles"
    );
    let text_box = layout.layout_of(card_text).expect("the card's content lays out as boxes");
    assert!(text_box.width > 0.0 && text_box.height > 0.0, "{text_box:?}");

    // A localized edit inside the card restarts from its own subtree, not a full walk.
    let full_walks = layout.full_inherit_walk_count();
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(card_text).text("Quick documentation");
        tx.edit::<Typography>(card).font_weight(700);
        tx.commit_into(&mut changes);
    }
    frame(&store, &changes, &mut replica, &mut replica_changes, &mut layout);
    assert_eq!(layout.full_inherit_walk_count(), full_walks, "no full walk for a card edit");
    assert_eq!(
        layout.paragraphs().paragraph_text_str(&store, card_text),
        Some("Quick documentation")
    );
    let wider = layout.layout_of(card_text).expect("card text box");
    assert!(wider.width >= text_box.width, "{wider:?} vs {text_box:?}");

    // Detaching the overlay table makes the subtree inline runs of the paragraph again.
    {
        let mut tx = store.tx();
        tx.detach::<Overlay>(card);
        tx.commit_into(&mut changes);
    }
    frame(&store, &changes, &mut replica, &mut replica_changes, &mut layout);
    assert!(store.is_inline(card) && store.is_inline(card_text));
    assert_eq!(
        layout.paragraphs().paragraph_text_str(&store, para),
        Some("and MemoryCameraBackendQuick documentation, without")
    );
    assert!(layout.layout_of(card).is_none());

    // Re-attaching takes it out of flow again.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    frame(&store, &changes, &mut replica, &mut replica_changes, &mut layout);
    assert!(!store.is_inline(card) && !store.is_inline(card_text));
    assert_eq!(
        layout.paragraphs().paragraph_text_str(&store, para),
        Some("and MemoryCameraBackend, without")
    );
}
