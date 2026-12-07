//! Yoga multi-run paragraph tests (`[INV:inline-zero-boxes]`): verifies inline children allocate
//! zero `YGNodeRef`s / zero `LayoutRect`s while the owning paragraph root measures concatenated
//! multi-run text and updates accurately on inline edits.

#[path = "support/require.rs"]
mod require_yoga;

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AlignItems, AriaRole, Layout, TextContent, Typography,
};
use require_yoga::require_yoga_or_skip;

#[test]
fn yoga_allocates_zero_boxes_for_inline_nodes_and_measures_multi_run_paragraphs() {
    if !require_yoga_or_skip() {
        assert!(YogaLayoutEngine::new().is_err());
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut yoga = YogaLayoutEngine::new().expect("yoga engine");
    let mut taffy = TaffyStoreLayout::new();
    let vp = Viewport {
        width: 480.0,
        height: 240.0,
        scale_factor: 1.0,
    };

    let (para, inline_prefix, inline_bold, inline_link, counter) = {
        let mut tx = store.tx();
        let p = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        let c3 = tx.create();
        // FlexStart prevents the default column cross-axis stretch from clamping `p` to 440px
        // before inline text growth is measured (parity with TaffyStoreLayout).
        tx.edit::<Layout>(NodeId::ROOT)
            .align_items(AlignItems::FlexStart);
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[c0, c1, c2, c3]);
        tx.edit::<Layout>(p).max_width(Length::points(440.0));
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(c0).text("Hello ");
        tx.edit::<Typography>(c1).font_weight(700);
        tx.edit::<TextContent>(c1).text("bold ");
        tx.edit::<Accessibility>(c2).role(Some(AriaRole::Link));
        tx.edit::<TextContent>(c2).text("link ");
        tx.edit::<TextContent>(c3).text("1");
        tx.commit_into(&mut changes);
        (p, c0, c1, c2, c3)
    };

    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    let r0 = yoga.layout_of(para).expect("paragraph root gets a Yoga box");
    let t0 = taffy.layout_of(para).expect("paragraph root gets a Taffy box");
    assert!(
        (r0.width - t0.width).abs() <= 1.0 && (r0.height - t0.height).abs() <= 1.0,
        "initial multi-run paragraph must match Taffy: taffy={t0:?} yoga={r0:?}"
    );
    assert!(
        r0.width > 80.0 && r0.height > 12.0,
        "multi-run paragraph must measure concatenated runs, got {r0:?}"
    );
    for inline_id in [inline_prefix, inline_bold, inline_link, counter] {
        assert!(store.is_inline(inline_id));
        assert!(
            yoga.layout_of(inline_id).is_none(),
            "[INV:inline-zero-boxes] Yoga must not allocate a box for inline node {inline_id:?}"
        );
    }

    // Mutating an inline leaf widens the paragraph box on the next Yoga pass.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(counter)
            .text("12345678901234567890");
        tx.commit_into(&mut changes);
    }
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    let r1 = yoga.layout_of(para).expect("updated paragraph rect");
    let t1 = taffy.layout_of(para).expect("updated Taffy rect");
    assert!(
        (r1.width - t1.width).abs() <= 1.0 && (r1.height - t1.height).abs() <= 1.0,
        "grown multi-run paragraph must match Taffy: taffy={t1:?} yoga={r1:?}"
    );
    assert!(
        r1.width > r0.width + 40.0,
        "paragraph width must grow after inline counter expands: before={r0:?}, after={r1:?}"
    );
    assert!(yoga.layout_of(counter).is_none());
}

