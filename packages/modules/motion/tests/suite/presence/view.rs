//! `Presence` (`Sync` / `Wait` / `PopLayout`) driven end to end through `ReactiveSurface` and the
//! native `DeclarativeMotionTickHook`: exits hold the child until the hook reports them settled,
//! re-entry keeps the same child (and its state) and reverses the exit, reduced motion and
//! exit-less children unmount at once.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_engine::{FrameTickHook, LayoutRect, ScenePublishOverrides, OVERRIDE_OPACITY};
use nativeview_motion::{
    read_presence_motion, AnimationSpec, DeclarativeMotionTickHook, EnterExitPreset, FadeIn,
    FadeOut, KeyframeStep, MotionPreference, NodeMotionExt, Presence, PresenceMode, ScaleOut,
    SlideOutLeft, SpringSpec,
};
use nativeview_reactive::Signal;
use nativeview_store::{Length, NodeStore};
use nativeview_tables::tables::{Accessibility, Interaction, Layout, PointerEvents, Position, Visual};
use nativeview_view::{Node, ReactiveSurface, View};

pub(crate) struct Harness {
    pub surface: ReactiveSurface,
    pub hook: DeclarativeMotionTickHook,
    frame: u64,
    published: ScenePublishOverrides,
}

impl Harness {
    pub fn new<V: View + 'static>(pref: MotionPreference, root: impl FnOnce() -> V + 'static) -> Self {
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            hook: DeclarativeMotionTickHook::with_preference(pref),
            frame: 0,
            published: ScenePublishOverrides::default(),
        };
        h.reconcile();
        h
    }

    pub fn store(&self) -> &NodeStore {
        self.surface.store()
    }

    /// Reconciles the surface and feeds the commit to the hook.
    pub fn reconcile(&mut self) {
        self.frame += 1;
        let _ = self.surface.reconcile(FrameId(self.frame));
        let changes = self.surface.last_changes().clone();
        let _ = self.hook.on_commit(self.surface.store(), &changes);
        self.publish();
    }

    /// Ticks the hook and publishes (a started channel advances only after it was published).
    pub fn tick(&mut self, dt_s: f32) {
        let store = self.surface.store_mut();
        let mut tx = store.tx();
        let _ = self.hook.tick(&mut tx, dt_s, 0);
        self.publish();
    }

    pub fn publish(&mut self) {
        self.published.clear();
        self.hook.collect_publish_overrides(&mut self.published);
    }

    /// Ticks `frames` 60 Hz frames, reconciling after each (presence wakes come through there).
    pub fn frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.tick(1.0 / 60.0);
            self.reconcile();
        }
    }

    pub fn set<T: nativeview_reactive::FlatState + 'static>(&mut self, sig: Signal<T>, v: T) {
        self.surface.in_root_scope(|| sig.set(v));
        self.reconcile();
    }

    /// Published opacity override of `node` in the last publish.
    pub fn published_opacity(&self, node: NodeId) -> Option<f32> {
        self.published
            .entries
            .iter()
            .find(|ov| ov.node == node && ov.mask & OVERRIDE_OPACITY != 0)
            .map(|ov| ov.opacity)
    }

    /// Every override of the last publish.
    pub fn published_entries(&self) -> &[nativeview_engine::NodePublishOverride] {
        &self.published.entries
    }

    /// Children of the root container.
    pub fn items(&self) -> Vec<NodeId> {
        let root = self.store().children(NodeId::ROOT)[0];
        self.store().children(root).to_vec()
    }
}

fn container(child: impl View + 'static) -> Node {
    Node::new().child(child)
}

fn opacity(store: &NodeStore, node: NodeId) -> f32 {
    store.try_row::<Visual>(node).map_or(1.0, |v| v.opacity())
}

type Slot<T> = Rc<Cell<Option<T>>>;

fn slot<T>() -> (Slot<T>, Slot<T>) {
    let s = Rc::new(Cell::new(None));
    (Rc::clone(&s), s)
}

