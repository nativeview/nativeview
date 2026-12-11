//! Core layout & store invariants for multi-run inline attributed paragraphs:
//! - `[INV:inline-zero-boxes]`: Inline nodes have zero Taffy boxes and zero layout rects.
//! - `[INV:inline-wire-determinism]`: Direct vs `NV02` wire replay produces bit-identical
//!   `NodeRow::flags`, `NvParagraphSpan`s, and `NvTextRun`s across `box <-> inline` reparenting.
//! - `[INV:paragraph-run-partition]`: Every live paragraph's runs partition `0..text_len` on UTF-8
//!   char boundaries with live `node_id`s and valid `font_family` ranges.

use nativeview_engine::Viewport;
use nativeview_layout::{paragraph_runs, paragraph_text_str, InheritedText, ParagraphStore, TaffyStoreLayout};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{
    Accessibility, AriaRole, CursorKind, DebugId, Display, Interaction, Layout, Overlay,
    OverlayFlags, OverlayLayer, TextContent, Typography, Visibility, Visual,
};

fn assert_run_partition_invariant(store: &NodeStore, paras: &ParagraphStore) {
    let text_slab_len = store.text_slab().len();
    for span in paras.spans() {
        assert!(
            store.is_live(span.owner_node_id),
            "paragraph owner {:?} must be live",
            span.owner_node_id
        );
        let view = paras
            .paragraph_view(store, span.owner_node_id)
            .expect("view exists");
        let full_text = paragraph_text_str(&view);
        assert_eq!(full_text.len() as u32, span.text_len.raw());
        let runs = paragraph_runs(&view);
        assert_eq!(runs.len() as u32, span.run_len.raw());

        let mut cursor = 0u32;
        for run in runs {
            assert!(
                store.is_live(run.node_id),
                "run node {:?} must be live",
                run.node_id
            );
            assert_eq!(run.text_off.raw(), cursor, "runs must be contiguous & monotonic");
            let end = run
                .text_off
                .raw()
                .checked_add(run.text_len.raw())
                .expect("no overflow");
            assert!(
                (end as usize) <= full_text.len(),
                "run end exceeds paragraph text"
            );
            assert!(
                full_text.is_char_boundary(run.text_off.as_usize())
                    && full_text.is_char_boundary(end as usize),
                "run range must align to UTF-8 char boundaries"
            );
            let fam_end = run
                .font_family_off
                .as_usize()
                .checked_add(run.font_family_len.as_usize())
                .expect("family range overflow");
            assert!(
                fam_end <= text_slab_len,
                "font_family span out of bounds: {fam_end} > {text_slab_len}"
            );
            cursor = end;
        }
        assert_eq!(
            cursor,
            span.text_len.raw(),
            "runs must cover entire 0..text_len without trailing gap"
        );
    }
}

#[test]
fn inline_nodes_have_zero_taffy_boxes_and_valid_run_partition() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut layout = TaffyStoreLayout::new();
    let vp = Viewport {
        width: 400.0,
        height: 300.0,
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
        tx.edit::<Typography>(a).font_family("JetBrains Mono, monospace");
        tx.edit::<TextContent>(b).text("Café 🚀 ");
        tx.edit::<Visual>(hid).visibility(Visibility::Hidden);
        tx.edit::<TextContent>(hid).text("ghost ");
        tx.edit::<Layout>(none).display(Display::None);
        tx.edit::<TextContent>(none).text("SKIPPED");
        tx.commit_into(&mut changes);
        (p, a, b, hid, none)
    };

    layout.sync_changes(&store, &changes);
    assert!(layout.compute_layout(&store, NodeId::ROOT, vp));

    assert!(layout.layout_of(para).is_some(), "paragraph root gets a box");
    for inline_id in [inline_a, inline_b, inline_hidden, inline_none] {
        assert!(store.is_inline(inline_id));
        assert!(
            layout.layout_of(inline_id).is_none(),
            "[INV:inline-zero-boxes] inline node {inline_id:?} must not have a layout box"
        );
    }
    let paras = layout.paragraphs();
    assert_eq!(paras.paragraph_text_str(&store, para), Some("Café 🚀 ghost "));
    assert_run_partition_invariant(&store, paras);
}

/// `[INV:out-of-flow-overlays]`: an `nv.overlay` node inside a paragraph (a hover card anchored to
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
        assert_run_partition_invariant(store, layout.paragraphs());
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

