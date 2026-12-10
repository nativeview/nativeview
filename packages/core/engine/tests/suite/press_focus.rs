use nativeview_abi::NodeId;
use nativeview_engine::press_focus_target;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::semantics::StaticSemanticOracle;
use nativeview_tables::tables::{register_core_tables, Interaction};

/// `root -> editor`, `root -> toolbar -> [keeper_button -> label, plain_button -> label]`,
/// `root -> keeper_panel -> inner_input`.
struct Tree {
    store: NodeStore,
    editor: NodeId,
    toolbar: NodeId,
    keeper_button: NodeId,
    keeper_label: NodeId,
    plain_button: NodeId,
    plain_label: NodeId,
    keeper_panel: NodeId,
    inner_input: NodeId,
}

fn tree() -> Tree {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let [editor, toolbar, keeper_button, keeper_label, plain_button, plain_label, keeper_panel, inner_input] =
        core::array::from_fn(|_| tx.create());
    tx.edit::<Interaction>(editor).focusable(true);
    tx.edit::<Interaction>(keeper_button)
        .focusable(true)
        .keep_focus_on_press(true);
    tx.edit::<Interaction>(plain_button).focusable(true);
    tx.edit::<Interaction>(keeper_panel).keep_focus_on_press(true);
    tx.edit::<Interaction>(inner_input).focusable(true);
    tx.set_children(keeper_button, &[keeper_label]);
    tx.set_children(plain_button, &[plain_label]);
    tx.set_children(toolbar, &[keeper_button, plain_button]);
    tx.set_children(keeper_panel, &[inner_input]);
    tx.set_children(NodeId::ROOT, &[editor, toolbar, keeper_panel]);
    tx.commit_into(&mut changes);
    Tree { store, editor, toolbar, keeper_button, keeper_label, plain_button, plain_label, keeper_panel, inner_input }
}

fn target(t: &Tree, hit: NodeId, current: Option<NodeId>) -> Option<NodeId> {
    press_focus_target(&t.store, &StaticSemanticOracle, Some(hit), current)
}

#[test]
fn focusable_keeper_keeps_current_focus_like_web_mousedown_prevent_default() {
    let t = tree();
    let editor = Some(t.editor);
    // A focusable toolbar button that keeps focus on press never takes focus itself, whether the
    // press lands on it or on its label: the editor keeps the caret and native selection.
    assert_eq!(target(&t, t.keeper_button, editor), editor);
    assert_eq!(target(&t, t.keeper_label, editor), editor);
    // Nothing focused before stays unfocused (no blur, no focus on the keeper).
    assert_eq!(target(&t, t.keeper_button, None), None);
    // An ordinary focusable button still takes focus, from itself or a descendant.
    assert_eq!(target(&t, t.plain_button, editor), Some(t.plain_button));
    assert_eq!(target(&t, t.plain_label, editor), Some(t.plain_button));
    // A focusable node strictly inside a keeper still takes focus (Web `has_focusable_inside`).
    assert_eq!(target(&t, t.inner_input, editor), Some(t.inner_input));
    // The non-focusable keeper container itself keeps focus; a plain container blurs.
    assert_eq!(target(&t, t.keeper_panel, editor), editor);
    assert_eq!(target(&t, t.toolbar, editor), None);
}
