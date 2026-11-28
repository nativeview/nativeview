//! Yoga multi-run paragraph tests (`[INV:inline-zero-boxes]`): verifies inline children allocate
//! zero `YGNodeRef`s / zero `LayoutRect`s while the owning paragraph root measures concatenated
//! multi-run text and updates accurately on inline edits.

use nve_engine::Viewport;
use nve_layout::StoreLayoutEngine;
use nve_layout_yoga::YogaLayoutEngine;
use nve_store::{ChangeSet, Length, NodeId, NodeStore};
use nve_tables::tables::{Layout, Link, TextContent, Typography};

#[test]
fn yoga_allocates_zero_boxes_for_inline_nodes_and_measures_multi_run_paragraphs() {
    if !YogaLayoutEngine::is_available() {
        assert!(YogaLayoutEngine::new().is_err());
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut yoga = YogaLayoutEngine::new().expect("yoga engine");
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
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[c0, c1, c2, c3]);
        tx.edit::<Layout>(p).max_width(Length::points(440.0));
        tx.edit::<Typography>(p).font_size(16.0);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(c0).text("Hello ");
        tx.edit::<Typography>(c1).font_weight(700);
        tx.edit::<TextContent>(c1).text("bold ");
        tx.edit::<Link>(c2).href("/docs");
        tx.edit::<TextContent>(c2).text("link ");
        tx.edit::<TextContent>(c3).text("1");
        tx.commit_into(&mut changes);
        (p, c0, c1, c2, c3)
    };

    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    let r0 = yoga.layout_of(para).expect("paragraph root gets a Yoga box");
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
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    let r1 = yoga.layout_of(para).expect("updated paragraph rect");
    assert!(
        r1.width > r0.width + 40.0,
        "paragraph width must grow after inline counter expands: before={r0:?}, after={r1:?}"
    );
    assert!(yoga.layout_of(counter).is_none());
}

#[test]
fn yoga_attaches_measure_on_late_text_content_and_syncs_inline_to_box_and_direction() {
    if !YogaLayoutEngine::is_available() {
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
            .direction(nve_tables::tables::Direction::Rtl);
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
    assert_eq!(span.base_direction, nve_abi::NVE_BASE_DIR_RTL);
}
