//! Per-child presence bookkeeping for [`super::Presence`]: the `.entering` / `.exiting` nodes of
//! one child ([`EntryShared`], provided to the child's scope as [`EntryCx`]), their exit tokens,
//! and the exit-time root snapshots (pointer events, `aria-hidden`, `PopLayout` pin).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use nativeview_engine::LayoutRect;
use nativeview_reactive::SharedSignal;
use nativeview_store::{Length, NodeId, Transaction};
use nativeview_tables::tables::{Accessibility, Interaction, Layout, PointerEvents, Position, Visual};

use super::presets::EnterExitPreset;
use super::resource::{update_presence_motion, ExitToken};
use super::settle::{forget_exit, on_exit_settled};
use crate::keyframes::AnimationSpec;
use crate::table::write_animations;

/// Builds a node's exit preset when its exit begins (`.exiting_with`; `None`: no exit).
pub(super) type ExitPresetFn = Rc<dyn Fn() -> Option<EnterExitPreset>>;

/// One `.entering` / `.exiting` node of a presence child.
struct PresenceNode {
    node: NodeId,
    has_exit: bool,
    enter_keyframes: Option<AnimationSpec>,
    exit_keyframes: Option<AnimationSpec>,
    exit_preset: Option<ExitPresetFn>,
    pending: Option<(ExitToken, Arc<AtomicBool>)>,
}

/// State shared between a presence child and the modifiers of its nodes.
pub(super) struct EntryShared {
    nodes: RefCell<Vec<PresenceNode>>,
    exiting: Cell<bool>,
    pub(super) delay: u32,
    notify: SharedSignal<u32>,
}

/// Context provided to each presence child's scope; `.entering` / `.exiting` register with the
/// nearest one.
#[derive(Clone)]
pub(super) struct EntryCx(pub(super) Rc<EntryShared>);

/// Wakes the owning [`super::Presence`] (from any thread).
pub(super) fn bump(notify: &SharedSignal<u32>) {
    notify.with_mut(|n| *n = n.wrapping_add(1));
}

impl EntryShared {
    pub(super) fn new(notify: SharedSignal<u32>, delay: u32) -> Rc<Self> {
        Rc::new(Self { nodes: RefCell::new(Vec::new()), exiting: Cell::new(false), delay, notify })
    }

    pub(super) fn delayed(&self, mut preset: EnterExitPreset) -> EnterExitPreset {
        preset.spec.delay_ms.0 = preset.spec.delay_ms.0.saturating_add(self.delay);
        preset
    }

    fn with_node(&self, node: NodeId, f: impl FnOnce(&mut PresenceNode)) {
        let mut nodes = self.nodes.borrow_mut();
        let idx = nodes.iter().position(|n| n.node == node).unwrap_or_else(|| {
            nodes.push(PresenceNode {
                node,
                has_exit: false,
                enter_keyframes: None,
                exit_keyframes: None,
                exit_preset: None,
                pending: None,
            });
            nodes.len() - 1
        });
        f(&mut nodes[idx]);
    }

    pub(super) fn registered(&self, node: NodeId) -> (bool, bool) {
        self.nodes.borrow().iter().find(|n| n.node == node)
            .map_or((false, false), |n| (n.enter_keyframes.is_some(), n.has_exit))
    }

    /// Registers `node`'s exit (`keyframes` for a keyframe exit).
    pub(super) fn register_exit(&self, node: NodeId, keyframes: Option<AnimationSpec>) {
        self.with_node(node, |n| {
            n.has_exit = true;
            n.exit_keyframes = keyframes;
            n.exit_preset = None;
        });
    }

    /// Registers `node`'s exit, built by `preset` each time the exit begins.
    pub(super) fn register_exit_with(&self, node: NodeId, preset: ExitPresetFn) {
        self.with_node(node, |n| {
            n.has_exit = true;
            n.exit_keyframes = None;
            n.exit_preset = Some(preset);
        });
    }

    /// Registers `node`'s keyframe entry (replayed when the child returns mid-exit).
    pub(super) fn register_enter_keyframes(&self, node: NodeId, keyframes: AnimationSpec) {
        self.with_node(node, |n| n.enter_keyframes = Some(keyframes));
    }

