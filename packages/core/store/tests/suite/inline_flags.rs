//! `INLINE` row flags follow `INLINE_CONTEXT` / `NO_INLINE_CONTEXT` / `OUT_OF_FLOW` table edits on
//! existing parents without any child-list edit.

use nativeview_store::{ChangeSet, NodeId, NodeStore};

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.inline_flags.text", storage = "sparse", flags = "publish | inline_context")]
#[allow(dead_code)]
struct Text {
    #[effect(layout)]
    pub tag: u32,
}

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.inline_flags.replaced", storage = "sparse", flags = "publish | no_inline_context")]
#[allow(dead_code)]
struct Replaced {
    #[effect(layout)]
    pub tag: u32,
}

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.inline_flags.floating", storage = "sparse", flags = "publish | out_of_flow")]
#[allow(dead_code)]
struct Floating {
    #[effect(layout)]
    pub tag: u32,
}

#[derive(nativeview_store::NvTable)]
#[nv_table(name = "test.inline_flags.plain", storage = "sparse", flags = "publish")]
#[allow(dead_code)]
struct Plain {
    #[effect(layout)]
    pub tag: u32,
}

/// `(floating, floating_child, text, text_child)` INLINE bits.
fn bits(store: &NodeStore, ids: [NodeId; 4]) -> [bool; 4] {
    ids.map(|id| store.is_inline(id))
}

#[test]
fn context_toggle_on_parent_with_out_of_flow_first_child_updates_every_sibling() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (p, ids) = {
        let mut tx = store.tx();
        let [p, floating, floating_child, text, text_child] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        // The `OUT_OF_FLOW` child comes FIRST, so it never reflects what in-flow siblings want.
        tx.set_children(p, &[floating, text]);
        tx.set_children(floating, &[floating_child]);
        tx.set_children(text, &[text_child]);
        tx.edit::<Floating>(floating).tag(1);
        tx.commit_into(&mut changes);
        (p, [floating, floating_child, text, text_child])
    };
    assert_eq!(bits(&store, ids), [false; 4], "no paragraph root yet");

    let mut step = |store: &mut NodeStore, edit: &dyn Fn(&mut nativeview_store::Transaction<'_>)| {
        let mut tx = store.tx();
        edit(&mut tx);
        tx.commit_into(&mut changes);
    };

    // Attaching `INLINE_CONTEXT` on the parent inlines every in-flow child and its subtree.
    step(&mut store, &|tx| {
        tx.edit::<Text>(p).tag(2);
    });
    assert!(store.is_inline_context_root(p));
    assert_eq!(bits(&store, ids), [false, false, true, true]);

    // `NO_INLINE_CONTEXT` suppresses the context: every sibling leaves it again.
    step(&mut store, &|tx| {
        tx.edit::<Replaced>(p).tag(1);
    });
    assert!(!store.is_inline_context_root(p));
    assert_eq!(bits(&store, ids), [false; 4]);

    // Removing the suppression restores it deterministically.
    step(&mut store, &|tx| {
        tx.detach::<Replaced>(p);
    });
    assert_eq!(bits(&store, ids), [false, false, true, true]);

    // Detaching the floating table makes the former out-of-flow subtree inline runs too.
    step(&mut store, &|tx| {
        tx.detach::<Floating>(ids[0]);
    });
    assert_eq!(bits(&store, ids), [true; 4]);
    step(&mut store, &|tx| {
        tx.edit::<Floating>(ids[0]).tag(2);
    });
    assert_eq!(bits(&store, ids), [false, false, true, true]);

    // Detaching `INLINE_CONTEXT` clears every sibling, not only the first child.
    step(&mut store, &|tx| {
        tx.detach::<Text>(p);
    });
    assert_eq!(bits(&store, ids), [false; 4]);
}

