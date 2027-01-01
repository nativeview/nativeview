//! [`AnchorPlacement::Stack`]: notes level with their anchors that push each other down.

use super::*;

/// A text of blocks that are 100 high, and a column beside it with notes of `(anchor, height, offset)`.
fn margin(notes: &[(&str, f32, f32)]) -> (NodeStore, ChangeSet, Vec<NodeId>) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row);
    let (text, column) = (tx.create(), tx.create());
    tx.edit::<Layout>(text).width(Length::points(200.0));
    tx.edit::<Layout>(column).width(Length::points(100.0));
    let blocks: Vec<NodeId> = (0..5)
        .map(|i| {
            let block = tx.create();
            tx.edit::<Layout>(block).height(Length::points(100.0)).flex_shrink(0.0);
            tx.edit::<Responsive>(block).anchor_name(&format!("b{i}"));
            block
        })
        .collect();
    let notes: Vec<NodeId> = notes
        .iter()
        .map(|&(anchor, height, offset)| {
            let note = tx.create();
            tx.edit::<Layout>(note).position(Position::Absolute).width(Length::points(100.0)).height(Length::points(height));
            tx.edit::<Responsive>(note)
                .anchor_target(anchor)
                .anchor_placement(AnchorPlacement::Stack)
                .anchor_offset_px(offset);
            note
        })
        .collect();
    tx.set_children(text, &blocks);
    tx.set_children(column, &notes);
    tx.set_children(NodeId::ROOT, &[text, column]);
    tx.commit_into(&mut changes);
    (store, changes, notes)
}

fn places((store, changes, notes): &(NodeStore, ChangeSet, Vec<NodeId>)) -> Vec<(f32, f32)> {
    let mut layout = TaffyStoreLayout::new();
    layout.sync_changes(store, changes);
    assert!(layout.compute_layout(store, NodeId::ROOT, VP));
    notes.iter().map(|&id| layout.layout_of(id).map(|r| (r.x, r.y)).expect("laid out")).collect()
}

#[test]
fn notes_stand_level_with_their_anchors_and_push_each_other_down() {
    let margin = margin(&[("b0", 30.0, 0.0), ("b1", 150.0, 0.0), ("b2", 20.0, 0.0), ("b4", 20.0, 0.0)]);
    assert_eq!(places(&margin), [(200.0, 0.0), (200.0, 100.0), (200.0, 250.0), (200.0, 400.0)]);
}

#[test]
fn an_offset_moves_a_note_to_words_inside_its_block() {
    let margin = margin(&[("b1", 30.0, 45.0), ("b1", 30.0, 60.0)]);
    assert_eq!(places(&margin), [(200.0, 145.0), (200.0, 175.0)]);
}

#[test]
fn a_note_without_an_anchor_stands_below_the_one_before_it_and_the_first_one_at_the_top() {
    let margin = margin(&[("gone", 30.0, 0.0), ("b1", 30.0, 0.0), ("gone", 30.0, 0.0)]);
    assert_eq!(places(&margin), [(200.0, 0.0), (200.0, 100.0), (200.0, 130.0)]);
}

/// The same with the engine and with what the scene adds afterwards.
#[test]
fn a_note_whose_anchor_is_hidden_counts_as_one_without_an_anchor() {
    for (hidden, want) in [(1, [0.0, 150.0, 300.0]), (0, [0.0, 150.0, 300.0]), (2, [0.0, 150.0, 300.0])] {
        let (mut store, mut changes, notes) = margin(&[("b0", 150.0, 0.0), ("b1", 150.0, 0.0), ("b2", 20.0, 0.0)]);
        let block = store.children(store.children(NodeId::ROOT)[0])[hidden];
        let mut scene = LaidOutScene::default();
        scene.set_viewport(VP);
        scene.commit_frame(&store, &changes);
        let mut tx = store.tx();
        tx.edit::<Layout>(block).display(Display::None);
        tx.commit_into(&mut changes);
        scene.commit_frame(&store, &changes);
        let got: Vec<f32> = notes.iter().map(|&id| scene.layout_of(id).expect("laid out").y).collect();
        assert_eq!(got, want, "block {hidden} is hidden");
    }
}

#[test]
fn a_stack_of_a_hundred_is_deeper_than_a_chain_of_anchors_may_be() {
    let margin = margin(&vec![("b0", 10.0, 0.0); 100]);
    let want: Vec<_> = (0..100).map(|i| (200.0, i as f32 * 10.0)).collect();
    assert_eq!(places(&margin), want);
}

/// Any absolute node costs some allocations when its parent is laid out. A stack adds nothing to that.
#[test]
fn a_warm_stack_allocates_no_more_than_nodes_that_are_just_absolute() {
    assert_counts_only_this_thread();
    let warm = |placement: AnchorPlacement, anchors: [&str; 4]| {
        let (mut store, mut changes, notes) = margin(&anchors.map(|anchor| (anchor, 30.0, 0.0)));
        let mut layout = TaffyStoreLayout::new();
        let mut tx = store.tx();
        for &note in &notes {
            tx.edit::<Responsive>(note).anchor_placement(placement);
        }
        tx.commit_into(&mut ChangeSet::default());
        layout.sync_changes(&store, &changes);
        assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
        let block = store.children(store.children(NodeId::ROOT)[0])[0];
        let mut last = 0;
        for height in [40.0, 150.0, 20.0, 160.0] {
            let mut tx = store.tx();
            tx.edit::<Layout>(block).height(Length::points(height));
            tx.commit_into(&mut changes);
            last = count_allocs(|| {
                layout.sync_changes(&store, &changes);
                assert!(layout.compute_layout(&store, NodeId::ROOT, VP));
            })
            .1;
        }
        (last, layout.layout_of(notes[3]).unwrap().y)
    };
    let (absolute, _) = warm(AnchorPlacement::Inset, [""; 4]);
    assert_eq!(warm(AnchorPlacement::Stack, ["b0", "b1", "b1", "gone"]), (absolute, 220.0));
}