#[test]
fn inline_wire_determinism_across_box_and_inline_reparenting() {
    let mut src_store = NodeStore::new();
    let mut dst_store = NodeStore::replica();
    let mut src_changes = ChangeSet::default();
    let mut dst_changes = ChangeSet::default();
    let mut src_paras = ParagraphStore::new();
    let mut dst_paras = ParagraphStore::new();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut wire_buf = Vec::new();

    let mut sync_both = |src_store: &NodeStore,
                         src_changes: &ChangeSet,
                         dst_store: &mut NodeStore,
                         dst_changes: &mut ChangeSet,
                         src_paras: &mut ParagraphStore,
                         dst_paras: &mut ParagraphStore,
                         enc: &mut WireEncoder,
                         dec: &mut WireDecoder,
                         frame: u64| {
        wire_buf.clear();
        enc.encode(src_store, src_changes, &mut wire_buf);
        {
            let mut tx = dst_store.tx();
            dec.apply(&mut tx, &wire_buf).expect("NV02 decode");
            tx.commit_into(dst_changes);
        }
        src_paras.sync_changes(src_store, src_changes, InheritedText::default(), None, false);
        dst_paras.sync_changes(dst_store, dst_changes, InheritedText::default(), None, false);

        assert_eq!(src_store.capacity(), dst_store.capacity());
        for idx in 0..src_store.capacity() {
            assert_eq!(
                src_store.id_at(idx).is_some_and(|id| src_store.is_inline(id)),
                dst_store.id_at(idx).is_some_and(|id| dst_store.is_inline(id)),
                "frame {frame} slot {idx} INLINE flag diverged across NV02"
            );
        }
        assert_eq!(src_paras.spans(), dst_paras.spans());
        for span in src_paras.spans() {
            assert_eq!(
                src_paras.paragraph_runs_slice(span.owner_node_id),
                dst_paras.paragraph_runs_slice(span.owner_node_id),
                "frame {frame} runs diverged for {:?}",
                span.owner_node_id
            );
            assert_eq!(
                src_paras.paragraph_text_str(src_store, span.owner_node_id),
                dst_paras.paragraph_text_str(dst_store, span.owner_node_id),
            );
        }
        assert_run_partition_invariant(src_store, src_paras);
        assert_run_partition_invariant(dst_store, dst_paras);
    };

    // Frame 1: create box container, paragraph root, and movable child (starts as box).
    let (box_holder, para, movable, leaf) = {
        let mut tx = src_store.tx();
        let holder = tx.create();
        let p = tx.create();
        let m = tx.create();
        let l = tx.create();
        tx.set_children(NodeId::ROOT, &[holder, p]);
        tx.set_children(holder, &[m]);
        tx.set_children(m, &[l]);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<Typography>(m).color(Rgba::rgb(12, 34, 56));
        tx.edit::<TextContent>(l).text("movable");
        tx.commit_into(&mut src_changes);
        (holder, p, m, l)
    };
    sync_both(
        &src_store, &src_changes, &mut dst_store, &mut dst_changes,
        &mut src_paras, &mut dst_paras, &mut enc, &mut dec, 1,
    );
    assert!(!src_store.is_inline(movable));
    assert!(!src_store.is_inline(leaf));

    // Frame 2: reparent `movable` from box container into paragraph root (`box -> inline`).
    {
        let mut tx = src_store.tx();
        tx.set_children(box_holder, &[]);
        tx.set_children(para, &[movable]);
        tx.commit_into(&mut src_changes);
    }
    sync_both(
        &src_store, &src_changes, &mut dst_store, &mut dst_changes,
        &mut src_paras, &mut dst_paras, &mut enc, &mut dec, 2,
    );
    assert!(src_store.is_inline(movable));
    assert!(src_store.is_inline(leaf));
    assert_eq!(src_paras.paragraph_text_str(&src_store, para), Some("movable"));

    // Frame 3: reparent `movable` back out to box container (`inline -> box`).
    {
        let mut tx = src_store.tx();
        tx.set_children(para, &[]);
        tx.set_children(box_holder, &[movable]);
        tx.commit_into(&mut src_changes);
    }
    sync_both(
        &src_store, &src_changes, &mut dst_store, &mut dst_changes,
        &mut src_paras, &mut dst_paras, &mut enc, &mut dec, 3,
    );
    assert!(!src_store.is_inline(movable));
    assert!(!src_store.is_inline(leaf));
}