fn show_harness(mode: PresenceMode, exit: Option<impl Into<EnterExitPreset>>, pref: MotionPreference) -> (Harness, Signal<bool>) {
    let exit: Option<EnterExitPreset> = exit.map(Into::into);
    let (cap, out) = slot();
    let h = Harness::new(pref, move || {
        let on = Signal::new(true);
        cap.set(Some(on));
        container(Presence::show(mode, on, move || {
            let card = Node::new().entering(FadeIn::new());
            match exit.clone() {
                Some(e) => card.exiting(e),
                None => card,
            }
        }))
    });
    (h, out.get().expect("signal"))
}

#[test]
fn sync_exit_keeps_child_until_hook_settles() {
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(FadeOut::new().duration_ms(100)), MotionPreference::Full);
    let card = h.items()[0];
    h.frames(30);
    h.set(on, false);
    assert_eq!(h.items(), vec![card], "exiting child stays mounted");
    let presence = read_presence_motion(h.store(), card).expect("presence motion");
    let token = presence.exiting.expect("exit token written");
    assert!(nativeview_motion::is_exit_pending(token));
    let inter = h.store().try_row::<Interaction>(card).expect("interaction row");
    assert_eq!(inter.pointer_events(), Some(PointerEvents::None));
    assert!(h.store().try_row::<Accessibility>(card).is_some_and(|a| a.hidden()));
    h.frames(3);
    assert_eq!(h.items(), vec![card], "still exiting mid-animation");
    h.frames(10);
    assert!(h.items().is_empty(), "child removed once the 100 ms exit settled");
    assert!(!h.store().is_live(card));
    assert!(!nativeview_motion::is_exit_pending(token));
}

#[test]
fn child_without_exit_unmounts_immediately() {
    let (mut h, on) = show_harness(PresenceMode::Sync, None::<EnterExitPreset>, MotionPreference::Full);
    assert_eq!(h.items().len(), 1);
    h.set(on, false);
    assert!(h.items().is_empty());
}

#[test]
fn reduced_motion_exit_settles_on_commit() {
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(FadeOut::new().duration_ms(400)), MotionPreference::Reduce);
    let card = h.items()[0];
    h.set(on, false);
    // The hook snapped the exit while applying the commit; the next reconcile disposes it.
    h.reconcile();
    assert!(h.items().is_empty());
    assert!(!h.store().is_live(card));
}

#[test]
fn reentry_mid_exit_keeps_child_state_and_reverses() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        let count = Signal::new(0u32);
        cap.set(Some((on, count)));
        container(Presence::show(PresenceMode::Sync, on, move || {
            Node::new()
                .opacity(move || 0.5 + count.get() as f32 * 0.1)
                .exiting(FadeOut::new().spring(SpringSpec::gentle()))
        }))
    });
    let (on, count) = out.get().expect("signals");
    h.set(count, 3);
    let card = h.items()[0];
    assert!((opacity(h.store(), card) - 0.8).abs() < 1e-6);
    h.set(on, false);
    h.frames(6);
    assert_eq!(h.items(), vec![card]);
    let before = h.published_opacity(card).expect("exit publishes opacity");
    h.frames(1);
    let fading = h.published_opacity(card).expect("exit publishes opacity");
    assert!(fading < before && fading > 0.0, "mid-exit: {before} -> {fading}");
    h.set(on, true);
    let reversal = h.published_opacity(card).expect("return publishes opacity");
    assert!((reversal - fading).abs() < 1e-4, "no jump at the reversal: {fading} -> {reversal}");
    h.frames(1);
    let carried = h.published_opacity(card).expect("return publishes opacity");
    assert!(carried < reversal, "spring velocity carries the fade on for a frame: {reversal} -> {carried}");
    assert_eq!(h.items(), vec![card], "same node: the child was never recreated");
    assert_eq!(read_presence_motion(h.store(), card).and_then(|p| p.exiting), None);
    assert_eq!(h.store().try_row::<Interaction>(card).and_then(|i| i.pointer_events()), None, "pointer events restored");
    assert!(!h.store().try_row::<Accessibility>(card).is_some_and(|a| a.hidden()), "aria-hidden restored");
    assert!((opacity(h.store(), card) - 0.8).abs() < 1e-6, "child reactive state survived");
    assert!(h.hook.active_node_count() > 0, "returning to the entered pose animates");
    h.frames(120);
    assert_eq!(h.items(), vec![card], "a cancelled exit never unmounts");
    assert_eq!(h.published_opacity(card), None, "settled back on the authored opacity");
}