    /// Drops `node` (its scope was disposed). A pending exit no longer holds the child back.
    pub(super) fn unregister(&self, node: NodeId) {
        let removed = {
            let mut nodes = self.nodes.borrow_mut();
            nodes.iter().position(|n| n.node == node).map(|i| nodes.swap_remove(i))
        };
        if let Some((token, _)) = removed.and_then(|n| n.pending) {
            forget_exit(token);
            bump(&self.notify);
        }
    }

    #[inline]
    pub(super) fn is_exiting(&self) -> bool {
        self.exiting.get()
    }

    /// Starts every registered exit: a fresh [`ExitToken`] per node, written to its
    /// `nv.res.presence` (and its exit keyframes to `animations`).
    pub(super) fn begin_exit(&self, tx: &mut Transaction<'_>) {
        self.exiting.set(true);
        for n in self.nodes.borrow_mut().iter_mut() {
            if !n.has_exit || !tx.store().is_live(n.node) {
                continue;
            }
            if let Some(build) = &n.exit_preset {
                let preset = build().map(|p| self.delayed(p));
                n.exit_keyframes = preset.as_ref().and_then(EnterExitPreset::animation);
                let exit = preset.as_ref().and_then(|p| p.as_pose().map(|pose| (pose, p.spec)));
                update_presence_motion(tx, n.node, |p| p.exit = exit);
                if preset.is_none() {
                    continue;
                }
            }
            let token = ExitToken::next();
            let done = Arc::new(AtomicBool::new(false));
            let (flag, notify) = (Arc::clone(&done), self.notify.clone());
            on_exit_settled(token, move || {
                flag.store(true, Ordering::Release);
                bump(&notify);
            });
            if let Some(anim) = &n.exit_keyframes {
                write_animations(tx, n.node, core::slice::from_ref(anim));
            }
            update_presence_motion(tx, n.node, |p| p.exiting = Some(token));
            if let Some((old, _)) = n.pending.replace((token, done)) {
                forget_exit(old);
            }
        }
    }

    /// Cancels every pending exit and clears the nodes' exit tokens, so motion backends animate
    /// them back to their authored values (keyframe exits replay the keyframe entry, if any).
    pub(super) fn cancel_exit(&self, tx: &mut Transaction<'_>) {
        self.exiting.set(false);
        for n in self.nodes.borrow_mut().iter_mut() {
            let Some((token, _)) = n.pending.take() else {
                continue;
            };
            forget_exit(token);
            if !tx.store().is_live(n.node) {
                continue;
            }
            if n.exit_keyframes.is_some() {
                write_animations(tx, n.node, n.enter_keyframes.as_slice());
            }
            update_presence_motion(tx, n.node, |p| p.exiting = None);
        }
    }

    /// Whether every started exit has been reported settled.
    pub(super) fn exit_settled(&self) -> bool {
        self.nodes
            .borrow()
            .iter()
            .all(|n| n.pending.as_ref().is_none_or(|(_, done)| done.load(Ordering::Acquire)))
    }

    /// Forgets every pending token and node (the child is being disposed).
    pub(super) fn forget_all(&self) {
        let nodes = core::mem::take(&mut *self.nodes.borrow_mut());
        for (token, _) in nodes.into_iter().filter_map(|n| n.pending) {
            forget_exit(token);
        }
    }
}

/// The `Layout` fields a `PopLayout` pin overrides.
#[derive(Clone, Copy)]
struct PinnedLayout {
    position: Position,
    inset: [Length; 4],
    width: Length,
    height: Length,
}

/// A presence child root's values before its exit took it out of hit-testing, the
/// accessibility tree, and (for `PopLayout`, once pinned) the flow.
pub(super) struct RootSnapshot {
    node: NodeId,
    pointer_events: Option<PointerEvents>,
    aria_hidden: bool,
    layout: Option<PinnedLayout>,
}