#[test]
fn yoga_attaches_measure_on_late_text_content_and_syncs_inline_to_box_and_direction() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut yoga = YogaLayoutEngine::new().expect("yoga engine");
    let vp = Viewport {
        width: 400.0,
        height: 240.0,
        scale_factor: 1.0,
    };

    // Frame 1: create an empty box node + a paragraph with an inline child.
    let (late_box, outer_para, promoted_box, promoted_child) = {
        let mut tx = store.tx();
        let lb = tx.create();
        let p = tx.create();
        let pb = tx.create();
        let pc = tx.create();
        tx.set_children(NodeId::ROOT, &[lb, p]);
        tx.set_children(p, &[pb]);
        tx.set_children(pb, &[pc]);
        tx.edit::<TextContent>(p).text("Start ");
        tx.edit::<Layout>(pc)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<TextContent>(pc).text("child");
        tx.commit_into(&mut changes);
        (lb, p, pb, pc)
    };
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.layout_of(promoted_box).is_none());
    assert!(yoga.layout_of(promoted_child).is_none());

    // Frame 2: attach `TextContent` to `late_box` (existing childless box -> paragraph).
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(late_box).text("Late attached text");
        tx.commit_into(&mut changes);
    }
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    let lr = yoga.layout_of(late_box).expect("late box rect");
    assert!(lr.width > 40.0 && lr.height > 10.0, "got {lr:?}");

    // Frame 3: detach `TextContent` from `outer_para` -> `promoted_box` + `promoted_child`
    // transition `inline -> box` and must attach cleanly into the Yoga hierarchy.
    {
        let mut tx = store.tx();
        tx.detach::<TextContent>(outer_para);
        tx.edit::<Layout>(NodeId::ROOT)
            .direction(nativeview_tables::tables::Direction::Rtl);
        tx.commit_into(&mut changes);
    }
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    let pr = yoga.layout_of(promoted_child).expect("boxified child rect");
    assert!((pr.width - 60.0).abs() < 0.5 && (pr.height - 24.0).abs() < 0.5, "got {pr:?}");
    let span = yoga
        .paragraphs()
        .and_then(|p| p.paragraph_of(late_box))
        .expect("late_box span");
    assert_eq!(span.base_direction, nativeview_abi::NV_BASE_DIR_RTL);
}

#[test]
fn yoga_detach_parent_text_content_without_root_direction_change_promotes_child_and_grandchild() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut yoga = YogaLayoutEngine::new().expect("yoga engine");
    let vp = Viewport {
        width: 400.0,
        height: 240.0,
        scale_factor: 1.0,
    };

    // Tree 1: `p(TextContent) -> c(TextContent) -> g(TextContent)`
    // Tree 2: `p2(TextContent) -> w(plain wrapper) -> g2(sized box)`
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
        tx.edit::<TextContent>(c).text("Promoted ");
        tx.edit::<TextContent>(g).text("Leaf");

        tx.set_children(p2, &[w]);
        tx.set_children(w, &[g2]);
        tx.edit::<TextContent>(p2).text("Host ");
        tx.edit::<Layout>(g2)
            .width(Length::points(72.0))
            .height(Length::points(28.0));
        tx.commit_into(&mut changes);
        (p, c, g, p2, w, g2)
    };
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.layout_of(c).is_none());
    assert!(yoga.layout_of(w).is_none());
    assert!(yoga.layout_of(g2).is_none());

    // Detach `TextContent` from `p` and `p2` WITHOUT mutating `ROOT` direction or children.
    {
        let mut tx = store.tx();
        tx.detach::<TextContent>(p);
        tx.detach::<TextContent>(p2);
        tx.commit_into(&mut changes);
    }
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    let cr = yoga.layout_of(c).expect("promoted child paragraph C must receive Yoga layout");
    assert!(cr.width > 30.0 && cr.height > 10.0, "got {cr:?}");
    assert!(yoga.layout_of(g).is_none(), "G stays inline under promoted paragraph C");
    assert_eq!(
        yoga.paragraphs().and_then(|ps| ps.paragraph_text_str(&store, c)),
        Some("Promoted Leaf")
    );
    let wr = yoga.layout_of(w).expect("direct wrapper W must receive Yoga layout");
    assert!(wr.width >= 72.0 && wr.height >= 28.0, "got {wr:?}");
    let g2r = yoga.layout_of(g2).expect("grandchild G2 must receive Yoga layout");
    assert!((g2r.width - 72.0).abs() < 0.5 && (g2r.height - 28.0).abs() < 0.5, "got {g2r:?}");
}