#[test]
fn wait_mode_mounts_next_key_after_exit_settles() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let key = Signal::new(1u32);
        cap.set(Some(key));
        container(Presence::match_key(PresenceMode::Wait, key, |k: &u32| {
            Node::new().opacity(*k as f32 / 10.0).exiting(FadeOut::new().duration_ms(100))
        }))
    });
    let key = out.get().expect("signal");
    let first = h.items()[0];
    h.set(key, 2);
    assert_eq!(h.items(), vec![first], "Wait holds the new key back");
    h.frames(12);
    let items = h.items();
    assert_eq!(items.len(), 1);
    assert_ne!(items[0], first);
    assert!((opacity(h.store(), items[0]) - 0.2).abs() < 1e-6, "key 2 mounted");
}

#[test]
fn sync_mode_runs_exit_and_enter_together() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let key = Signal::new(1u32);
        cap.set(Some(key));
        container(Presence::match_key(PresenceMode::Sync, key, |_: &u32| {
            Node::new().entering(FadeIn::new()).exiting(FadeOut::new().duration_ms(100))
        }))
    });
    let key = out.get().expect("signal");
    let first = h.items()[0];
    h.set(key, 2);
    let items = h.items();
    assert_eq!(items.len(), 2, "both children mounted while the old one exits");
    assert_eq!(items[0], first, "exiting child keeps its place before the new one");
    h.frames(12);
    assert_eq!(h.items().len(), 1);
}

#[test]
fn pop_layout_pins_exiting_child_and_restores_on_reentry() {
    let (mut h, on) = show_harness(PresenceMode::PopLayout, Some(FadeOut::new().duration_ms(100)), MotionPreference::Full);
    let card = h.items()[0];
    let parent = h.store().children(NodeId::ROOT)[0];
    h.surface.set_node_rect(parent, LayoutRect { x: 10.0, y: 20.0, width: 300.0, height: 200.0 });
    h.surface.set_node_rect(card, LayoutRect { x: 30.0, y: 60.0, width: 120.0, height: 40.0 });
    h.reconcile();
    h.set(on, false);
    let l = h.store().try_row::<Layout>(card).expect("layout row");
    assert_eq!(l.position(), Position::Absolute);
    assert_eq!((l.inset_left(), l.inset_top()), (Length::points(20.0), Length::points(40.0)));
    assert_eq!((l.width(), l.height()), (Length::points(120.0), Length::points(40.0)));
    h.set(on, true);
    let l = h.store().try_row::<Layout>(card).expect("layout row");
    assert_eq!(l.position(), Position::Static, "flow restored");
    assert_eq!(l.width(), Length::AUTO);
}

#[test]
fn child_waits_for_every_exiting_node() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        cap.set(Some(on));
        container(Presence::show(PresenceMode::Sync, on, || {
            Node::new()
                .exiting(FadeOut::new().duration_ms(50))
                .child(Node::new().child(Node::new().exiting(ScaleOut::new().duration_ms(300))))
        }))
    });
    let on = out.get().expect("signal");
    let card = h.items()[0];
    h.set(on, false);
    h.frames(10);
    assert_eq!(h.items(), vec![card], "the nested 300 ms exit still runs");
    h.frames(15);
    assert!(h.items().is_empty());
}

