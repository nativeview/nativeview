//! CSS Positioning Level 3 & CSS Transforms Level 1 containing-block parity between
//! `TaffyStoreLayout` and `YogaLayoutEngine`.

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, FlexDirection, Layout, Position, Transform};

use crate::require::require_yoga_or_skip;

#[test]
fn absolute_containing_block_parity_static_relative_sticky_listitem_and_transform() {
    if !require_yoga_or_skip() {
        return;
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (
        static_parent,
        abs_in_static,
        rel_parent,
        abs_in_rel,
        sticky_parent,
        abs_in_sticky,
        li_parent,
        abs_in_li,
        tf_parent,
        abs_in_tf,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(30.0))
            .padding_left(Length::points(40.0));

        // 1. Static parent (NOT a containing block): absolute child resolves against viewport root (0, 0).
        let static_parent = tx.create();
        tx.edit::<Layout>(static_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_static = tx.create();
        tx.edit::<Layout>(abs_in_static)
            .position(Position::Absolute)
            .inset_top(Length::points(5.0))
            .inset_left(Length::points(7.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(static_parent, &[abs_in_static]);

        // 2. Relative parent (IS a containing block): absolute child resolves against rel_parent.
        let rel_parent = tx.create();
        tx.edit::<Layout>(rel_parent)
            .position(Position::Relative)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_rel = tx.create();
        tx.edit::<Layout>(abs_in_rel)
            .position(Position::Absolute)
            .inset_top(Length::points(5.0))
            .inset_left(Length::points(7.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(rel_parent, &[abs_in_rel]);

        // 3. Sticky parent (IS a containing block, insets ignored in layout flow).
        let sticky_parent = tx.create();
        tx.edit::<Layout>(sticky_parent)
            .position(Position::Sticky)
            .inset_top(Length::points(12.0))
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_sticky = tx.create();
        tx.edit::<Layout>(abs_in_sticky)
            .position(Position::Absolute)
            .inset_top(Length::points(4.0))
            .inset_left(Length::points(6.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(sticky_parent, &[abs_in_sticky]);

        // 4. Static ListItem (IS a containing block for outside ::marker).
        let li_parent = tx.create();
        tx.edit::<Layout>(li_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Accessibility>(li_parent)
            .role(Some(AriaRole::ListItem));
        let abs_in_li = tx.create();
        tx.edit::<Layout>(abs_in_li)
            .position(Position::Absolute)
            .inset_top(Length::points(2.0))
            .inset_left(Length::points(3.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(li_parent, &[abs_in_li]);

        // 5. Static box with non-identity Transform (IS a containing block per CSS Transforms L1).
        let tf_parent = tx.create();
        tx.edit::<Layout>(tf_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Transform>(tf_parent).translate_x(4.0);
        let abs_in_tf = tx.create();
        tx.edit::<Layout>(abs_in_tf)
            .position(Position::Absolute)
            .inset_top(Length::points(6.0))
            .inset_left(Length::points(9.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(tf_parent, &[abs_in_tf]);

        tx.set_children(
            NodeId::ROOT,
            &[static_parent, rel_parent, sticky_parent, li_parent, tf_parent],
        );
        tx.commit_into(&mut changes);
        (
            static_parent,
            abs_in_static,
            rel_parent,
            abs_in_rel,
            sticky_parent,
            abs_in_sticky,
            li_parent,
            abs_in_li,
            tf_parent,
            abs_in_tf,
        )
    };

    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);

    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    for (label, id) in [
        ("static_parent", static_parent),
        ("abs_in_static", abs_in_static),
        ("rel_parent", rel_parent),
        ("abs_in_rel", abs_in_rel),
        ("sticky_parent", sticky_parent),
        ("abs_in_sticky", abs_in_sticky),
        ("li_parent", li_parent),
        ("abs_in_li", abs_in_li),
        ("tf_parent", tf_parent),
        ("abs_in_tf", abs_in_tf),
    ] {
        let tr = taffy.layout_of(id).expect("taffy rect");
        let yr = yoga.layout_of(id).expect("yoga rect");
        assert!(
            (tr.x - yr.x).abs() <= 0.5
                && (tr.y - yr.y).abs() <= 0.5
                && (tr.width - yr.width).abs() <= 0.5
                && (tr.height - yr.height).abs() <= 0.5,
            "{label} diverged: taffy={tr:?} yoga={yr:?}"
        );
    }

    assert_eq!(
        (
            yoga.layout_of(abs_in_static).unwrap().x,
            yoga.layout_of(abs_in_static).unwrap().y
        ),
        (7.0, 5.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_rel).unwrap().x,
            yoga.layout_of(abs_in_rel).unwrap().y
        ),
        (47.0, 75.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_sticky).unwrap().x,
            yoga.layout_of(abs_in_sticky).unwrap().y
        ),
        (46.0, 114.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_li).unwrap().x,
            yoga.layout_of(abs_in_li).unwrap().y
        ),
        (43.0, 152.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_tf).unwrap().x,
            yoga.layout_of(abs_in_tf).unwrap().y
        ),
        (49.0, 196.0)
    );

    // Updating a non-identity Transform to another non-identity Transform must NOT dirty Yoga layout.
    let mut anim_delta = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(tf_parent).translate_x(12.0);
        tx.commit_into(&mut anim_delta);
    }
    yoga.sync_changes(&store, &anim_delta);
    assert!(
        !yoga.compute_layout(&store, NodeId::ROOT, vp),
        "non-identity -> non-identity Transform update must not dirty Yoga layout"
    );

    // Detaching the Transform drops the containing block and reflows abs_in_tf back to root.
    let mut detach_delta = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<Transform>(tf_parent);
        tx.commit_into(&mut detach_delta);
    }
    taffy.sync_changes(&store, &detach_delta);
    yoga.sync_changes(&store, &detach_delta);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    let tr_after = taffy.layout_of(abs_in_tf).unwrap();
    let yr_after = yoga.layout_of(abs_in_tf).unwrap();
    assert_eq!((tr_after.x, tr_after.y), (9.0, 6.0));
    assert_eq!((yr_after.x, yr_after.y), (9.0, 6.0));
}
