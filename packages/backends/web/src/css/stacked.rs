//! The CSS of [`AnchorPlacement::Stack`]: a node level with its anchor, and below the stacked sibling before it.
//!
//! The browser places the whole stack, also in a page from the server without any program, and again with every new layout.

use core::fmt::Write as _;

#[cfg(any(target_arch = "wasm32", test))]
use nativeview_abi::hash::{HashMap, HashSet};
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_store::{ChangeSet, NvTable};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{AnchorPlacement, Layout, Position, Responsive};

use super::stylesheet::ResolvedNodeStyle;
use super::{CssClassNaming, format_plugin_class, write_px};
use crate::caps::WebCap;

pub(crate) fn is_stacked(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Responsive>(id).is_some_and(|r| r.anchor_placement() == AnchorPlacement::Stack)
}

/// The stacked sibling before `id`.
fn above(store: &NodeStore, id: NodeId) -> Option<NodeId> {
    let siblings = store.children(store.parent(id)?);
    let at = siblings.iter().position(|&sibling| sibling == id)?;
    siblings[..at].iter().rev().copied().find(|&sibling| is_stacked(store, sibling))
}

/// Whether a stack stands in `id`. Its top is the place of a note without an anchor.
pub(crate) fn holds_stack(store: &NodeStore, id: NodeId) -> bool {
    store.children(id).iter().any(|&child| is_stacked(store, child))
}

/// The name that the next node of the stack, or the whole stack in it, finds `id` by. Each node has its own: with one name for all, `anchor()` finds the
/// nearest one before the node as well, but a browser looks through all of them for each, and 400 notes take 50 ms instead
/// of 10.
pub(crate) fn write_name(id: NodeId, out: &mut String) {
    let _ = write!(out, "--nv-stack-{}", id.raw());
}

pub(crate) fn write_top(store: &NodeStore, id: NodeId, offset: f32, out: &mut String) {
    let above = above(store, id);
    out.push_str(if above.is_some() { "top:max(" } else { "top:calc(" });
    out.push_str("anchor(top,");
    if let Some(parent) = store.parent(id) {
        out.push_str("anchor(");
        write_name(parent, out);
        out.push_str(" top,0px)");
    } else {
        out.push_str("0px");
    }
    out.push(')');
    if offset.is_finite() && offset != 0.0 {
        out.push_str(" + ");
        write_px(offset, out);
    }
    if let Some(above) = above {
        out.push_str(",anchor(");
        write_name(above, out);
        out.push_str(" bottom,0px)");
    }
    out.push_str(");");
}

/// Without anchor positioning a stacked node stays in the flow of its parent: the nodes are a list then, and none of them
/// covers another one.
pub(crate) fn push_list_rule(
    store: &NodeStore, id: NodeId, naming: CssClassNaming, allow_new: bool, has_rule: &impl Fn(&str) -> bool, out: &mut ResolvedNodeStyle,
) {
    let is_placed = store.try_row::<Responsive>(id).is_some_and(|r| r.has_anchor_target())
        && store.try_row::<Layout>(id).is_some_and(|layout| layout.position() == Position::Absolute);
    if !is_placed || !is_stacked(store, id) {
        return;
    }
    let Some(condition) = WebCap::AnchorPositioning.css_condition() else { return };
    let condition = format!("not ({condition})");
    let decls = "position:static;";
    let class = format_plugin_class(naming, "nv-stack-", &[condition.as_bytes(), b"\0", decls.as_bytes()]);
    if allow_new || has_rule(&class) {
        out.push_supports_class_rule(class, &condition, decls.to_owned());
    }
}

/// The stacks of the live document. The CSS of a node names the stacked node above it, so it is written anew when another one
/// comes to stand there. What holds a stack gets a name, so it is written anew when it gets its first stacked node.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Default)]
pub(crate) struct Stacks {
    above: HashMap<NodeId, Option<NodeId>>,
    holders: HashSet<NodeId>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl Stacks {
    /// Forgets every stack.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn clear(&mut self) {
        self.above.clear();
        self.holders.clear();
    }

