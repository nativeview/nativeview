//! Cross-node `GestureHandle` relations, node removal mid-gesture, window blur, host takeovers
//! and pool limits.

use nativeview_abi::NV_POINTER_ID_ALL;
use nativeview_engine::ext::gesture::PointerPhase as Ph;
use nativeview_engine::tracker::PointerType;
use nativeview_gestures::{
    GestureHandle, GestureSpec, GestureState, LongPressConfig, MAX_ATTACHED_NODES,
    MAX_GRAPH_LEAVES, NodeGestures, OffsetRange, PanConfig, PinchConfig, TapConfig,
};
use nativeview_store::{ChangeSet, NodeId};

use super::fixture::{Cancel, Direct, Down, Fx, Move, P, Up};

#[test]
fn simultaneous_with_lets_an_ancestor_pan_run_with_the_inner_one() {
    let mut f = Fx::new();
    let h = GestureHandle::new();
    f.one(f.inner, GestureSpec::pan(PanConfig::free()).handle(h));
    f.one(
        f.outer,
        GestureSpec::pan(PanConfig::free()).simultaneous_with(h),
    );
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.touch(Move, 1, 16, 530.0, 400.0);
    let active: Vec<_> = f
        .take()
        .iter()
        .filter(|(.., e)| e.common().phase == P::Active)
        .map(|(n, ..)| *n)
        .collect();
    assert_eq!(active, [f.inner, f.outer]);
}

#[test]
fn require_to_fail_delays_a_tap_until_the_other_gesture_fails() {
    let mut f = Fx::new();
    let double = GestureHandle::new();
    f.one(
        f.outer,
        GestureSpec::tap(TapConfig::new().count(2)).handle(double),
    );
    f.one(
        f.inner,
        GestureSpec::tap(TapConfig::new()).require_to_fail(double),
    );
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.touch(Up, 1, 40, 500.0, 400.0);
    assert!(
        !f.take()
            .iter()
            .any(|(n, _, e)| *n == f.inner && e.common().phase == P::End),
        "the inner tap waits"
    );
    f.tick(1_000);
    f.tick(1_300);
    let log = f.take();
    let phases: Vec<_> = log
        .iter()
        .map(|(n, s, e)| (*n == f.inner, *s, e.common().phase))
        .collect();
    assert_eq!(
        phases,
        [
            (false, 0, P::Failed),
            (true, 0, P::Active),
            (true, 0, P::End)
        ]
    );
    // A double tap instead fails the waiting tap.
    f.touch(Down, 1, 2_000, 500.0, 400.0);
    f.touch(Up, 1, 2_040, 500.0, 400.0);
    f.touch(Down, 1, 2_100, 500.0, 400.0);
    f.touch(Up, 1, 2_140, 500.0, 400.0);
    let log = f.take();
    assert!(
        log.iter()
            .any(|(n, _, e)| *n == f.outer && e.common().phase == P::End)
    );
    assert!(
        log.iter()
            .any(|(n, _, e)| *n == f.inner && e.common().phase == P::Failed)
    );
    assert!(
        !log.iter()
            .any(|(n, _, e)| *n == f.inner && e.common().phase == P::End)
    );
}

#[test]
fn blocks_is_require_to_fail_seen_from_the_other_side() {
    let mut f = Fx::new();
    let tap = GestureHandle::new();
    f.one(f.inner, GestureSpec::tap(TapConfig::new()).handle(tap));
    f.one(
        f.outer,
        GestureSpec::tap(TapConfig::new().count(2)).blocks(tap),
    );
    f.touch(Down, 1, 0, 500.0, 400.0);
    f.touch(Up, 1, 40, 500.0, 400.0);
    assert!(
        !f.take()
            .iter()
            .any(|(n, _, e)| *n == f.inner && e.common().phase == P::Active)
    );
    f.tick(1_000);
    f.tick(1_300);
    assert!(
        f.take()
            .iter()
            .any(|(n, _, e)| *n == f.inner && e.common().phase == P::End)
    );
}

