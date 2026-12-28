//! Compiling gestures: flags, derived `touch-action`, graph layout, limits and validation.

use nativeview_gestures::{
    CustomConfig, EdgeSwipeRecognizer, GestureGraphRes, GestureHandle, GestureNodeFlags as F,
    GestureSpec, GestureTable, GraphError, LongPressConfig, MAX_GRAPH_LEAVES, NO_PARENT,
    NodeGestures, OffsetRange, PanConfig, PinchConfig, PointerFilter, PointerKinds, Recognizer,
    RecognizerKindId, RelationKind, RotateConfig, ScreenEdge, SwipeConfig, SwipeDirection,
    TapConfig, TreePriority, derived_touch_action,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
use nativeview_tables::tables::TouchAction;

fn flags(g: impl Into<GestureSpec>) -> F {
    g.into().compile().expect("compiles").flags
}

#[test]
fn flags_summarize_every_recognizer_kind() {
    assert_eq!(flags(TapConfig::new()), F::HAS_TAP | F::AUTO_TOUCH_ACTION);
    assert_eq!(
        flags(TapConfig::new().count(2)),
        F::HAS_MULTI_TAP | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(LongPressConfig::new()),
        F::HAS_LONG_PRESS | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(PanConfig::free()),
        F::HAS_PAN_X | F::HAS_PAN_Y | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(PanConfig::horizontal()),
        F::HAS_PAN_X | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(PanConfig::vertical()),
        F::HAS_PAN_Y | F::AUTO_TOUCH_ACTION
    );
    // A fail offset alone restricts the pan to the other axis.
    assert_eq!(
        flags(PanConfig::new().fail_offset_y(OffsetRange::symmetric(5.0))),
        F::HAS_PAN_X | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(SwipeConfig::new(SwipeDirection::LEFT)),
        F::HAS_SWIPE_X | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(SwipeConfig::new(SwipeDirection::UP | SwipeDirection::RIGHT)),
        F::HAS_SWIPE_X | F::HAS_SWIPE_Y | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(PinchConfig::new()),
        F::HAS_PINCH | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(RotateConfig::new()),
        F::HAS_ROTATE | F::AUTO_TOUCH_ACTION
    );
    assert_eq!(
        flags(EdgeSwipeRecognizer::config(ScreenEdge::LEFT, 0.0, 0.0)),
        F::HAS_MANUAL | F::AUTO_TOUCH_ACTION
    );
    let all = NodeGestures::new()
        .gesture(TapConfig::new())
        .high_priority_gesture(LongPressConfig::new())
        .simultaneous_gesture(PinchConfig::new())
        .manual_touch_action()
        .compile()
        .unwrap();
    assert_eq!(
        all.flags,
        F::HAS_TAP | F::HAS_LONG_PRESS | F::HAS_PINCH | F::HIGH_PRIORITY | F::SIMULTANEOUS_TREE
    );
}

#[test]
fn derived_touch_action_keeps_unclaimed_scrolling_native() {
    let ta = |g: NodeGestures| derived_touch_action(g.compile().unwrap().flags);
    assert_eq!(
        ta(NodeGestures::new().gesture(PanConfig::horizontal())),
        TouchAction::PAN_Y
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(SwipeConfig::new(SwipeDirection::HORIZONTAL))),
        TouchAction::PAN_Y
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(PanConfig::vertical())),
        TouchAction::PAN_X
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(SwipeConfig::new(SwipeDirection::DOWN))),
        TouchAction::PAN_X
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(PanConfig::free())),
        TouchAction::NONE
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(PinchConfig::new())),
        TouchAction::NONE
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(RotateConfig::new())),
        TouchAction::NONE
    );
    assert_eq!(
        ta(NodeGestures::new().gesture(GestureSpec::manual(Default::default()))),
        TouchAction::NONE
    );
    // A horizontal swipe plus a vertical pan claim both axes.
    assert_eq!(
        ta(NodeGestures::new()
            .gesture(PanConfig::vertical())
            .gesture(SwipeConfig::new(SwipeDirection::LEFT))),
        TouchAction::NONE
    );
    // Taps and long presses only: scrolling stays native, double-tap zoom goes.
    let taps = ta(NodeGestures::new()
        .gesture(TapConfig::new().count(2))
        .gesture(LongPressConfig::new()));
    assert_eq!(taps, TouchAction::MANIPULATION);
    assert!(!taps.contains(TouchAction::DOUBLE_TAP_ZOOM));
    assert_eq!(
        ta(NodeGestures::new()
            .gesture(TapConfig::new())
            .gesture(PanConfig::horizontal())),
        TouchAction::PAN_Y
    );
    // Opting out, or no recognizers at all, leaves `auto`.
    assert_eq!(
        ta(NodeGestures::new()
            .gesture(PanConfig::free())
            .manual_touch_action()),
        TouchAction::AUTO
    );
    assert_eq!(
        derived_touch_action(F::AUTO_TOUCH_ACTION | F::HIGH_PRIORITY),
        TouchAction::AUTO
    );
}