impl RootSnapshot {
    /// Marks `node` exiting: `pointer-events: none` and `aria-hidden`.
    pub(super) fn exit(tx: &mut Transaction<'_>, node: NodeId) -> Self {
        let store = tx.store();
        let pointer_events = store.try_row::<Interaction>(node).and_then(|r| r.pointer_events());
        let aria_hidden = store.try_row::<Accessibility>(node).is_some_and(|r| r.hidden());
        tx.edit::<Interaction>(node).pointer_events(Some(PointerEvents::None));
        tx.edit::<Accessibility>(node).hidden(true);
        Self { node, pointer_events, aria_hidden, layout: None }
    }

    #[inline]
    pub(super) fn node(&self) -> NodeId {
        self.node
    }

    #[inline]
    pub(super) fn is_pinned(&self) -> bool {
        self.layout.is_some()
    }

    /// Takes the root out of the flow: absolutely positioned at `rect` (its laid-out rect)
    /// relative to `parent` (its parent's rect).
    pub(super) fn pin(&mut self, tx: &mut Transaction<'_>, rect: LayoutRect, parent: LayoutRect) {
        if self.is_pinned() || !tx.store().is_live(self.node) {
            return;
        }
        let node = self.node;
        let layout_row = tx.store().try_row::<Layout>(node);
        let prev_layout = PinnedLayout {
            position: layout_row.map_or(Position::Static, |l| l.position()),
            inset: layout_row.map_or([Length::AUTO; 4], |l| {
                [l.inset_top(), l.inset_right(), l.inset_bottom(), l.inset_left()]
            }),
            width: layout_row.map_or(Length::AUTO, |l| l.width()),
            height: layout_row.map_or(Length::AUTO, |l| l.height()),
        };
        let border = tx.store().try_row::<Visual>(parent_of(tx, node)).map_or(0.0, |v| {
            let bw = v.border_width();
            if bw.is_finite() { bw.max(0.0) } else { 0.0 }
        });
        let cb_width = (parent.width - 2.0 * border).max(0.0);
        let margin_px = |l: Length| {
            if l.is_points() && l.value().is_finite() {
                l.value()
            } else if l.is_percent() && l.value().is_finite() {
                // In CSS, both horizontal and vertical percentage margins resolve against the
                // containing block's inline size (padding-box width).
                cb_width * (l.value() / 100.0)
            } else {
                0.0
            }
        };
        let margin = layout_row.map_or((0.0, 0.0), |l| (margin_px(l.margin_left()), margin_px(l.margin_top())));
        let top = rect.y - parent.y - border - margin.1;
        let left = rect.x - parent.x - border - margin.0;
        write_layout(tx, node, PinnedLayout {
            position: Position::Absolute,
            inset: [
                Length::points(if top.is_finite() { top } else { 0.0 }),
                Length::AUTO,
                Length::AUTO,
                Length::points(if left.is_finite() { left } else { 0.0 }),
            ],
            width: Length::points(if rect.width.is_finite() { rect.width.max(0.0) } else { 0.0 }),
            height: Length::points(if rect.height.is_finite() { rect.height.max(0.0) } else { 0.0 }),
        });
        self.layout = Some(prev_layout);
    }

    /// Restores the values [`Self::exit`] and [`Self::pin`] replaced.
    pub(super) fn restore(self, tx: &mut Transaction<'_>) {
        if !tx.store().is_live(self.node) {
            return;
        }
        tx.edit::<Interaction>(self.node).pointer_events(self.pointer_events);
        tx.edit::<Accessibility>(self.node).hidden(self.aria_hidden);
        if let Some(layout) = self.layout {
            write_layout(tx, self.node, layout);
        }
    }
}

fn parent_of(tx: &Transaction<'_>, node: NodeId) -> NodeId {
    tx.store().parent(node).unwrap_or(NodeId::NULL)
}

fn write_layout(tx: &mut Transaction<'_>, node: NodeId, l: PinnedLayout) {
    let [top, right, bottom, left] = l.inset;
    tx.edit::<Layout>(node)
        .position(l.position)
        .inset_top(top)
        .inset_right(right)
        .inset_bottom(bottom)
        .inset_left(left)
        .width(l.width)
        .height(l.height);
}