#[test]
fn removing_a_node_mid_gesture_cancels_cleanly() {
    let mut d = Direct::new();
    d.set(d.child, NodeGestures::new().gesture(PanConfig::free()));
    d.touch(Ph::Down, 1, 0, [10.0, 10.0], d.child);
    d.touch(Ph::Move, 1, 16, [40.0, 10.0], d.child);
    assert_eq!(d.phases(d.child), [(0, P::Began), (0, P::Active)]);
    assert_eq!(d.engine.attached_nodes(), 1);
    d.remove(d.child);
    d.touch(Ph::Move, 1, 32, [60.0, 10.0], d.child);
    assert_eq!(
        d.phases(d.child),
        [(0, P::Cancelled)],
        "Cancelled, then on_finalize(false)"
    );
    assert_eq!(d.engine.attached_nodes(), 0, "no slot leaks");
    d.touch(Ph::Up, 1, 48, [60.0, 10.0], d.child);
    assert!(d.engine.is_idle());
}

#[test]
fn replacing_the_gestures_mid_gesture_cancels_and_the_next_contact_uses_the_new_ones() {
    let mut d = Direct::new();
    d.set(d.a, NodeGestures::new().gesture(PanConfig::free()));
    d.touch(Ph::Down, 1, 0, [10.0, 10.0], d.a);
    d.touch(Ph::Move, 1, 16, [40.0, 10.0], d.a);
    d.set(d.a, NodeGestures::new().gesture(TapConfig::new()));
    d.touch(Ph::Move, 1, 32, [60.0, 10.0], d.a);
    assert_eq!(
        d.phases(d.a),
        [(0, P::Began), (0, P::Active), (0, P::Cancelled)]
    );
    d.touch(Ph::Up, 1, 48, [60.0, 10.0], d.a);
    d.touch(Ph::Down, 1, 100, [10.0, 10.0], d.a);
    d.touch(Ph::Up, 1, 120, [10.0, 10.0], d.a);
    assert_eq!(
        d.phases(d.a),
        [(0, P::Began), (0, P::Active), (0, P::End)],
        "the tap is in effect"
    );
    // Stripping the gestures cancels too.
    d.set(d.a, NodeGestures::new().gesture(PanConfig::free()));
    d.touch(Ph::Down, 1, 200, [10.0, 10.0], d.a);
    let mut tx = d.store.tx();
    tx.detach::<nativeview_gestures::GestureTable>(d.a);
    tx.commit_into(&mut ChangeSet::default());
    d.touch(Ph::Move, 1, 216, [12.0, 10.0], d.a);
    assert_eq!(d.phases(d.a), [(0, P::Began), (0, P::Cancelled)]);
}

#[test]
fn a_window_blur_cancels_everything_and_idles_the_engine() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pinch(PinchConfig::new()),
            GestureSpec::pan(PanConfig::free()),
        ]),
    );
    f.one(
        f.inner,
        GestureSpec::exclusive([
            GestureSpec::tap(TapConfig::new().count(2)),
            GestureSpec::tap(TapConfig::new()),
        ]),
    );
    // A pinch runs on the canvas while a tap on `inner` waits for its double-tap window.
    f.touch(Down, 1, 0, 500.0, 150.0);
    f.touch(Down, 2, 5, 700.0, 150.0);
    f.touch(Move, 1, 20, 450.0, 150.0);
    f.touch(Move, 2, 21, 750.0, 150.0);
    f.touch(Down, 5, 30, 500.0, 400.0);
    f.touch(Up, 5, 60, 500.0, 400.0);
    f.take();
    assert!(
        !f.scene.gesture_demand(61).is_idle(),
        "the double tap window is open"
    );
    f.touch(Cancel, NV_POINTER_ID_ALL, 70, 0.0, 0.0);
    let log = f.take();
    let mut cancelled: Vec<_> = log
        .iter()
        .filter(|(.., e)| e.common().phase == P::Cancelled)
        .map(|(n, s, _)| (*n, *s))
        .collect();
    cancelled.sort();
    let mut want = vec![(f.canvas, 0), (f.canvas, 1), (f.inner, 0), (f.inner, 1)];
    want.sort();
    assert_eq!(cancelled, want, "{log:?}");
    assert!(log.iter().all(|(.., e)| e.common().phase == P::Cancelled));
    assert!(f.scene.gesture_demand(70).is_idle());
    // Stray samples of the blurred contacts change nothing.
    f.touch(Move, 1, 80, 400.0, 150.0);
    f.touch(Up, 1, 90, 400.0, 150.0);
    assert!(f.take().is_empty());
}