    /// Takes over the changes of one commit and appends the nodes whose CSS names another node now.
    pub(crate) fn reconcile(&mut self, store: &NodeStore, changes: &ChangeSet, out: &mut Vec<NodeId>) {
        for id in &changes.removed {
            self.above.remove(id);
            self.holders.remove(id);
        }
        let changed = changes.table(Responsive::slot());
        let changed = || changed.into_iter().flat_map(|table| table.nodes.iter().chain(&table.detached)).copied();
        if self.above.is_empty() && !changed().any(|id| is_stacked(store, id)) {
            return;
        }
        let mut parents: Vec<NodeId> = changed()
            .filter(|&id| is_stacked(store, id) || self.above.contains_key(&id))
            .filter_map(|id| store.parent(id))
            .chain(changes.children.iter().copied().filter(|&id| store.is_live(id)))
            .collect();
        parents.sort_unstable();
        parents.dedup();
        for parent in parents {
            let mut above = None;
            for &child in store.children(parent) {
                if !is_stacked(store, child) {
                    self.above.remove(&child);
                } else {
                    // One that was not in a stack before has just been written.
                    if self.above.insert(child, above).is_some_and(|before| before != above) {
                        out.push(child);
                    }
                    above = Some(child);
                }
            }
            if above.is_none() {
                self.holders.remove(&parent);
            } else if self.holders.insert(parent) && !changes.created.contains(&parent) {
                out.push(parent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nativeview_store::Length;
    use nativeview_tables::tables::register_core_tables;

    use super::*;
    use crate::overlay_anchor::write_overlay_anchor_css;

    fn stack(count: usize) -> (NodeStore, Stacks, Vec<NodeId>) {
        register_core_tables();
        let (mut store, mut changes, mut stacks) = (NodeStore::new(), ChangeSet::default(), Stacks::default());
        let mut tx = store.tx();
        let notes: Vec<NodeId> = (0..count)
            .map(|i| {
                let note = tx.create();
                tx.edit::<Layout>(note).position(Position::Absolute).width(Length::points(100.0));
                tx.edit::<Responsive>(note).anchor_target(&format!("w{i}")).anchor_placement(AnchorPlacement::Stack);
                note
            })
            .collect();
        tx.set_children(NodeId::ROOT, &notes);
        tx.commit_into(&mut changes);
        let mut out = Vec::new();
        stacks.reconcile(&store, &changes, &mut out);
        assert_eq!(out, [], "new nodes are written anyway");
        (store, stacks, notes)
    }

    fn change(store: &mut NodeStore, stacks: &mut Stacks, f: impl FnOnce(&mut nativeview_store::Transaction<'_>)) -> Vec<NodeId> {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        let mut out = Vec::new();
        stacks.reconcile(store, &changes, &mut out);
        out
    }

    fn css(store: &NodeStore, id: NodeId) -> String {
        let mut css = String::new();
        write_overlay_anchor_css(store, id, &mut css);
        css
    }

    /// Notes of one passage have the same style, and what holds them can look like any other node.
    #[test]
    fn nodes_of_the_same_style_keep_their_own_names() {
        register_core_tables();
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let [plain, holder, other, first, second] = [(); 5].map(|()| tx.create());
        for node in [plain, holder, other] {
            tx.edit::<Layout>(node).width(Length::percent(100.0));
        }
        for note in [first, second] {
            tx.edit::<Layout>(note).position(Position::Absolute).width(Length::points(100.0));
            tx.edit::<Responsive>(note).anchor_target("w").anchor_placement(AnchorPlacement::Stack);
        }
        tx.set_children(holder, &[first, second]);
        tx.set_children(NodeId::ROOT, &[plain, holder, other]);
        tx.commit_into(&mut changes);
        let mut web = crate::WebBackend::new();
        nativeview_engine::StoreBackend::commit(&mut web, &store, &changes).expect("committed");
        let ssr = web.render_ssr(&store);
        for node in [holder, first, second] {
            let name = format!("anchor-name:--nv-stack-{};", node.raw());
            assert_eq!(ssr.style_css.matches(&name).count(), 1, "{name} in {}", ssr.style_css);
        }
        assert_eq!(ssr.style_css.matches("anchor-name:--nv-stack-").count(), 3, "and nobody else");
    }

    #[test]
    fn a_stacked_node_is_level_with_its_anchor_and_below_the_one_before() {
        let (mut store, mut stacks, notes) = stack(2);
        let [root, a, b] = [NodeId::ROOT, notes[0], notes[1]].map(NodeId::raw);
        assert_eq!(
            css(&store, notes[0]),
            format!("anchor-name:--nv-stack-{a};position-anchor:--nv-a-w0;top:calc(anchor(top,anchor(--nv-stack-{root} top,0px)));")
        );
        assert_eq!(css(&store, NodeId::ROOT), format!("anchor-name:--nv-stack-{root};"));
        change(&mut store, &mut stacks, |tx| {
            tx.edit::<Responsive>(notes[1]).anchor_offset_px(12.0).anchor_name("own");
        });
        assert_eq!(
            css(&store, notes[1]),
            format!(
                "anchor-name:--nv-a-own,--nv-stack-{b};position-anchor:--nv-a-w1;\
                 top:max(anchor(top,anchor(--nv-stack-{root} top,0px)) + 12px,anchor(--nv-stack-{a} bottom,0px));"
            )
        );
    }

    #[test]
    fn what_holds_a_stack_has_a_name_as_long_as_it_does() {
        let (mut store, mut stacks, notes) = stack(1);
        let mut column = NodeId::ROOT;
        let got = change(&mut store, &mut stacks, |tx| {
            column = tx.create();
            tx.set_children(column, &notes);
            tx.set_children(NodeId::ROOT, &[column]);
        });
        assert_eq!(got, [], "a new one is written anyway");
        let name = format!("anchor-name:--nv-stack-{};", column.raw());
        assert_eq!([css(&store, column), css(&store, NodeId::ROOT)], [name, String::new()]);
        let got = change(&mut store, &mut stacks, |tx| tx.set_children(NodeId::ROOT, &[column, notes[0]]));
        assert_eq!(got, [NodeId::ROOT]);
        assert_eq!(css(&store, column), "");
    }

    #[test]
    fn only_the_node_that_gets_another_one_above_is_written_anew() {
        let (mut store, mut stacks, n) = stack(5);
        let got = change(&mut store, &mut stacks, |tx| tx.remove(n[1]));
        assert_eq!(got, [n[2]]);
        let got = change(&mut store, &mut stacks, |tx| tx.set_children(NodeId::ROOT, &[n[2], n[0], n[3], n[4]]));
        assert_eq!(got, [n[2], n[0], n[3]]);
        // It leaves the stack, and comes back.
        let got = change(&mut store, &mut stacks, |tx| {
            tx.edit::<Responsive>(n[0]).anchor_placement(AnchorPlacement::Inset);
        });
        assert_eq!(got, [n[3]]);
        let got = change(&mut store, &mut stacks, |tx| {
            tx.edit::<Responsive>(n[0]).anchor_placement(AnchorPlacement::Stack);
        });
        assert_eq!(got, [n[3]]);
        let got = change(&mut store, &mut stacks, |tx| {
            tx.edit::<Responsive>(n[3]).anchor_offset_px(4.0);
        });
        assert_eq!(got, []);
    }
}
