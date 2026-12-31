//! The focus goes to what opens over a part of the app, and back to the control that had it before.

use nativeview_engine::focus_query::is_focusable_node;
use nativeview_engine::semantics::StaticSemanticOracle;
use nativeview_reactive::Callback;
use nativeview_store::{NodeId, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{FocusWithin, Modifier, table_effect};
use std::{cell::Cell, rc::Rc};

pub(super) fn request_focus(tx: &mut Transaction<'_>, node: NodeId) {
    let previous = tx
        .store()
        .try_row::<Interaction>(node)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    tx.edit::<Interaction>(node).focus_request(previous.next());
}

/// Gives the focus to a page or a panel as a whole. The keys never stop there, and it shows no ring.
pub(crate) fn focus_container(tx: &mut Transaction<'_>, node: NodeId) {
    tx.edit::<Interaction>(node).focusable(true).tab_index(Some(-1));
    TypedStyle::new().focus_mark_none().apply_to_tx(tx, node);
    request_focus(tx, node);
}

pub(super) fn focus_when(active: impl Fn() -> bool + 'static) -> impl Modifier {
    table_effect(active, |tx, node, &requested| {
        if requested {
            focus_container(tx, node);
        }
    })
}

/// The control in one part of the app that had the focus last. A drawer or a sheet over that part gives the focus
/// back to it. Parts lie in each other: what a control in the inner one gets, the outer one knows too.
#[derive(Clone, Default)]
pub(crate) struct FocusOrigin(Rc<Cell<Option<NodeId>>>);

impl FocusOrigin {
    /// Goes on the part that it is about. While `is_covered`, nobody opens anything from there.
    pub(crate) fn watch(&self, is_covered: impl Fn() -> bool + 'static) -> FocusWithin {
        let last = Rc::clone(&self.0);
        FocusWithin(Callback::new(move |at: Option<NodeId>| {
            if at.is_some() && !is_covered() {
                last.set(at);
            }
        }))
    }

    /// Gives the focus back to the control, or to the whole `part` if the control is gone or people cannot use it
    /// any more.
    pub(crate) fn give_back(&self, tx: &mut Transaction<'_>, part: NodeId) {
        let is_there = |&node: &NodeId| is_focusable_node(tx.store(), &StaticSemanticOracle, node);
        match self.0.get().filter(|&node| node != part).filter(is_there) {
            Some(control) => request_focus(tx, control),
            None => focus_container(tx, part),
        }
    }

    /// For a part that is covered from time to time: watches it, and gives the focus back whenever it is free again.
    pub(super) fn returns_after(self, is_covered: impl Fn() -> bool + Copy + 'static) -> impl Modifier {
        let was_covered = Cell::new(false);
        let watch = self.watch(is_covered);
        let give_back = table_effect(is_covered, move |tx, part, &covered| {
            if was_covered.replace(covered) && !covered {
                self.give_back(tx, part);
            }
        });
        (watch, give_back)
    }
}