#[test]
fn the_graph_lays_out_groups_leaves_and_relations() {
    let (h1, h2) = (GestureHandle::new(), GestureHandle::new());
    let pan = PanConfig::new()
        .active_offset_x(OffsetRange::symmetric(12.0))
        .fail_offset_y((-6.0..=6.0).into())
        .min_pointers(1)
        .max_pointers(2);
    let c = NodeGestures::new()
        .gesture(
            GestureSpec::exclusive([
                GestureSpec::tap(TapConfig::new().count(2)),
                GestureSpec::tap(TapConfig::new()),
            ])
            .handle(h1),
        )
        .high_priority_gesture(
            GestureSpec::pan(pan)
                .require_to_fail(h2)
                .simultaneous_with(h1),
        )
        .compile()
        .unwrap();
    let v = c.view().unwrap();
    assert_eq!(
        (v.leaf_count(), v.group_count(), v.relation_count()),
        (3, 2, 2)
    );
    let root = v.group(0).unwrap();
    assert!(
        root.implicit && root.parent.is_none(),
        "several gestures share an implicit race root"
    );
    let excl = v.group(1).unwrap();
    assert_eq!((excl.parent.raw(), excl.position, excl.implicit), (0, 0, false));
    let leaves: Vec<_> = v.leaves().collect();
    assert_eq!(
        leaves[0].recognizer,
        Recognizer::Tap(TapConfig::new().count(2))
    );
    assert_eq!(
        (leaves[0].parent.raw(), leaves[0].position, leaves[0].handle),
        (1, 0, h1),
        "a group handle names its leaves"
    );
    assert_eq!(
        (leaves[1].parent.raw(), leaves[1].position, leaves[1].handle),
        (1, 1, h1)
    );
    assert_eq!(
        leaves[2].recognizer,
        Recognizer::Pan(pan),
        "every pan field round-trips"
    );
    assert_eq!(
        (leaves[2].parent.raw(), leaves[2].position, leaves[2].priority),
        (0, 1, TreePriority::High)
    );
    let rels: Vec<_> = v
        .relations()
        .map(|r| (r.source, r.kind, r.target))
        .collect();
    assert_eq!(
        rels,
        [
            (2, RelationKind::RequireToFail, h2),
            (2, RelationKind::SimultaneousWith, h1)
        ]
    );
    // One gesture is its own root.
    let single = GestureSpec::tap(TapConfig::new()).compile().unwrap();
    assert_eq!(
        (
            single.view().unwrap().group_count(),
            single.view().unwrap().leaf(0).unwrap().parent.raw()
        ),
        (0, NO_PARENT)
    );
}