#[test]
fn a_core_scroll_takeover_cancels_the_recognizers_of_that_contact() {
    let mut f = Fx::new();
    // Wide fail range: the pan is still deciding when the list's scroll drag wins at the slop.
    f.one(
        f.row,
        PanConfig::new()
            .active_offset_x(OffsetRange::symmetric(30.0))
            .fail_offset_y(OffsetRange::symmetric(60.0)),
    );
    f.touch(Down, 1, 0, 100.0, 80.0);
    f.touch(Move, 1, 16, 100.0, 60.0);
    assert!(f.scroll_y() > 0.0);
    assert_eq!(f.phases(f.row), [(0, P::Began)]);
    assert!(
        !f.scene.gesture_demand(16).is_idle(),
        "the takeover is applied on the next frame"
    );
    f.tick(20);
    assert_eq!(f.phases(f.row), [(0, P::Cancelled)]);
    f.touch(Move, 1, 32, 160.0, 40.0);
    f.touch(Up, 1, 48, 160.0, 40.0);
    assert!(
        f.phases(f.row).is_empty(),
        "the scrolling contact stays with the scroll view"
    );
}

#[test]
fn deep_trees_attach_at_most_the_pool_capacity() {
    let mut d = Direct::new();
    let mut tx = d.store.tx();
    let mut chain = vec![d.b];
    for _ in 0..MAX_ATTACHED_NODES + 3 {
        let n = tx.create();
        tx.set_children(*chain.last().unwrap(), &[n]);
        chain.push(n);
    }
    tx.commit_into(&mut ChangeSet::default());
    for &n in &chain {
        d.set(n, NodeGestures::new().gesture(TapConfig::new()));
    }
    let leaf: NodeId = *chain.last().unwrap();
    d.touch(Ph::Down, 1, 0, [0.0, 0.0], leaf);
    assert_eq!(
        d.engine.attached_nodes(),
        MAX_ATTACHED_NODES,
        "the innermost nodes attach"
    );
    d.touch(Ph::Up, 1, 20, [0.0, 0.0], leaf);
    let ended: Vec<_> = std::mem::take(&mut d.log)
        .into_iter()
        .filter(|(.., e)| e.common().phase == P::End)
        .map(|(n, ..)| n)
        .collect();
    assert_eq!(ended.len(), 1, "the innermost tap wins: {ended:?}");
    assert_eq!(ended[0], leaf);
    assert!(d.engine.is_idle());
    // More contacts than the table holds are ignored, not a panic.
    for id in 0..12 {
        d.sample(
            Ph::Down,
            PointerType::Touch,
            id,
            100,
            [0.0, 0.0],
            Some(leaf),
        );
    }
    d.sample(
        Ph::Cancel,
        PointerType::Touch,
        NV_POINTER_ID_ALL,
        120,
        [0.0, 0.0],
        None,
    );
    assert!(d.engine.is_idle());
}

/// `(slot, phase)` of `node`'s events, sorted (arbitration order is not part of the contract).
fn sorted(mut p: Vec<(u16, P)>) -> Vec<(u16, P)> {
    p.sort_by_key(|&(s, p)| (s, p as u8));
    p
}

#[test]
fn mutual_require_to_fail_competes_instead_of_deadlocking() {
    let mut f = Fx::new();
    let (a, b) = (GestureHandle::new(), GestureHandle::new());
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pan(PanConfig::free())
                .handle(a)
                .require_to_fail(b),
            GestureSpec::pan(PanConfig::free())
                .handle(b)
                .require_to_fail(a),
        ]),
    );
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.take();
    f.touch(Move, 1, 16, 630.0, 150.0);
    assert_eq!(
        f.phases(f.canvas),
        [(0, P::Active), (1, P::Failed)],
        "the first to activate wins"
    );
    // `blocks` both ways contradicts the same way.
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pan(PanConfig::free()).handle(a).blocks(b),
            GestureSpec::pan(PanConfig::free()).handle(b).blocks(a),
        ]),
    );
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.take();
    f.touch(Move, 1, 16, 630.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Active), (1, P::Failed)]);
}