#[test]
fn for_keyed_exiting_row_keeps_its_position() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let rows = Signal::new(vec![1u32, 2, 3]);
        cap.set(Some(rows));
        container(Presence::for_keyed(PresenceMode::Sync, rows, |r: &u32| *r, |r: u32| {
            Node::new().opacity(r as f32 / 10.0).exiting(SlideOutLeft::new().duration_ms(100))
        }))
    });
    let rows = out.get().expect("signal");
    let before = h.items();
    h.set(rows, vec![1, 3, 4]);
    let during = h.items();
    assert_eq!(&during[..3], &before[..], "row 2 exits in place");
    assert_eq!(during.len(), 4);
    assert!((opacity(h.store(), during[3]) - 0.4).abs() < 1e-6, "row 4 appended");
    h.frames(12);
    let after = h.items();
    assert_eq!(after, vec![before[0], before[2], during[3]]);
}

/// Exiting rows anchor the rows after them: `[1, 2, 3]` → exit 1 → exit 2 → re-enter 1 keeps
/// `[1, 2 (exiting), 3]` instead of moving the exiting 2 to the front.
#[test]
fn a_reentering_row_keeps_the_exiting_row_after_it_in_place() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let rows = Signal::new(vec![1u32, 2, 3]);
        cap.set(Some(rows));
        container(Presence::for_keyed(PresenceMode::Sync, rows, |r: &u32| *r, |r: u32| {
            Node::new().opacity(r as f32 / 10.0).exiting(SlideOutLeft::new().duration_ms(100))
        }))
    });
    let rows = out.get().expect("signal");
    let before = h.items();
    h.set(rows, vec![2, 3]);
    h.frames(2);
    h.set(rows, vec![3]);
    h.frames(2);
    assert_eq!(h.items(), before, "both exit in place");
    h.set(rows, vec![1, 3]);
    assert_eq!(h.items(), before, "1 re-enters ahead of the still-exiting 2");
    h.frames(30);
    assert_eq!(h.items(), vec![before[0], before[2]]);
}

#[test]
fn keyframe_exit_plays_on_animations_and_settles() {
    let fade = AnimationSpec::new("presence-test-out", 100, [KeyframeStep::at(1.0).opacity(0.0)]);
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(EnterExitPreset::keyframes(fade)), MotionPreference::Full);
    let card = h.items()[0];
    h.set(on, false);
    let row = h.store().try_row::<nativeview_motion::Motion>(card).expect("motion row");
    assert!(!row.animations().is_none(), "exit keyframes written to `animations`");
    h.frames(3);
    assert_eq!(h.items(), vec![card]);
    h.frames(12);
    assert!(h.items().is_empty());
}

#[test]
fn reentry_after_settle_before_removal_returns() {
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(FadeOut::new().duration_ms(50)), MotionPreference::Full);
    let card = h.items()[0];
    h.frames(30);
    h.set(on, false);
    let token = read_presence_motion(h.store(), card).and_then(|p| p.exiting).expect("exiting");
    for _ in 0..10 {
        h.tick(1.0 / 60.0);
    }
    assert!(!nativeview_motion::is_exit_pending(token), "the hook reported the exit");
    assert_eq!(h.published_opacity(card), Some(0.0), "exit pose held until removal");
    // The key comes back in the same reconcile that would remove the child.
    h.set(on, true);
    assert_eq!(h.items(), vec![card]);
    h.frames(30);
    assert_eq!(h.items(), vec![card]);
    assert_eq!(h.published_opacity(card), None, "returned to the authored opacity");
}

#[test]
fn steady_exit_ticks_allocate_nothing() {
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(FadeOut::new().spring(SpringSpec::gentle())), MotionPreference::Full);
    h.frames(30);
    h.set(on, false);
    h.tick(1.0 / 60.0);
    h.tick(1.0 / 60.0);
    let ((), allocs) = nativeview_test_support::count_allocs(|| {
        for _ in 0..8 {
            h.tick(1.0 / 60.0);
        }
    });
    assert_eq!(allocs, 0, "exit ticks + publishes allocate");
    assert_eq!(h.items().len(), 1, "still exiting");
}