#[test]
fn every_recognizer_round_trips_through_the_graph() {
    let custom = CustomConfig {
        kind_id: RecognizerKindId::of("test.kind"),
        params: [1, 2, u32::MAX, 0],
        pointers: PointerFilter::DEFAULT,
    };
    let all = [
        Recognizer::Tap(
            TapConfig::new()
                .count(3)
                .max_delay_ms(250)
                .max_duration_ms(400)
                .max_distance_dp(5.0),
        ),
        Recognizer::LongPress(
            LongPressConfig::new()
                .min_duration_ms(800)
                .max_distance_dp(3.0)
                .min_pointers(2),
        ),
        Recognizer::Pan(
            PanConfig::new()
                .activate_after_long_press_ms(200)
                .manual_activation(true)
                .min_distance_dp(4.0),
        ),
        Recognizer::Pan(
            PanConfig::new()
                .active_offset_y(OffsetRange::from(20.0))
                .fail_offset_x(OffsetRange::from(-3.0)),
        ),
        Recognizer::Swipe(
            SwipeConfig::new(SwipeDirection::VERTICAL)
                .min_velocity_dp_s(800.0)
                .min_distance_dp(30.0)
                .max_duration_ms(200),
        ),
        Recognizer::Pinch(PinchConfig {
            min_span_dp: 12.0,
            scale_slop: 0.1,
            allow_trackpad: false,
        }),
        Recognizer::Rotate(RotateConfig {
            min_span_dp: 10.0,
            rotation_slop_rad: 0.2,
            allow_trackpad: true,
        }),
        Recognizer::Manual(Default::default()),
        Recognizer::Custom(custom),
    ];
    let spec = GestureSpec::simultaneous(all.iter().map(|r| match *r {
        Recognizer::Tap(c) => GestureSpec::tap(c),
        Recognizer::LongPress(c) => GestureSpec::long_press(c),
        Recognizer::Pan(c) => GestureSpec::pan(c),
        Recognizer::Swipe(c) => GestureSpec::swipe(c),
        Recognizer::Pinch(c) => GestureSpec::pinch(c),
        Recognizer::Rotate(c) => GestureSpec::rotate(c),
        Recognizer::Manual(c) => GestureSpec::manual(c),
        Recognizer::Custom(c) => GestureSpec::custom(c),
    }));
    let c = spec.compile().unwrap();
    let decoded: Vec<_> = c.view().unwrap().leaves().map(|l| l.recognizer).collect();
    assert_eq!(decoded, all);
    // RNGH's single-number offsets: `p >= 0` is `(-inf, p]`, `p < 0` is `[p, inf)`.
    assert_eq!(
        OffsetRange::from(20.0),
        OffsetRange::new(f32::NEG_INFINITY, 20.0)
    );
    assert_eq!(
        OffsetRange::from(-3.0),
        OffsetRange::new(-3.0, f32::INFINITY)
    );
}

#[test]
fn invalid_gestures_do_not_compile() {
    assert_eq!(NodeGestures::new().compile(), Err(GraphError::Empty));
    assert_eq!(GestureSpec::race([]).compile(), Err(GraphError::EmptyGroup));
    let many = GestureSpec::simultaneous(
        (0..=MAX_GRAPH_LEAVES).map(|_| GestureSpec::tap(TapConfig::new())),
    );
    assert_eq!(many.compile(), Err(GraphError::TooManyLeaves));
    let deep = (0..17).fold(GestureSpec::tap(TapConfig::new()), |g, _| {
        GestureSpec::race([g])
    });
    assert_eq!(deep.compile(), Err(GraphError::TooManyGroups));
    let rels = (0..17).fold(GestureSpec::tap(TapConfig::new()), |g, _| {
        g.blocks(GestureHandle::new())
    });
    assert_eq!(rels.compile(), Err(GraphError::TooManyRelations));
    let bad = [
        GestureSpec::tap(TapConfig::new().max_distance_dp(f32::NAN)),
        GestureSpec::tap(TapConfig::new().count(0)),
        GestureSpec::long_press(LongPressConfig::new().max_distance_dp(-1.0)),
        GestureSpec::pan(PanConfig::new().active_offset_x(OffsetRange::new(5.0, 10.0))),
        GestureSpec::pan(PanConfig::new().min_pointers(3).max_pointers(2)),
        GestureSpec::pan(PanConfig::new().max_pointers(11)),
        GestureSpec::pan(PanConfig::new().activate_after_long_press_ms(0)),
        GestureSpec::swipe(SwipeConfig::new(SwipeDirection::empty())),
        GestureSpec::pinch(PinchConfig {
            scale_slop: f32::INFINITY,
            ..PinchConfig::new()
        }),
        GestureSpec::custom(CustomConfig {
            kind_id: RecognizerKindId(0),
            params: [0; 4],
            pointers: PointerFilter::DEFAULT,
        }),
    ];
    for (i, g) in bad.into_iter().enumerate() {
        assert_eq!(
            GestureSpec::simultaneous([GestureSpec::tap(TapConfig::new()), g]).compile(),
            Err(GraphError::InvalidRecognizer { slot: 1 }),
            "case {i}"
        );
    }
    // A relation to the absent handle is dropped, not stored.
    let c = GestureSpec::tap(TapConfig::new())
        .blocks(GestureHandle::NONE)
        .compile()
        .unwrap();
    assert_eq!(c.view().unwrap().relation_count(), 0);
}