#[test]
fn a_wait_cycle_breaks_in_evaluation_order() {
    let mut f = Fx::new();
    let (a, b, c) = (
        GestureHandle::new(),
        GestureHandle::new(),
        GestureHandle::new(),
    );
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pan(PanConfig::free())
                .handle(a)
                .require_to_fail(b),
            GestureSpec::pan(PanConfig::free())
                .handle(b)
                .require_to_fail(c),
            GestureSpec::pan(PanConfig::free())
                .handle(c)
                .require_to_fail(a),
        ]),
    );
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.take();
    f.touch(Move, 1, 16, 630.0, 150.0);
    assert_eq!(
        sorted(f.phases(f.canvas)),
        [(0, P::Active), (1, P::Failed), (2, P::Failed)],
        "the first pan wins, the one it waited for and the one waiting for it lose"
    );
    f.touch(Move, 1, 32, 650.0, 150.0);
    f.touch(Up, 1, 48, 650.0, 150.0);
    assert_eq!(f.phases(f.canvas), [(0, P::Update), (0, P::End)]);
    // A cycle that also waits for a gesture still deciding on its own is no deadlock yet.
    let mut f = Fx::new();
    let d = GestureHandle::new();
    f.one(
        f.canvas,
        GestureSpec::simultaneous([
            GestureSpec::pan(PanConfig::free())
                .handle(a)
                .require_to_fail(b),
            GestureSpec::pan(PanConfig::free())
                .handle(b)
                .require_to_fail(c),
            GestureSpec::pan(PanConfig::free())
                .handle(c)
                .require_to_fail(a)
                .require_to_fail(d),
            GestureSpec::long_press(
                LongPressConfig::new()
                    .min_duration_ms(300)
                    .max_distance_dp(100.0),
            )
            .handle(d),
        ]),
    );
    f.touch(Down, 1, 0, 600.0, 150.0);
    f.tick(0);
    f.take();
    f.touch(Move, 1, 16, 630.0, 150.0);
    assert!(
        f.phases(f.canvas).is_empty(),
        "every pan waits while the long press decides"
    );
    f.tick(300);
    assert_eq!(
        sorted(f.phases(f.canvas)),
        [
            (0, P::Failed),
            (1, P::Active),
            (2, P::Failed),
            (3, P::Active)
        ],
        "the long press wins over c, which unblocks b, which beats a"
    );
}

#[test]
fn a_node_detached_from_the_tree_cancels_its_gestures() {
    let mut d = Direct::new();
    d.set(d.child, NodeGestures::new().gesture(PanConfig::free()));
    d.touch(Ph::Down, 1, 0, [10.0, 10.0], d.child);
    d.touch(Ph::Move, 1, 16, [40.0, 10.0], d.child);
    assert_eq!(d.phases(d.child), [(0, P::Began), (0, P::Active)]);
    // `a` (and `child` with it) leaves the tree but stays live.
    let mut tx = d.store.tx();
    tx.set_children(NodeId::ROOT, &[d.b]);
    tx.commit_into(&mut ChangeSet::default());
    assert!(d.store.is_live(d.child) && !d.store.is_connected(d.child));
    d.tick(32);
    assert_eq!(d.phases(d.child), [(0, P::Cancelled)]);
    assert_eq!(d.engine.attached_nodes(), 0);
}

#[test]
fn a_node_attaches_with_all_its_recognizers_or_not_at_all() {
    let mut d = Direct::new();
    let taps = |n: usize| {
        NodeGestures::new().gesture(GestureSpec::simultaneous(
            (0..n).map(|_| GestureSpec::tap(TapConfig::new())),
        ))
    };
    d.set(d.child, taps(MAX_GRAPH_LEAVES));
    d.set(d.a, taps(MAX_GRAPH_LEAVES - 6));
    d.set(NodeId::ROOT, taps(MAX_GRAPH_LEAVES - 6));
    d.touch(Ph::Down, 1, 0, [10.0, 10.0], d.child);
    assert_eq!(
        d.engine.attached_nodes(),
        2,
        "the root's 10 recognizers do not fit the 6 free slots"
    );
    assert_eq!(d.engine.state_of(NodeId::ROOT, 0), None);
    assert_eq!(d.engine.state_of(d.a, 9), Some(GestureState::Began));
    d.touch(Ph::Up, 1, 30, [10.0, 10.0], d.child);
    assert!(d.engine.is_idle());
}
