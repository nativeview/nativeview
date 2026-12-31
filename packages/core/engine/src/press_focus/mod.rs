//! Which press moves the focus, and where to ([INV:press-focus-conformance]). As in a browser, a press ends what people edit
//! unless it lands on something that leaves the focus alone.
//!
//! [`FocusPress`] finds the press among the samples of all contacts, and [`press_focus_target`] says where the focus goes.
//! The hosts with a focus of their own have ports of both. `nv codegen abi` evaluates the [`conformance`] cases here and
//! writes the answers as test vectors for them.

pub mod conformance;
mod press;

pub use press::{FocusPress, FocusPressSample};

use nativeview_abi::NodeId;
use nativeview_store::{MAX_TREE_DEPTH, NodeStore};
use nativeview_tables::tables::Interaction;

use crate::focus_query::is_focusable_node;
use crate::semantics::SemanticStyleOracle;

/// Focus target of a primary press on `hit` for every host that moves focus on press: the
/// nearest focusable ancestor-or-self (`None` blurs), or `current` unchanged when the walk reaches
/// an `Interaction::keep_focus_on_press` node first (HTML `mousedown` `preventDefault`). The keeper
/// itself never takes focus, so a focusable toolbar button that keeps focus on press leaves the
/// caret and native selection in the editor (the Web host's `has_focusable_inside` rule).
pub fn press_focus_target<O: SemanticStyleOracle + ?Sized>(
    store: &NodeStore,
    oracle: &O,
    hit: Option<NodeId>,
    current: Option<NodeId>,
) -> Option<NodeId> {
    let mut cur = hit?;
    for _ in 0..MAX_TREE_DEPTH {
        if store
            .try_row::<Interaction>(cur)
            .is_some_and(|i| i.keep_focus_on_press())
        {
            return current;
        }
        if is_focusable_node(store, oracle, cur) {
            return Some(cur);
        }
        match store.parent(cur) {
            Some(p) if p != cur => cur = p,
            _ => return None,
        }
    }
    None
}