#[test]
fn ingress_validation_rejects_corrupt_words() {
    let good = GestureSpec::exclusive([
        GestureSpec::tap(TapConfig::new()),
        GestureSpec::pan(PanConfig::horizontal()),
    ])
    .blocks(GestureHandle::new())
    .compile()
    .unwrap()
    .graph
    .unwrap();
    let w = good.words().to_vec();
    assert!(<GestureGraphRes as FlatResource>::validate(&w));
    let corrupt = |f: &dyn Fn(&mut Vec<u32>)| {
        let mut c = w.clone();
        f(&mut c);
        <GestureGraphRes as FlatResource>::validate(&c)
    };
    // Header: magic, counts, length.
    assert!(!corrupt(&|c| c[0] ^= 1));
    assert!(!corrupt(&|c| c[1] |= 1 << 24));
    assert!(!corrupt(&|c| c[1] += 1));
    assert!(!corrupt(&|c| c.truncate(c.len() - 1)));
    assert!(!corrupt(&|c| c.push(0)));
    assert!(!<GestureGraphRes as FlatResource>::validate(&[]));
    // Group: bad op, parent not before it.
    assert!(!corrupt(&|c| c[2] = 9));
    assert!(
        !corrupt(&|c| c[2] &= !0xFF00),
        "the root group's parent is itself"
    );
    // Leaf: unknown kind, stray filter bits, NaN parameter, a second root.
    let leaf = 3;
    assert!(!corrupt(&|c| c[leaf] = (c[leaf] & !0xFF) | 99));
    assert!(!corrupt(&|c| c[leaf + 2] = 0));
    assert!(!corrupt(&|c| c[leaf + 3 + 3] = f32::NAN.to_bits()));
    assert!(!corrupt(&|c| c[leaf] |= 0xFF << 16));
    assert!(!corrupt(&|c| c[leaf] = (c[leaf] & !(0xFF << 8)) | (7 << 8)));
    // Relation: unknown kind, absent target, source out of range, stray bits.
    let rel = w.len() - 2;
    assert!(!corrupt(&|c| c[rel] |= 9 << 8));
    assert!(!corrupt(&|c| c[rel + 1] = 0));
    assert!(!corrupt(&|c| c[rel] |= 5));
    assert!(!corrupt(&|c| c[rel] |= 1 << 20));
    assert!(GestureGraphRes::from_words(w.clone()).is_some());
    assert!(GestureGraphRes::from_words(vec![0u32; 4]).is_none());
}

#[test]
fn ingress_validation_rejects_malformed_child_positions() {
    let words = |g: GestureSpec| g.compile().unwrap().graph.unwrap().words().to_vec();
    let valid = |w: &[u32]| <GestureGraphRes as FlatResource>::validate(w);
    // One group (word 2), two leaves of 15 words (3.., 18..).
    let w = words(GestureSpec::exclusive([
        GestureSpec::tap(TapConfig::new()),
        GestureSpec::tap(TapConfig::new().count(2)),
    ]));
    let with = |at: usize, position: u32| {
        let mut c = w.clone();
        c[at] = (c[at] & 0x00FF_FFFF) | position << 24;
        c
    };
    assert!(valid(&w));
    assert!(!valid(&with(18, 16)), "a position past the leaf limit");
    assert!(!valid(&with(18, 0xFF)), "a position no shift can address");
    assert!(!valid(&with(18, 0)), "two children at one position");
    assert!(!valid(&with(18, 2)), "a gap in the positions");
    let mut swapped = with(3, 1);
    swapped[18] &= 0x00FF_FFFF;
    assert!(valid(&swapped), "any order of contiguous positions");
    let mut implicit = w.clone();
    implicit[2] |= 1 << 24;
    assert!(
        !valid(&implicit),
        "only the root race of several gestures is implicit"
    );
    let roots = NodeGestures::new()
        .gesture(TapConfig::new())
        .gesture(PanConfig::free())
        .compile()
        .unwrap();
    assert!(
        valid(roots.graph.unwrap().words()),
        "the implicit root race"
    );
    // A single-leaf root sits at position 0.
    let mut single = words(GestureSpec::tap(TapConfig::new()));
    assert!(valid(&single));
    single[2] |= 1 << 24;
    assert!(!valid(&single));
    // An empty group: re-parent the nested group's leaves to the root.
    let mut nested = words(GestureSpec::exclusive([
        GestureSpec::tap(TapConfig::new()),
        GestureSpec::simultaneous([
            GestureSpec::pan(PanConfig::free()),
            GestureSpec::pinch(PinchConfig::new()),
        ]),
    ]));
    assert!(valid(&nested));
    // Groups at 2..4, leaves at 4.., 19.., 34...
    for (at, position) in [(19, 2u32), (34, 3)] {
        nested[at] = (nested[at] & 0x0000_FFFF) | position << 24;
    }
    assert!(!valid(&nested), "group 1 lost its children");
}