#[test]
fn disposing_presence_mid_exit_forgets_its_exits() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let outer = Signal::new(true);
        let on = Signal::new(true);
        cap.set(Some((outer, on)));
        container(nativeview_view::Show::new(outer, move || {
            Presence::show(PresenceMode::Sync, on, || Node::new().exiting(FadeOut::new().duration_ms(500)))
        }))
    });
    let (outer, on) = out.get().expect("signals");
    let card = h.items()[0];
    h.set(on, false);
    let token = read_presence_motion(h.store(), card).and_then(|p| p.exiting).expect("exiting");
    assert!(nativeview_motion::is_exit_pending(token));
    h.set(outer, false);
    assert!(h.items().is_empty());
    assert!(!nativeview_motion::is_exit_pending(token), "no listener outlives its Presence");
}

fn rows_harness(exit_ms: fn(u32) -> u32) -> (Harness, Signal<Vec<u32>>) {
    let (cap, out) = slot();
    let h = Harness::new(MotionPreference::Full, move || {
        let rows = Signal::new(vec![1u32, 2, 3]);
        cap.set(Some(rows));
        container(Presence::for_keyed(PresenceMode::Sync, rows, |r: &u32| *r, move |r: u32| {
            Node::new().opacity(r as f32 / 10.0).exiting(FadeOut::new().duration_ms(exit_ms(r)))
        }))
    });
    (h, out.get().expect("signal"))
}

#[test]
fn for_keyed_row_following_an_exiting_row_keeps_its_place() {
    let (mut h, rows) = rows_harness(|_| 100);
    let before = h.items();
    h.set(rows, vec![1, 3]);
    h.set(rows, vec![3]);
    assert_eq!(h.items(), before, "row 2 stays after row 1 once row 1 exits too");
    h.frames(12);
    assert_eq!(h.items(), vec![before[2]]);
}

#[test]
fn for_keyed_exiting_row_keeps_its_place_after_its_anchor_is_removed() {
    let (mut h, rows) = rows_harness(|r| if r == 1 { 50 } else { 400 });
    let before = h.items();
    h.set(rows, vec![1, 3]);
    h.set(rows, vec![3]);
    h.frames(6);
    assert_eq!(h.items(), vec![before[1], before[2]], "row 1 removed, row 2 still before row 3");
    h.set(rows, vec![3, 4]);
    assert_eq!(&h.items()[..2], &[before[1], before[2]]);
}

#[test]
fn for_keyed_skips_duplicate_keys() {
    let (mut h, rows) = rows_harness(|_| 100);
    h.set(rows, vec![1, 1, 2, 3, 2]);
    assert_eq!(h.items().len(), 3);
}

#[test]
fn pop_layout_pins_a_root_mounted_after_the_child_once_it_is_laid_out() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        let inner = Signal::new(false);
        cap.set(Some((on, inner)));
        container(Presence::show(PresenceMode::PopLayout, on, move || {
            nativeview_view::Show::new(inner, || Node::new().exiting(FadeOut::new().duration_ms(100)))
        }))
    });
    let (on, inner) = out.get().expect("signals");
    h.set(inner, true);
    let card = h.items()[0];
    let parent = h.store().children(NodeId::ROOT)[0];
    h.surface.set_node_rect(parent, LayoutRect { x: 10.0, y: 20.0, width: 300.0, height: 200.0 });
    h.reconcile();
    h.set(on, false);
    let position = |h: &Harness| h.store().try_row::<Layout>(card).map_or(Position::Static, |l| l.position());
    assert_eq!(position(&h), Position::Static, "no rect known yet");
    h.surface.set_node_rect(card, LayoutRect { x: 30.0, y: 60.0, width: 120.0, height: 40.0 });
    h.reconcile();
    let l = h.store().try_row::<Layout>(card).expect("layout row");
    assert_eq!(l.position(), Position::Absolute, "pinned at its first reported rect");
    assert_eq!((l.inset_left(), l.inset_top()), (Length::points(20.0), Length::points(40.0)));
    h.set(on, true);
    assert_eq!(position(&h), Position::Static, "flow restored");
}

