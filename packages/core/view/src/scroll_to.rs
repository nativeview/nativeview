//! [`scroll_to`]: an app scrolls a container itself, and what remembers the place of that container follows.

use std::rc::Rc;

use nativeview_store::{ChangeSet, NodeId, NodeSlotTable, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::Scroll;
use smallvec::SmallVec;

/// Scrolls the container `node` to an offset with the next commit, as far as its content goes. An axis that is `None` stays
/// where it is, or goes where another part of the app has asked for before the same commit.
///
/// Whoever asks knows already, so a host only tells `on_scroll` of it if the container could not go there: then it says where
/// it is instead. A browser also tells if the events that the request answers said that the container was somewhere else.
///
/// What a view keeps about a container follows: the place that it comes back to,
/// [`MountCx::last_scroll_offset`](crate::MountCx::last_scroll_offset) and
/// [`use_scroll_around`](crate::use_scroll_around).
pub fn scroll_to(tx: &mut Transaction<'_>, node: NodeId, x: Option<f32>, y: Option<f32>) {
    let _seq = request(tx, node, x, y);
}

/// Like [`scroll_to`]. If there is not enough content yet, it goes on when there is more, until people scroll the container.
/// The container tells of every step.
pub(crate) fn scroll_to_and_wait(tx: &mut Transaction<'_>, node: NodeId, (x, y): (f32, f32)) {
    if let Some(seq) = request(tx, node, Some(x), Some(y)) {
        tx.edit::<Scroll>(node).requested_scroll_held_seq(seq);
    }
}

/// Brings a container back to where people left it. What the app asks for before the same commit counts more, for each axis.
pub(crate) fn scroll_back_to(tx: &mut Transaction<'_>, node: NodeId, (x, y): (f32, f32)) {
    let Some(asked) = uncommitted_request(tx, node) else { return scroll_to_and_wait(tx, node, (x, y)) };
    let [x, y] = [(asked.0, x), (asked.1, y)].map(|(asked, left)| asked.or((left != 0.0).then_some(left)));
    tx.edit::<Scroll>(node).requested_scroll_x(x).requested_scroll_y(y);
}

/// What a container is asked for that no commit has shown to a host yet.
fn uncommitted_request(tx: &Transaction<'_>, node: NodeId) -> Option<(Option<f32>, Option<f32>)> {
    let row = tx.store().try_row::<Scroll>(node).filter(|row| row.requested_scroll_seq() != 0)?;
    let is_uncommitted = tx.is_uncommitted(node, Scroll::REQUESTED_SCROLL_SEQ);
    is_uncommitted.then(|| (row.requested_scroll_x(), row.requested_scroll_y()))
}

/// The number of the request, or `None` if there is no place in it.
fn request(tx: &mut Transaction<'_>, node: NodeId, x: Option<f32>, y: Option<f32>) -> Option<u32> {
    let [x, y] = [x, y].map(|at| at.filter(|at| at.is_finite()));
    x.or(y)?;
    // Several parts of an app can scroll the same container. A host only follows a number that it has not seen, and it only
    // sees the last request of a commit, which has to say what the ones before it asked for.
    let before = uncommitted_request(tx, node).unwrap_or_default();
    let last = tx.store().try_row::<Scroll>(node).map_or(0, |row| row.requested_scroll_seq());
    let seq = last.wrapping_add(1).max(1);
    tx.edit::<Scroll>(node).requested_scroll_x(x.or(before.0)).requested_scroll_y(y.or(before.1)).requested_scroll_seq(seq);
    Some(seq)
}

/// Hears that the app scrolls a container: where to, and whether it waits there for more content.
pub(crate) type Follower = Rc<dyn Fn((f32, f32), bool)>;

#[derive(Default)]
struct Container {
    /// Where it is, once anybody has said so.
    at: Option<(f32, f32)>,
    /// Where it goes to, as long as it waits for content.
    target: Option<(f32, f32)>,
    /// The last request that is known.
    seq: u32,
    followers: SmallVec<[Follower; 1]>,
}

/// Where the containers of a surface are, as far as events and requests say.
#[derive(Default)]
pub(crate) struct ScrollPlaces(NodeSlotTable<Container>);

impl ScrollPlaces {
    pub(crate) fn at(&self, node: NodeId) -> Option<(f32, f32)> {
        self.0.get(node)?.at
    }

    /// Notes what an event says.
    pub(crate) fn moved(&mut self, node: NodeId, at: (f32, f32), is_held: bool) {
        self.edit(node, |container| {
            container.at = Some(at);
            container.target = container.target.filter(|_| is_held);
        });
    }

    pub(crate) fn follow(&mut self, node: NodeId, follower: Follower) {
        self.edit(node, |container| container.followers.push(follower));
    }

    pub(crate) fn unfollow(&mut self, node: NodeId, follower: &Follower) {
        if let Some(container) = self.0.get_mut(node) {
            container.followers.retain(|other| !Rc::ptr_eq(other, follower));
        }
    }

    pub(crate) fn remove(&mut self, node: NodeId) {
        let _ = self.0.remove(node);
    }

    /// Takes in the requests of a commit.
    pub(crate) fn take_requests(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let Some(rows) = changes.table(Scroll::slot()) else { return };
        for &node in &rows.nodes {
            let Some(row) = store.try_row::<Scroll>(node) else { continue };
            let seq = row.requested_scroll_seq();
            if seq == 0 || self.0.get(node).is_some_and(|container| container.seq == seq) {
                continue;
            }
            let is_held = row.requested_scroll_held_seq() == seq;
            let (x, y) = (row.requested_scroll_x(), row.requested_scroll_y());
            self.edit(node, |container| {
                container.seq = seq;
                let (was_x, was_y) = container.target.or(container.at).unwrap_or_default();
                let to = (x.unwrap_or(was_x), y.unwrap_or(was_y).max(0.0));
                container.target = is_held.then_some(to);
                if !is_held {
                    container.at = Some(to);
                }
                for follower in &container.followers {
                    follower(to, is_held);
                }
            });
        }
    }

    fn edit(&mut self, node: NodeId, change: impl FnOnce(&mut Container)) {
        if let Some(container) = self.0.get_mut(node) {
            return change(container);
        }
        if !node.is_null() {
            let mut container = Container::default();
            change(&mut container);
            let _ = self.0.insert(node, container);
        }
    }
}