#[test]
fn mouse_only_gestures_leave_touch_scrolling_alone() {
    let ta = |g: NodeGestures| derived_touch_action(g.compile().unwrap().flags);
    let mouse_pan = PanConfig::free().pointer_kinds(PointerKinds::MOUSE);
    assert_eq!(
        ta(NodeGestures::new().gesture(mouse_pan)),
        TouchAction::AUTO
    );
    assert_eq!(
        ta(NodeGestures::new()
            .gesture(mouse_pan)
            .gesture(TapConfig::new())),
        TouchAction::MANIPULATION,
        "only the touch tap claims anything"
    );
    let pen_swipe = SwipeConfig::new(SwipeDirection::HORIZONTAL).pointer_kinds(PointerKinds::PEN);
    assert_eq!(
        ta(NodeGestures::new().gesture(pen_swipe)),
        TouchAction::AUTO
    );
}

#[test]
fn a_minimum_distance_lets_an_offset_pan_activate_on_either_axis() {
    let pan = PanConfig::new()
        .active_offset_x(OffsetRange::symmetric(10.0))
        .min_distance_dp(20.0);
    assert_eq!(pan.axes(), (true, true));
    assert_eq!(
        derived_touch_action(NodeGestures::new().gesture(pan).compile().unwrap().flags),
        TouchAction::NONE
    );
    assert_eq!(
        PanConfig::horizontal().min_distance_dp(20.0).axes(),
        (true, false),
        "the fail offset still rules y out"
    );
    assert_eq!(PanConfig::horizontal().axes(), (true, false));
}

#[test]
fn the_table_stores_two_words_and_a_shared_resource() {
    assert_eq!(
        <GestureTable as nativeview_store::NvTable>::DESC
            .defaults
            .len(),
        2
    );
    let compiled = GestureSpec::pinch(PinchConfig::new()).compile().unwrap();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let (a, b, plain) = (tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[a, b, plain]);
    compiled.write(&mut tx, a);
    compiled.write(&mut tx, b);
    tx.commit_into(&mut ChangeSet::default());
    let (ra, rb) = (store.row::<GestureTable>(a), store.row::<GestureTable>(b));
    assert_eq!(ra.flags(), compiled.flags);
    assert_eq!(
        ra.graph(),
        rb.graph(),
        "identical graphs dedup to one resource"
    );
    let view = store.resource::<GestureGraphRes>(ra.graph()).unwrap();
    assert_eq!(view, compiled.view().unwrap());
    assert!(
        store.try_row::<GestureTable>(plain).is_none(),
        "nodes without gestures pay nothing"
    );
    let mut tx = store.tx();
    tx.detach::<GestureTable>(a);
    tx.commit_into(&mut ChangeSet::default());
    assert!(store.try_row::<GestureTable>(a).is_none());
}

#[test]
fn handles_and_kind_ids_are_stable_identities() {
    let (a, b) = (GestureHandle::new(), GestureHandle::new());
    assert!(a != b && !a.is_none() && !b.is_none());
    assert_eq!(GestureHandle::from_raw(a.raw()), a);
    assert!(GestureHandle::NONE.is_none());
    const K: RecognizerKindId = RecognizerKindId::of("my_crate.circle");
    assert_eq!(K, RecognizerKindId::of("my_crate.circle"));
    assert_ne!(K, RecognizerKindId::of("my_crate.square"));
    assert_ne!(
        EdgeSwipeRecognizer::KIND,
        nativeview_gestures::TwoFingerTapRecognizer::KIND
    );
}
