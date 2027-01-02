//! What a panel keeps while the layout around it changes, and that a steady state allocates nothing.

use std::hint::black_box;

use nativeview_test_support::count_allocs;
use nativeview_view::scroll_to;

use super::*;

#[test]
fn a_panel_keeps_its_node_its_scroll_position_and_its_state_through_every_change() {
    let mut d = Dock::new(two());
    let nodes = ["a", "b", "c"].map(|panel| (panel, d.h.find(&format!("body-{panel}"))));
    for (at, (panel, node)) in nodes.into_iter().enumerate() {
        let draft = d.drafts.borrow()[panel];
        d.run(|_| draft.set(at as u32 + 7));
        let mut tx = d.h.surface.store_mut().tx();
        scroll_to(&mut tx, node, Some(0.0), Some(100.0 + at as f32));
        let mut changes = nativeview_store::ChangeSet::default();
        tx.commit_into(&mut changes);
        d.h.render();
    }
    let layer: Vec<NodeId> =
        ["d-panel-1-0", "d-panel-2-0", "d-panel-2-1"].map(|tid| d.h.find(tid)).to_vec();
    let order = |d: &Dock| {
        let siblings = d.h.children_of(d.h.surface.store().parent(layer[0]).expect("parent"));
        siblings.into_iter().filter(|node| layer.contains(node)).collect::<Vec<_>>()
    };

    type Step = (&'static str, fn(DockHandle<String>) -> bool);
    let steps: [Step; 16] = [
        ("split", |dock| dock.add_panel(DockGroupId(2), panel("e"), DockZone::Beside(Side::Right)).is_some()),
        ("add a tab", |dock| dock.add_panel(DockGroupId(1), panel("f"), DockZone::Center).is_some()),
        ("move beside", |dock| dock.move_panel(&id("b"), DockGroupId(1), DockZone::Beside(Side::Bottom))),
        ("move into tabs", |dock| dock.move_panel(&id("b"), DockGroupId(2), DockZone::Center)),
        ("switch", |dock| dock.activate_panel(&id("c"))),
        ("switch back", |dock| dock.activate_panel(&id("b"))),
        ("reorder", |dock| dock.reorder_tab(DockGroupId(2), 0, 1)),
        ("resize", |dock| dock.set_split_ratio(DockSplitId(1), 0.3)),
        ("fold", |dock| dock.collapse_group(DockGroupId(2))),
        ("fold the other", |dock| dock.collapse_group(DockGroupId(1))),
        ("open", |dock| dock.uncollapse_group(DockGroupId(2))),
        ("maximize", |dock| dock.toggle_maximize(DockGroupId(1))),
        ("restore", |dock| dock.toggle_maximize(DockGroupId(1))),
        ("close", |dock| dock.close_panel(&id("e"))),
        ("close a tab", |dock| dock.close_panel(&id("f"))),
        ("load", |dock| {
            let bytes = dock.encode_binary().expect("encode");
            dock.replace_layout(DockTreeState::decode_binary(&bytes).expect("decode"));
            true
        }),
    ];
    for (name, step) in steps {
        assert!(d.run(step), "{name}");
        for (at, (panel, node)) in nodes.into_iter().enumerate() {
            let tid = format!("body-{panel}");
            assert_eq!(d.h.find(&tid), node, "{name}: {panel} has another node");
            assert_eq!(d.mounts.borrow()[panel], 1, "{name}: {panel} was mounted again");
            assert_eq!(d.scroll_of(&tid), Some(100.0 + at as f32), "{name}: {panel} lost its place");
            let draft = d.drafts.borrow()[panel];
            assert_eq!(d.run(|_| draft.get()), at as u32 + 7, "{name}: {panel} lost its state");
        }
        // On the web, a node that moves among its siblings starts from the top.
        assert_eq!(order(&d), layer, "{name}");
    }
}

/// A browser moves the scroll position back after lines broke anew, but only in a box that is laid out.
#[test]
fn a_hidden_panel_stays_laid_out_where_it_was() {
    let mut d = Dock::new(two());
    let seen = d.rect("d-panel-2-0").expect("the panel in front");
    assert_eq!(d.laid_out_rect("d-panel-2-1"), None, "nobody has seen this one yet");
    type Step = (&'static str, fn(DockHandle<String>) -> bool);
    let steps: [Step; 3] = [
        ("fold", |dock| dock.collapse_group(DockGroupId(2))),
        ("maximize the other", |dock| {
            dock.uncollapse_group(DockGroupId(2)) && dock.toggle_maximize(DockGroupId(1))
        }),
        ("switch the tab", |dock| dock.toggle_maximize(DockGroupId(1)) && dock.activate_panel(&id("c"))),
    ];
    for (name, step) in steps {
        assert!(d.run(step), "{name}");
        assert_eq!(d.rect("d-panel-2-0"), None, "{name}: it is still seen");
        assert_eq!(d.laid_out_rect("d-panel-2-0"), Some(seen), "{name}");
    }
    assert!(d.run(|dock| dock.activate_panel(&id("b"))));
    assert_eq!(d.rect("d-panel-2-0"), Some(seen));
}

#[test]
fn a_steady_state_allocates_nothing() {
    let (_, probe) = count_allocs(|| black_box(Box::new(77_u64)));
    assert!(probe >= 1, "the counter counts");

    let mut tree = split(LEFT, 0.5, split(DOWN, 0.5, group(&["a"]), group(&["b", "c"])), group(&["e"]));
    let viewport = DockViewport { width: WIDTH, height: HEIGHT, divider: 6.0, header: 32.0, spine: SPINE };
    let mut geometry = DockLayoutGeometry::of(&tree, viewport);
    let (_, allocs) = count_allocs(|| {
        for i in 0..1_000_u32 {
            black_box(tree.set_split_ratio(DockSplitId(1), if i % 2 == 0 { 0.4 } else { 0.6 }));
            black_box(tree.select_tab(DockGroupId(2), i as usize & 1));
            geometry.solve(&tree);
            black_box(geometry.hit_test((i % 1006) as f32, (i * 7 % 606) as f32));
        }
    });
    assert_eq!(allocs, 0, "resize, tab switch and hit test on the tree");
}