#[test]
fn reparenting_container_with_multiple_paragraphs_into_outer_paragraph_unlinks_all_spans() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut paras = ParagraphStore::new();

    let (outer_para, holder, container, p1, p2) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let h = tx.create();
        let cont = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(NodeId::ROOT, &[outer, h]);
        tx.set_children(h, &[cont]);
        tx.set_children(cont, &[c1, c2]);
        tx.edit::<TextContent>(outer).text("Outer: ");
        tx.edit::<TextContent>(c1).text("first ");
        tx.edit::<TextContent>(c2).text("second");
        tx.commit_into(&mut changes);
        (outer, h, cont, c1, c2)
    };
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
    assert!(paras.paragraph_of(p1).is_some());
    assert!(paras.paragraph_of(p2).is_some());
    assert_eq!(paras.spans().len(), 3);

    // Reparent `container` (with 2 paragraph children) into `outer_para`: neither sibling may be
    // dropped by re-entrant `subtree_stack` clears.
    {
        let mut tx = store.tx();
        tx.set_children(holder, &[]);
        tx.set_children(outer_para, &[container]);
        tx.commit_into(&mut changes);
    }
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
    assert!(store.is_inline(container));
    assert!(store.is_inline(p1));
    assert!(store.is_inline(p2));
    assert!(paras.paragraph_of(p1).is_none(), "p1 span must be unlinked");
    assert!(paras.paragraph_of(p2).is_none(), "p2 span must be unlinked");
    assert_eq!(paras.spans().len(), 1);
    assert_eq!(
        paras.paragraph_text_str(&store, outer_para),
        Some("Outer: first second")
    );
    assert_run_partition_invariant(&store, &paras);
}

#[test]
fn compile_paragraph_refreshes_relocated_str_arena_offsets_when_hashes_match() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut paras = ParagraphStore::new();

    let (para, decoy) = {
        let mut tx = store.tx();
        let p = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[p, d]);
        tx.edit::<TextContent>(p).text("a");
        tx.edit::<Typography>(p).font_family("Mono");
        tx.edit::<TextContent>(d).text("x");
        tx.commit_into(&mut changes);
        (p, d)
    };
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
    assert_eq!(paras.paragraph_text_str(&store, para), Some("a"));

    // Within one commit, grow then revert `para`'s text & font_family while letting `decoy`
    // recycle the old `StrArena` slots with unrelated bytes (`ZZZZ` / `XXXX`).
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(para).text("much longer string here");
        tx.edit::<Typography>(para).font_family("VeryLongFontFamilyName");
        tx.edit::<TextContent>(decoy).text("ZZZZ");
        tx.edit::<Typography>(decoy).font_family("XXXX");
        tx.edit::<TextContent>(para).text("a");
        tx.edit::<Typography>(para).font_family("Mono");
        tx.commit_into(&mut changes);
    }
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);

    let view = paras.paragraph_view(&store, para).expect("paragraph view");
    assert_eq!(paragraph_text_str(&view), "a");
    let runs = paragraph_runs(&view);
    assert_eq!(runs.len(), 1);
    assert_eq!(nativeview_layout::run_font_family(&view, &runs[0]), "Mono");
    assert_run_partition_invariant(&store, &paras);
}

#[test]
fn link_with_text_content_under_core_realization_order_establishes_paragraph() {
    let mut store = NodeStore::new();
    store.set_realization_order(nativeview_tables::tables::core_realization_order());
    let mut changes = ChangeSet::default();

    #[derive(nativeview_store::NvTable)]
    #[nv_table(
        name = "test.no_inline_replaced_host",
        storage = "sparse",
        flags = "publish | no_inline_context"
    )]
    #[allow(dead_code)]
    struct ReplacedHost {
        #[effect(paint)]
        pub tag: u32,
    }

    let (link_text_box, link_child, replaced_box) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let ti = tx.create();
        tx.set_children(NodeId::ROOT, &[a, ti]);
        tx.set_children(a, &[b]);
        tx.edit::<Accessibility>(a).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(a).cursor(CursorKind::Pointer).focusable(true);
        tx.edit::<TextContent>(a).text("Read ");
        tx.edit::<Typography>(b).font_weight(700);
        tx.edit::<TextContent>(b).text("docs");
        tx.edit::<ReplacedHost>(ti).tag(1);
        tx.edit::<TextContent>(ti).text("should-not-inline");
        tx.commit_into(&mut changes);
        (a, b, ti)
    };

    assert!(store.is_inline_context_root(link_text_box));
    assert!(store.is_inline(link_child));
    assert!(
        !store.is_inline_context_root(replaced_box),
        "NO_INLINE_CONTEXT host table must remain excluded from inline context"
    );

    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    taffy.compute_layout(
        &store,
        NodeId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );
    let r = taffy.layout_of(link_text_box).expect("link+text rect");
    assert!(r.width > 30.0 && r.height > 10.0, "got {r:?}");
    assert!(taffy.layout_of(link_child).is_none());
    assert_eq!(
        taffy.paragraphs().paragraph_text_str(&store, link_text_box),
        Some("Read docs")
    );
}

