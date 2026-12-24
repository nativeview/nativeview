//! Retention tests: `KeepAliveSwitch`, `For::retain` / `ForKeyed::retain`, hidden-row layout,
//! focus and hit testing on the headless backend, and `CountingAlloc` re-show guards.

mod hidden;
mod list;
mod switch;
mod zero_alloc;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{on_cleanup, ReadSignal, Signal};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::DebugId;
use nativeview_view::prelude::*;

/// One catalog entry: stable `id` key plus a sortable `rank`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Item {
    pub(super) id: u32,
    pub(super) rank: u32,
}

pub(super) fn catalog(n: u32) -> Vec<Item> {
    (0..n).map(|id| Item { id, rank: id }).collect()
}

/// The signal of every mounted row, by id.
pub(super) type RowStates = Rc<RefCell<Vec<(u32, Signal<i32>)>>>;

/// Per-row lifecycle probes shared between the view tree and the test body.
#[derive(Default, Clone)]
pub(super) struct Probes {
    pub(super) mounts: Rc<Cell<u32>>,
    pub(super) disposes: Rc<Cell<u32>>,
    /// Row-local `Signal<i32>` per id, created inside each row scope.
    pub(super) state: RowStates,
}

impl Probes {
    pub(super) fn state_of(&self, id: u32) -> Signal<i32> {
        self.state
            .borrow()
            .iter()
            .rev()
            .find(|(i, _)| *i == id)
            .map(|(_, s)| *s)
            .expect("row state")
    }
}

/// A 20px-tall row with a row-local signal, test id `row-{id}`, and a label tracking `rank`.
pub(super) fn probed_row(probes: &Probes, item: ReadSignal<Item>) -> Node {
    let id = item.peek().id;
    probes.mounts.set(probes.mounts.get() + 1);
    let local = Signal::new(0i32);
    probes.state.borrow_mut().push((id, local));
    let disposes = Rc::clone(&probes.disposes);
    on_cleanup(move || disposes.set(disposes.get() + 1));
    Node::new()
        .test_id(format!("row-{id}"))
        .style(TypedStyle::new().height_px(20.0).width_pct(100.0))
        .child(Text(move || format!("{}#{}:{}", id, item.get().rank, local.get())))
}

/// Test id of `node` (also for detached nodes, which `find_by_test_id` skips).
pub(super) fn test_id_of(surface: &ReactiveSurface, node: NodeId) -> String {
    surface
        .store()
        .try_row::<DebugId>(node)
        .map(|d| d.test_id().to_owned())
        .unwrap_or_default()
}

/// Test ids of `parent`'s children, in order.
pub(super) fn child_ids(surface: &ReactiveSurface, parent: NodeId) -> Vec<String> {
    surface
        .store()
        .children(parent)
        .iter()
        .map(|&c| test_id_of(surface, c))
        .collect()
}

/// Expected `row-{id}` ids.
pub(super) fn row_ids(ids: &[u32]) -> Vec<String> {
    ids.iter().map(|id| format!("row-{id}")).collect()
}
