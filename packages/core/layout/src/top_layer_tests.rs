use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::tables::{
    Display, InputKind, Layout, Overlay, OverlayFlags, OverlayLayer, TextInput, TopLayerState,
};

use super::TopLayerIndex;

fn open(tx: &mut nve_store::Transaction<'_>, id: NodeId, layer: OverlayLayer) {
    tx.edit::<Overlay>(id)
        .layer(layer)
        .options(OverlayFlags::OPEN);
}

fn commit(store: &mut NodeStore, f: impl FnOnce(&mut nve_store::Transaction<'_>)) -> ChangeSet {
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    f(&mut tx);
    tx.commit_into(&mut changes);
    changes
}

/// `root > [a > [ov_a > [nested]], b > [ov_b], closed > [inside]]`.
struct Tree {
    store: NodeStore,
    index: TopLayerIndex,
    a: NodeId,
    b: NodeId,
    ov_a: NodeId,
    nested: NodeId,
    ov_b: NodeId,
    closed: NodeId,
    inside: NodeId,
}

fn tree() -> Tree {
    let mut store = NodeStore::new();
    let mut ids = [NodeId::NULL; 7];
    let changes = commit(&mut store, |tx| {
        ids = [(); 7].map(|_| tx.create());
        let [a, b, ov_a, nested, ov_b, closed, inside] = ids;
        tx.set_children(NodeId::ROOT, &[a, b, closed]);
        tx.set_children(a, &[ov_a]);
        tx.set_children(ov_a, &[nested]);
        tx.set_children(b, &[ov_b]);
        tx.set_children(closed, &[inside]);
        open(tx, ov_a, OverlayLayer::Popover);
        open(tx, nested, OverlayLayer::Modal);
        open(tx, ov_b, OverlayLayer::Tooltip);
        tx.edit::<Overlay>(closed).layer(OverlayLayer::Menu);
        open(tx, inside, OverlayLayer::Popover);
    });
    let [a, b, ov_a, nested, ov_b, closed, inside] = ids;
    let mut index = TopLayerIndex::new();
    assert!(index.sync(&store, &changes));
    Tree {
        store,
        index,
        a,
        b,
        ov_a,
        nested,
        ov_b,
        closed,
        inside,
    }
}

#[test]
fn hoists_open_roots_in_document_order_and_hides_closed_subtrees() {
    let t = tree();
    assert_eq!(t.index.hoisted(), &[t.ov_a, t.nested, t.ov_b]);
    assert_eq!(t.index.state(t.closed), TopLayerState::Hidden);
    assert_eq!(
        t.index.state(t.inside),
        TopLayerState::None,
        "open under a closed overlay"
    );
    assert_eq!(t.index.state(t.a), TopLayerState::None);
    assert_eq!(t.index.topmost_modal(), Some(t.nested));
    assert_eq!(t.index.states()[t.ov_b.index()] as u8, 1);
}

#[test]
fn modal_inertness_spares_the_modal_subtree_and_overlays_painted_above_it() {
    let t = tree();
    let s = &t.store;
    assert!(
        t.index.is_inert_under_modal(s, t.a),
        "background under the modal"
    );
    assert!(
        t.index.is_inert_under_modal(s, t.ov_a),
        "overlay painted below the modal"
    );
    assert!(!t.index.is_inert_under_modal(s, t.nested));
    assert!(
        !t.index.is_inert_under_modal(s, t.ov_b),
        "tooltip painted above the modal"
    );
    assert!(
        t.index.is_inert_under_modal(s, t.b),
        "DOM parent of the tooltip is background"
    );
}

#[test]
fn unrelated_display_toggle_skips_recompute_but_ancestor_toggle_unhoists() {
    let mut t = tree();
    let before = t.index.recompute_count();
    let gen_before = t.index.generation();
    let (sibling, changes) = {
        let mut sib = NodeId::NULL;
        let c = commit(&mut t.store, |tx| {
            sib = tx.create();
            tx.set_children(t.b, &[t.ov_b, sib]);
        });
        (sib, c)
    };
    // `b` gained a child: `b` is an ancestor of `ov_b`, so this recomputes (set unchanged).
    assert!(!t.index.sync(&t.store, &changes));
    assert_eq!(t.index.generation(), gen_before);
    let after_struct = t.index.recompute_count();
    assert_eq!(after_struct, before + 1);

    let changes = commit(&mut t.store, |tx| {
        tx.edit::<Layout>(sibling).display(Display::None);
    });
    assert!(!t.index.sync(&t.store, &changes));
    assert_eq!(
        t.index.recompute_count(),
        after_struct,
        "leaf toggle must not recompute"
    );

    let changes = commit(&mut t.store, |tx| {
        tx.edit::<Layout>(t.a).display(Display::None);
    });
    assert!(t.index.sync(&t.store, &changes));
    assert_eq!(t.index.hoisted(), &[t.ov_b]);
    assert_eq!(t.index.topmost_modal(), None);
    assert!(t.index.transitions().contains(&t.ov_a));
    assert!(t.index.transitions().contains(&t.nested));
}

#[test]
fn display_contents_hidden_input_and_paragraph_ancestors_never_hoist() {
    let mut t = tree();
    let changes = commit(&mut t.store, |tx| {
        tx.edit::<Layout>(t.ov_b).display(Display::Contents);
        tx.edit::<TextInput>(t.a).input_kind(InputKind::Hidden);
    });
    assert!(t.index.sync(&t.store, &changes));
    assert!(t.index.hoisted().is_empty());
    assert!(
        !t.index.is_inert_under_modal(&t.store, t.a),
        "no modal hoisted"
    );
}

#[test]
fn removal_and_reopen_round_trip_restores_the_set_and_generations() {
    let mut t = tree();
    let changes = commit(&mut t.store, |tx| tx.remove(t.b));
    assert!(t.index.sync(&t.store, &changes));
    assert_eq!(t.index.hoisted(), &[t.ov_a, t.nested]);
    assert_eq!(t.index.state(t.ov_b), TopLayerState::None);

    let changes = commit(&mut t.store, |tx| {
        tx.edit::<Overlay>(t.closed).options(OverlayFlags::OPEN);
    });
    assert!(t.index.sync(&t.store, &changes));
    assert_eq!(t.index.hoisted(), &[t.ov_a, t.nested, t.closed, t.inside]);
    let states_gen = t.index.states_generation();
    assert!(!t.index.sync(&t.store, &ChangeSet::default()));
    assert_eq!(t.index.states_generation(), states_gen);
}

#[test]
fn subtree_root_scopes_hoisting_and_disconnected_overlays_stay_inline() {
    let mut t = tree();
    assert!(t.index.refresh(&t.store, t.a));
    assert_eq!(
        t.index.hoisted(),
        &[t.ov_a, t.nested],
        "only overlays under the root `a`"
    );
    assert!(t.index.refresh(&t.store, t.ov_a));
    assert_eq!(
        t.index.hoisted(),
        &[t.nested],
        "the root itself never hoists"
    );
    let mut orphan = NodeId::NULL;
    let changes = commit(&mut t.store, |tx| {
        orphan = tx.create();
        open(tx, orphan, OverlayLayer::Modal);
    });
    assert!(t.index.refresh(&t.store, NodeId::ROOT));
    assert!(!t.index.sync(&t.store, &changes));
    assert_eq!(t.index.state(orphan), TopLayerState::None);
}