#[test]
fn box_children_cross_inline_runs_to_out_of_flow_roots() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let [p, run, nested, card, card_child, tail_card, box_parent, box_child] =
        [(); 8].map(|_| tx.create());
    tx.set_children(NodeId::ROOT, &[p, box_parent]);
    tx.set_children(p, &[run, tail_card]);
    tx.set_children(run, &[nested]);
    tx.set_children(nested, &[card]);
    tx.set_children(card, &[card_child]);
    tx.set_children(box_parent, &[box_child]);
    tx.edit::<Text>(p).tag(1);
    tx.edit::<Floating>(card).tag(1);
    tx.edit::<Floating>(tail_card).tag(1);
    tx.commit_into(&mut changes);

    let collect = |id: NodeId| {
        let mut out = Vec::new();
        store.for_each_box_child_rev(id, |c| out.push(c));
        out
    };
    assert_eq!(collect(p), [tail_card, card], "reverse document order through nested runs");
    assert_eq!(collect(run), [card], "an inline run yields the out-of-flow roots inside it");
    assert_eq!(collect(card), [card_child], "an out-of-flow root's children are boxes");
    assert_eq!(collect(box_parent), [box_child]);
    assert_eq!(collect(NodeId::ROOT), [box_parent, p]);
    for id in [p, run, nested, card, box_parent, NodeId::ROOT] {
        assert!(store.has_box_child(id), "{id:?} yields box children");
    }
    for id in [card_child, box_child, tail_card] {
        assert!(!store.has_box_child(id), "{id:?} is a leaf");
    }
    // Child-list edits: boxes always reshape boxes; runs and paragraph roots only while they
    // hold out-of-flow roots.
    for id in [p, run, nested, card, card_child, box_parent] {
        assert!(store.child_edit_reaches_boxes(id), "{id:?}");
    }
    assert!(store.inherits_into_boxes(run) && store.inherits_into_boxes(card_child));
    {
        let mut tx = store.tx();
        tx.set_children(nested, &[]);
        tx.set_children(box_parent, &[box_child, card]);
        tx.commit_into(&mut changes);
    }
    for id in [run, nested] {
        assert!(!store.has_box_child(id), "{id:?} lost its card");
        assert!(!store.child_edit_reaches_boxes(id), "{id:?} edits stay paragraph-local");
        assert!(!store.inherits_into_boxes(id));
    }
    assert!(store.child_edit_reaches_boxes(p), "p still holds `tail_card`");
    let mut moved = Vec::new();
    store.for_each_box_child_rev(box_parent, |c| moved.push(c));
    assert_eq!(moved, [card, box_child]);
}

/// Touching a context parent through tables unrelated to inline contexts never rewrites flags,
/// while attaching / detaching its `INLINE_CONTEXT` table without child edits still reaches every
/// child.
#[test]
fn context_table_toggle_without_child_edit_reaches_every_child() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let [p, a, b, card] = {
        let mut tx = store.tx();
        let ids = [(); 4].map(|_| tx.create());
        let [p, a, b, card] = ids;
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[card, a, b]);
        tx.edit::<Floating>(card).tag(1);
        tx.commit_into(&mut changes);
        ids
    };
    let inline = |s: &NodeStore| [a, b, card].map(|id| s.is_inline(id));
    assert_eq!(inline(&store), [false; 3]);
    let mut step = |store: &mut NodeStore, f: &dyn Fn(&mut nativeview_store::Transaction<'_>)| {
        let mut tx = store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
    };
    step(&mut store, &|tx| {
        tx.edit::<Text>(p).tag(1);
    });
    assert_eq!(inline(&store), [true, true, false]);
    step(&mut store, &|tx| {
        tx.edit::<Plain>(p).tag(2);
    });
    assert_eq!(inline(&store), [true, true, false], "unrelated tables leave flags alone");
    step(&mut store, &|tx| {
        tx.edit::<Replaced>(p).tag(1);
    });
    assert_eq!(inline(&store), [false; 3], "a replaced host suppresses the context");
    step(&mut store, &|tx| {
        tx.detach::<Plain>(p);
        tx.detach::<Replaced>(p);
    });
    assert_eq!(inline(&store), [true, true, false]);
    step(&mut store, &|tx| {
        tx.detach::<Text>(p);
    });
    assert_eq!(inline(&store), [false; 3]);
}