#[test]
fn exiting_with_builds_the_exit_when_it_begins() {
    let (cap, out) = slot();
    let distance = Rc::new(Cell::new(10.0f32));
    let d = Rc::clone(&distance);
    let mut h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        cap.set(Some(on));
        container(Presence::show(PresenceMode::Sync, on, move || {
            let d = Rc::clone(&d);
            Node::new().exiting_with(move || Some(SlideOutLeft::by(d.get()).duration_ms(100).into()))
        }))
    });
    let on = out.get().expect("signal");
    let card = h.items()[0];
    distance.set(42.0);
    h.set(on, false);
    let (pose, _) = read_presence_motion(h.store(), card).and_then(|p| p.exit).expect("exit pose written at exit");
    assert_eq!(pose.transform.map(|t| t.translate_x), Some(-42.0), "built with the state at exit time");
    h.frames(12);
    assert!(h.items().is_empty());
}

#[test]
fn exiting_with_none_leaves_the_node_and_unmounts_at_once() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        cap.set(Some(on));
        container(Presence::show(PresenceMode::Sync, on, || Node::new().exiting_with(|| None)))
    });
    let on = out.get().expect("signal");
    h.set(on, false);
    h.reconcile();
    assert!(h.items().is_empty());
}

#[test]
fn exit_settled_by_the_hook_asks_the_surface_for_work() {
    let (mut h, on) = show_harness(PresenceMode::Sync, Some(FadeOut::new().duration_ms(100)), MotionPreference::Full);
    let card = h.items()[0];
    h.set(on, false);
    let waker = std::task::Waker::noop();
    // A host reconciles only when the surface reports work (`poll_work`), as `libnv_runtime` does.
    for _ in 0..30 {
        h.tick(1.0 / 60.0);
        if h.surface.poll_work(waker) {
            h.reconcile();
        }
    }
    assert!(!h.store().is_live(card), "the settled exit's unmount reached the surface");
}

#[test]
fn noop_reconcile_allocates_nothing_and_leaves_children_unchanged() {
    let (cap, out) = slot();
    let mut h = Harness::new(MotionPreference::Full, move || {
        let tick = Signal::new(0u32);
        cap.set(Some(tick));
        container(Presence::show(
            PresenceMode::Sync,
            move || {
                let _ = tick.get();
                true
            },
            || Node::new().exiting(FadeOut::new().duration_ms(100)),
        ))
    });
    let tick = out.get().expect("signal");
    let before = h.items();
    // Warm reactive & effect scratch buffers once before measuring.
    h.set(tick, 1);
    assert_eq!(h.items(), before);

    let ((), allocs) = nativeview_test_support::count_allocs(|| {
        h.surface.in_root_scope(|| tick.set(2));
        let changes = h.surface.reconcile(FrameId(99));
        assert!(changes.created.is_empty() && changes.removed.is_empty() && changes.touched.is_empty());
    });
    assert_eq!(allocs, 0, "no-op Presence reconcile must allocate 0 times (got {allocs})");
    assert_eq!(h.items(), before);
}

#[test]
fn parent_variants_stagger_unique_roots_and_preserve_explicit_children() {
    let h = Harness::new(MotionPreference::Full, || {
        let rows = Signal::new(vec![1u32, 1, 2, 3]);
        container(Presence::for_keyed(PresenceMode::Sync, rows, |n: &u32| *n, |n| {
            if n == 2 { Node::new().entering(FadeIn::new().delay_ms(5)) } else { Node::new() }
        }).variants(FadeIn::new().delay_ms(10), FadeOut::new())
          .stagger_children(nativeview_motion::StaggerSpec::new(25)))
    });
    let items = h.items();
    assert_eq!(items.len(), 3);
    for (node, delay) in items.into_iter().zip([10, 30, 60]) {
        let motion = read_presence_motion(h.store(), node).unwrap();
        assert_eq!(motion.enter.unwrap().delay_ms.0, delay);
        assert!(motion.exit.is_some());
    }
}