#[test]
fn detaching_parent_text_content_promotes_child_paragraph_and_transitions_deep_grandchild_to_box() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut paras = ParagraphStore::new();

    // Case A: `P(TextContent) -> C(TextContent) -> G(TextContent)`
    // Case B: `P2(TextContent) -> W(plain wrapper) -> G2(box)`
    let (p, c, g, p2, w, g2) = {
        let mut tx = store.tx();
        let p = tx.create();
        let c = tx.create();
        let g = tx.create();
        let p2 = tx.create();
        let w = tx.create();
        let g2 = tx.create();
        tx.set_children(NodeId::ROOT, &[p, p2]);
        tx.set_children(p, &[c]);
        tx.set_children(c, &[g]);
        tx.edit::<TextContent>(p).text("Outer ");
        tx.edit::<TextContent>(c).text("Inner ");
        tx.edit::<TextContent>(g).text("Leaf");

        tx.set_children(p2, &[w]);
        tx.set_children(w, &[g2]);
        tx.edit::<TextContent>(p2).text("Host ");
        tx.edit::<TextContent>(g2).text("BoxChild");
        tx.commit_into(&mut changes);
        (p, c, g, p2, w, g2)
    };
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
    assert!(paras.paragraph_of(p).is_some());
    assert!(paras.paragraph_of(c).is_none());
    assert!(paras.paragraph_of(p2).is_some());
    assert!(paras.paragraph_of(g2).is_none());
    assert_eq!(paras.owner_paragraph(c), Some(p));
    assert_eq!(paras.owner_paragraph(g), Some(p));
    assert_eq!(paras.owner_paragraph(g2), Some(p2));

    // Detach `TextContent` from `p` and `p2` WITHOUT touching `ROOT` direction/children.
    {
        let mut tx = store.tx();
        tx.detach::<TextContent>(p);
        tx.detach::<TextContent>(p2);
        tx.commit_into(&mut changes);
    }
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);

    assert!(!store.is_inline_context_root(p));
    assert!(!store.is_inline(c));
    assert!(store.is_inline_context_root(c));
    assert!(store.is_inline(g));
    assert!(paras.paragraph_of(p).is_none());
    assert!(
        paras.paragraph_of(c).is_some(),
        "promoted child paragraph C must be compiled when P detaches TextContent"
    );
    assert_eq!(
        paras.paragraph_text_str(&store, c),
        Some("Inner Leaf")
    );
    assert_eq!(paras.owner_paragraph(g), Some(c));
    assert!(
        paras.inline_to_box_transitions().contains(&c),
        "promoted paragraph root C must appear in inline_to_box_transitions"
    );

    assert!(!store.is_inline(w));
    assert!(!store.is_inline(g2));
    assert!(store.is_inline_context_root(g2));
    assert!(
        paras.inline_to_box_transitions().contains(&w),
        "direct child W must transition inline -> box"
    );
    assert!(
        paras.inline_to_box_transitions().contains(&g2),
        "grandchild G2 must NOT remain stuck as was_inline=true"
    );
    assert!(
        paras.paragraph_of(g2).is_some(),
        "promoted grandchild G2 must be compiled as its own paragraph"
    );
    assert_eq!(paras.paragraph_text_str(&store, g2), Some("BoxChild"));
    assert_run_partition_invariant(&store, &paras);
}

#[test]
fn text_transform_compiles_single_and_multi_run_paragraphs() {
    use nativeview_tables::tables::{TextTransform, Typography};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (single, multi, child) = {
        let mut tx = store.tx();
        let single = tx.create();
        tx.edit::<TextContent>(single).text("hello straße");
        tx.edit::<Typography>(single).text_transform(TextTransform::Uppercase);

        let multi = tx.create();
        tx.edit::<TextContent>(multi).text("hello ");
        tx.edit::<Typography>(multi).text_transform(TextTransform::Capitalize);
        let child = tx.create();
        tx.edit::<TextContent>(child).text("WORLD");
        tx.edit::<Typography>(child).text_transform(TextTransform::Lowercase);
        tx.set_children(multi, &[child]);
        tx.set_children(NodeId::ROOT, &[single, multi]);
        tx.commit_into(&mut changes);
        (single, multi, child)
    };

    let mut paras = ParagraphStore::new();
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);

    assert_eq!(paras.paragraph_text_str(&store, single), Some("HELLO STRASSE"));
    assert_eq!(paras.paragraph_text_str(&store, multi), Some("Hello world"));
    // Underlying TextContent remains untouched (CSS rendering-only transform).
    assert_eq!(store.row::<TextContent>(single).text(), "hello straße");
    assert_eq!(store.row::<TextContent>(child).text(), "WORLD");
    assert_run_partition_invariant(&store, &paras);

    // Reverting to `TextTransform::None` restores zero-copy original text.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(single).text_transform(TextTransform::None);
        tx.commit_into(&mut changes);
    }
    paras.sync_changes(&store, &changes, InheritedText::default(), None, false);
    assert_eq!(paras.paragraph_text_str(&store, single), Some("hello straße"));
}
