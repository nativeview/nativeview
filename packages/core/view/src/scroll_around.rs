//! [`use_scroll_around`]: how far everything around a node is scrolled.

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::ScrollEvent;
use nativeview_reactive::{
    LocalSignal, ReadSignal, ScopeId, create_effect_with_payload_in_scope, current_scope_id, on_node_cleanup_in_scope,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, Position, Scroll, ScrollAxes, Visual};

use crate::context::{MountCx, with_mount_cx};
use crate::events::ListenerToken;
use crate::scroll_to::Follower;

/// A scroller around the node.
struct Scroller {
    node: NodeId,
    token: ListenerToken,
    /// Hears of it if the app scrolls it.
    follower: Follower,
    /// Where it is, once it has said so.
    at: Option<(f32, f32)>,
}

/// How far the scrollers around a node are scrolled, all of them together. Nothing is followed while `node` is `None`.
///
/// Layout events say where a node lies as if nothing was scrolled, and pointers say where they are on the surface. This is
/// the way from one to the other: people see a node at its place in the layout minus this.
///
/// It is `None` until every scroller has said where it is. Hosts only tell of scrollers that somebody listens to, and tell
/// a new listener at once. So this costs nothing until a node is asked for. What is in an open overlay, or is fixed, does
/// not move with the scrollers around that.
pub fn use_scroll_around(node: impl Fn() -> Option<NodeId> + 'static) -> ReadSignal<Option<(f32, f32)>> {
    let scope = current_scope_id();
    let all = LocalSignal::new_in_scope(scope, None::<(f32, f32)>);
    let around: Rc<RefCell<Vec<Scroller>>> = Rc::default();
    let found = Rc::clone(&around);
    let mut followed = None;
    create_effect_with_payload_in_scope(scope, move |payload| {
        let wanted = node();
        if core::mem::replace(&mut followed, wanted) == wanted {
            return;
        }
        let _is_mounted = with_mount_cx(payload, |cx| {
            leave(cx, &found);
            if let Some(node) = wanted {
                follow(cx, node, &found, all, scope);
            }
        });
        all.set_if_changed(wanted.and_then(|_| sum(&found.borrow())));
    });
    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        let _is_mounted = with_mount_cx(payload, |cx| leave(cx, &around));
    });
    all.read_only()
}

/// `None` until all of them have said where they are.
fn sum(around: &[Scroller]) -> Option<(f32, f32)> {
    around.iter().try_fold((0.0, 0.0), |(x, y), scroller| scroller.at.map(|at| (x + at.0, y + at.1)))
}

fn leave(cx: &mut MountCx<'_>, around: &RefCell<Vec<Scroller>>) {
    for Scroller { node, token, follower, .. } in around.borrow_mut().drain(..) {
        cx.node_rects.scrolls.unfollow(node, &follower);
        cx.events.remove_listener(&mut cx.tx, node, token, false);
    }
}

fn follow(
    cx: &mut MountCx<'_>,
    node: NodeId,
    around: &Rc<RefCell<Vec<Scroller>>>,
    all: LocalSignal<Option<(f32, f32)>>,
    scope: ScopeId,
) {
    let mut current = node;
    for _ in 0..MAX_TREE_DEPTH {
        if stays(cx.store(), current) {
            break;
        }
        let Some(parent) = cx.store().parent(current).filter(|parent| *parent != current) else {
            break;
        };
        current = parent;
        let Some(is_heard) = is_heard(cx.store(), parent) else {
            continue;
        };
        // Whoever listens already has been told, and nobody is told twice. If not, it has not moved yet.
        let at = is_heard.then(|| cx.last_scroll_offset(parent).unwrap_or_default());
        let known = Rc::clone(around);
        let moved = Rc::new(move |at: (f32, f32)| {
            let mut around = known.borrow_mut();
            if let Some(scroller) = around.iter_mut().find(|scroller| scroller.node == parent) {
                scroller.at = Some(at);
            }
            let now = sum(&around);
            drop(around);
            all.set_if_changed(now);
        });
        let asked = Rc::clone(&moved);
        // One that waits for content tells of every step.
        let follower: Follower = Rc::new(move |at, is_held| if !is_held { asked(at) });
        cx.node_rects.scrolls.follow(parent, Rc::clone(&follower));
        let token = cx.events.add_typed_listener::<Scroll>(
            &mut cx.tx,
            parent,
            ScrollEvent::Scroll,
            Rc::new(move |event| moved((event.event().x(), event.event().y()))),
            scope,
        );
        around.borrow_mut().push(Scroller { node: parent, token, follower, at });
    }
}

/// Whether somebody listens to a scroller already, or `None` if a node does not scroll.
fn is_heard(store: &NodeStore, node: NodeId) -> Option<bool> {
    if let Some(row) = store.try_row::<Scroll>(node) {
        return (row.axes() != ScrollAxes::None).then(|| row.listeners().contains(ScrollEvent::Scroll));
    }
    let visual = store.try_row::<Visual>(node)?;
    ScrollAxes::from_overflow(visual.overflow_x(), visual.overflow_y()).map(|_| false)
}

/// Whether a node stays where it is when what is around it scrolls.
fn stays(store: &NodeStore, node: NodeId) -> bool {
    store.try_row::<Overlay>(node).is_some_and(|row| row.options().contains(OverlayFlags::OPEN))
        || store.try_row::<Layout>(node).is_some_and(|row| row.position() == Position::Fixed)
}
