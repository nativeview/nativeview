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
use nativeview_tables::tables::{
    Accessibility, BorderStyle, BoxBorders, BoxSizing, Direction, Interaction, Layout,
    PointerEvents, Position, Visual,
};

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
    has_enter: bool,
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
    pub(super) visit: Option<crate::VisitDecay>,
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
    pub(super) fn new(notify: SharedSignal<u32>, delay: u32, visit: Option<crate::VisitDecay>) -> Rc<Self> {
        Rc::new(Self { nodes: RefCell::new(Vec::new()), exiting: Cell::new(false), delay, visit, notify })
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
                has_enter: false,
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
            .map_or((false, false), |n| (n.has_enter, n.has_exit))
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

    /// Records an explicit intro without a pose resource. Only keyframe
    /// entries need to be replayed if this child returns mid-exit.
    pub(super) fn register_enter(&self, node: NodeId, keyframes: Option<AnimationSpec>) {
        self.with_node(node, |n| {
            n.has_enter = true;
            n.enter_keyframes = keyframes;
        });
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
    margin: [Length; 4],
    margin_inline_logical: bool,
    box_sizing: BoxSizing,
}

/// A presence child root's values before its exit took it out of hit-testing, the
/// accessibility tree, and (for `PopLayout`, once pinned) the flow.
pub(super) struct RootSnapshot {
    node: NodeId,
    pointer_events: Option<PointerEvents>,
    aria_hidden: bool,
    pop_pinned: bool,
    layout: Option<PinnedLayout>,
}

impl RootSnapshot {
    /// Marks `node` exiting: `pointer-events: none`, `aria-hidden`, and (under `PopLayout`)
    /// `PresenceMotion::pop_pinned = true` so backends take it out of flow on the exit commit.
    pub(super) fn exit(tx: &mut Transaction<'_>, node: NodeId, pop_layout: bool) -> Self {
        let store = tx.store();
        let pointer_events = store.try_row::<Interaction>(node).and_then(|r| r.pointer_events());
        let aria_hidden = store.try_row::<Accessibility>(node).is_some_and(|r| r.hidden());
        tx.edit::<Interaction>(node).pointer_events(Some(PointerEvents::None));
        tx.edit::<Accessibility>(node).hidden(true);
        if pop_layout {
            update_presence_motion(tx, node, |p| p.pop_pinned = true);
        }
        Self { node, pointer_events, aria_hidden, pop_pinned: pop_layout, layout: None }
    }

    #[inline]
    pub(super) fn node(&self) -> NodeId {
        self.node
    }

    #[inline]
    pub(super) fn is_pinned(&self) -> bool {
        self.layout.is_some()
    }

    /// Takes the root out of the flow: absolutely positioned at `rect` (its laid-out border box)
    /// relative to `parent` (its parent's border box), with margins zeroed and `border-box`
    /// sizing so percent, container-unit, `calc()`, `auto`, and logical RTL margins stay exact.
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
            margin: layout_row.map_or([Length::points(0.0); 4], |l| {
                [l.margin_top(), l.margin_right(), l.margin_bottom(), l.margin_left()]
            }),
            margin_inline_logical: layout_row.is_some_and(|l| l.margin_inline_logical()),
            box_sizing: layout_row.map_or(BoxSizing::BorderBox, |l| l.box_sizing()),
        };
        let (border_top, border_left) = parent_border_top_left(tx.store(), parent_of(tx, node));
        let top = rect.y - parent.y - border_top;
        let left = rect.x - parent.x - border_left;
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
            margin: [Length::points(0.0); 4],
            margin_inline_logical: false,
            box_sizing: BoxSizing::BorderBox,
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
        if self.pop_pinned {
            update_presence_motion(tx, self.node, |p| p.pop_pinned = false);
        }
        if let Some(layout) = self.layout {
            write_layout(tx, self.node, layout);
        }
    }
}

fn parent_border_top_left(store: &nativeview_store::NodeStore, parent: NodeId) -> (f32, f32) {
    let Some(v) = store.try_row::<Visual>(parent) else {
        return (0.0, 0.0);
    };
    let clean = |w: f32| if w.is_finite() { w.max(0.0) } else { 0.0 };
    let base_style = v.border_style();
    let base_w = if base_style == BorderStyle::None { 0.0 } else { clean(v.border_width()) };
    let mut top = base_w;
    let mut left = base_w;
    if !v.box_borders().is_none()
        && let Some(bb) = store.resource::<BoxBorders>(v.box_borders())
    {
        let borders = bb.to_owned();
        let rtl = store.try_row::<Layout>(parent).is_some_and(|l| l.direction() == Direction::Rtl);
        // Side indices: 0 = Top, 1 = Right (or inline-end), 2 = Bottom, 3 = Left (or inline-start).
        let left_idx = if borders.logical_inline && rtl { 1 } else { 3 };
        let side_w = |idx: usize| -> f32 {
            let bit = 1u8 << idx;
            let st = if (borders.side_style_mask.raw() & bit) != 0 { borders.styles[idx] } else { base_style };
            if st == BorderStyle::None {
                return 0.0;
            }
            if (borders.side_width_mask.raw() & bit) != 0 { clean(borders.widths[idx]) } else { base_w }
        };
        top = side_w(0);
        left = side_w(left_idx);
    }
    (top, left)
}

fn parent_of(tx: &Transaction<'_>, node: NodeId) -> NodeId {
    tx.store().parent(node).unwrap_or(NodeId::NULL)
}

fn write_layout(tx: &mut Transaction<'_>, node: NodeId, l: PinnedLayout) {
    let [top, right, bottom, left] = l.inset;
    let [mt, mr, mb, ml] = l.margin;
    tx.edit::<Layout>(node)
        .position(l.position)
        .inset_top(top)
        .inset_right(right)
        .inset_bottom(bottom)
        .inset_left(left)
        .width(l.width)
        .height(l.height)
        .margin_top(mt)
        .margin_right(mr)
        .margin_bottom(mb)
        .margin_left(ml)
        .margin_inline_logical(l.margin_inline_logical)
        .box_sizing(l.box_sizing);
}
