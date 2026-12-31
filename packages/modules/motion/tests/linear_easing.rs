//! End-to-end `EasingCurve::LinearStops` tests across `nativeview-motion`:
//! - Self-contained trailing stop-pool `FlatResource` wire roundtrip across `Transitions`,
//!   `Animations`, `PresenceMotion`, and `ScrollAnimations`.
//! - Bit-for-bit identical encoding when no `LinearStops` easing is present.
//! - Deduplication of identical stop tables within a single resource (`transition-colors`).
//! - Strict rejection of malformed / truncated / overflow / orphan / non-monotonic wire pools.
//! - Zero-allocation (`CountingAlloc == 0`) repeat decode of `TransitionsView::get`,
//!   `resolve_transition_from_bytes`, `AnimationsView`, `PresenceMotionView`, and
//!   `ScrollAnimationsView`.
//! - Full `tw!("transition-opacity duration-200 ease-[linear(...)]")` execution through
//!   `DeclarativeMotionTickHook` (including mid-flight plateau, overshoot, and reduced motion).

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_abi::NV_COMP_ANIM_CAP_ALL;
use nativeview_engine::{FrameTickHook, ScenePublishOverrides, TickDemand};
use nativeview_motion::{
    register_motion_style_hook, resolve_transition_from_bytes, write_transitions, AnimationSpec,
    Animations, DeclarativeMotionTickHook, EasingCurve, ExitToken, KeyframeStep, KeyframeStop,
    LinearCurve, LinearStop, Motion, MotionPose, PresenceMotion,
    ScrollAnimationSpec, ScrollAnimations, ScrollDrivenProperty, ScrollTimelineSource,
    TransitionProperty, TransitionSpec, Transitions, MAX_LINEAR_STOPS,
};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ValidatedWords};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::tables::{register_core_tables, Visual};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static ALLOC_LOCK: Mutex<()> = Mutex::new(());

fn roundtrip_words<R: FlatResource>(res: &R) -> Vec<u32> {
    let mut words = Vec::new();
    assert!(res.write_words(&mut words), "write_words must succeed");
    assert!(R::validate(&words), "validate must accept written words");
    words
}

fn words_to_ne_bytes(words: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(words.len() * 4);
    for &w in words {
        out.extend_from_slice(&w.to_ne_bytes());
    }
    out
}

#[test]
fn non_linear_resources_stay_bit_for_bit_exact_length() {
    let tr = Transitions::new([TransitionSpec::new(TransitionProperty::Opacity, 200)
        .easing(EasingCurve::CubicBezier(0.4, 0.0, 0.2, 1.0))]);
    let w = roundtrip_words(&tr);
    assert_eq!(w.len(), 1 + 7, "no trailing stop pool for cubic-bezier");

    let pm = PresenceMotion {
        enter: Some(TransitionSpec::new(TransitionProperty::Opacity, 150).easing(EasingCurve::EaseOut)),
        exit: Some((MotionPose::new().opacity(0.0), TransitionSpec::new(TransitionProperty::Opacity, 100))),
        exiting: Some(ExitToken::next()),
        pop_pinned: false,
    };
    let pw = roundtrip_words(&pm);
    assert_eq!(pw.len(), 40, "no trailing stop pool for non-linear PresenceMotion");
    assert_eq!(PresenceMotion::decode_bytes(&words_to_ne_bytes(&pw)), Some(pm));
}

#[test]
fn all_four_motion_flat_resources_roundtrip_linear_stops_and_deduplicate() {
    let curve_a = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, 0.5 25% 75%, 1)").expect("parse plateau"),
    );
    let curve_b = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, -0.1 20%, 1.2 80%, 1)").expect("parse overshoot"),
    );

    // 1. Transitions: 3 specs sharing curve_a deduplicate to ONE 4-stop (8-word) pool entry,
    // plus 1 spec with curve_b (8 words) -> 1 + 4*7 + 16 = 45 words.
    let tr = Transitions::new([
        TransitionSpec::new(TransitionProperty::BackgroundColor, 200).easing(curve_a),
        TransitionSpec::new(TransitionProperty::Color, 200).easing(curve_a),
        TransitionSpec::new(TransitionProperty::BorderColor, 200).easing(curve_a),
        TransitionSpec::new(TransitionProperty::Transform, 300).easing(curve_b),
    ]);
    let tw_words = roundtrip_words(&tr);
    assert_eq!(tw_words.len(), 1 + 4 * 7 + 8 + 8, "identical linear curves must dedup in pool");
    let view = Transitions::view(ValidatedWords::try_new(&tw_words).expect("validated"));
    assert_eq!(view.len(), 4);
    assert_eq!(view.get(0).unwrap().easing, curve_a);
    assert_eq!(view.get(2).unwrap().easing, curve_a);
    assert_eq!(view.get(3).unwrap().easing, curve_b);
    let bytes = words_to_ne_bytes(&tw_words);
    assert_eq!(
        resolve_transition_from_bytes(&bytes, TransitionProperty::Transform).unwrap().easing,
        curve_b
    );
    assert_eq!(
        resolve_transition_from_bytes(&bytes, TransitionProperty::Color).unwrap().easing,
        curve_a
    );

    // 2. Animations: default easing + per-step easing both carry LinearStops.
    let anim = Animations::new([AnimationSpec::new(
        "linear_kf",
        400,
        [
            KeyframeStep::at(0.0).opacity(0.0).easing(curve_b),
            KeyframeStep::at(1.0).opacity(1.0),
        ],
    )
    .easing(curve_a)]);
    let aw = roundtrip_words(&anim);
    let aview = Animations::view(ValidatedWords::try_new(&aw).expect("validated"));
    let spec_view = aview.get(0).expect("spec 0");
    assert_eq!(spec_view.default_easing(), curve_a);
    assert_eq!(spec_view.step_easing(0), curve_b);
    assert_eq!(spec_view.step_easing(1), curve_a);
    let mut copy_buf = Vec::new();
    assert!(nativeview_motion::AnimationsView::copy_validated_bytes_into(
        &words_to_ne_bytes(&aw),
        &mut copy_buf
    ));
    assert_eq!(copy_buf, aw);

    // 3. PresenceMotion: enter + exit both carry LinearStops.
    let pm = PresenceMotion {
        enter: Some(TransitionSpec::new(TransitionProperty::Opacity, 250).easing(curve_a)),
        exit: Some((
            MotionPose::new().opacity(0.0),
            TransitionSpec::new(TransitionProperty::Opacity, 180).easing(curve_b),
        )),
        exiting: Some(ExitToken::next()),
        pop_pinned: true,
    };
    let pw = roundtrip_words(&pm);
    assert_eq!(pw.len(), 40 + 8 + 8);
    let pview = PresenceMotion::view(ValidatedWords::try_new(&pw).expect("validated"));
    assert_eq!(pview.get(), pm);
    assert_eq!(PresenceMotion::decode_bytes(&words_to_ne_bytes(&pw)), Some(pm));

    // 4. ScrollAnimations: stop easing carries LinearStops.
    let sa = ScrollAnimations::new([ScrollAnimationSpec::new(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        [
            KeyframeStop::eased(0.0, 0.0, curve_a),
            KeyframeStop::eased(0.5, 0.6, curve_b),
            KeyframeStop::linear(1.0, 1.0),
        ],
    )]);
    let sw = roundtrip_words(&sa);
    let sview = ScrollAnimations::view(ValidatedWords::try_new(&sw).expect("validated"));
    let s0 = sview.iter().next().expect("scroll spec 0");
    assert_eq!(s0.stop(0).unwrap().easing, curve_a);
    assert_eq!(s0.stop(1).unwrap().easing, curve_b);
    assert_eq!(s0.stop(2).unwrap().easing, EasingCurve::Linear);
}

#[test]
fn flat_resource_validation_rejects_malformed_linear_stop_pools() {
    let curve = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, 0.25 75%, 1)").expect("parse"),
    );
    let tr = Transitions::new([TransitionSpec::new(TransitionProperty::Opacity, 200).easing(curve)]);
    let valid = roundtrip_words(&tr);
    assert_eq!(valid.len(), 1 + 7 + 6);

    // Truncated pool.
    let mut trunc = valid.clone();
    trunc.pop();
    assert!(!Transitions::validate(&trunc), "truncated pool must fail");

    // Orphan trailing words.
    let mut extra = valid.clone();
    extra.extend_from_slice(&[0.0f32.to_bits(), 0.0f32.to_bits()]);
    assert!(!Transitions::validate(&extra), "orphan trailing pool words must fail");

    // Non-zero reserved payload words [2] / [3].
    let mut bad_pad = valid.clone();
    bad_pad[1 + 5] = 1;
    assert!(!Transitions::validate(&bad_pad), "non-zero payload[2] must fail");
    let mut bad_pad2 = valid.clone();
    bad_pad2[1 + 6] = 1;
    assert!(!Transitions::validate(&bad_pad2), "non-zero payload[3] must fail");

    // stop_count < 2.
    let mut too_few = valid.clone();
    too_few[1 + 4] = 1;
    too_few.truncate(1 + 7 + 2);
    assert!(!Transitions::validate(&too_few), "stop_count < 2 must fail");

    // stop_count > MAX_LINEAR_STOPS.
    let mut too_many = valid.clone();
    too_many[1 + 4] = (MAX_LINEAR_STOPS + 1) as u32;
    assert!(!Transitions::validate(&too_many), "stop_count > MAX_LINEAR_STOPS must fail");

    // Offset + count*2 overflow.
    let mut overflow = valid.clone();
    overflow[1 + 3] = u32::MAX;
    assert!(!Transitions::validate(&overflow), "offset overflow must fail");

    // Non-finite input / output.
    let mut nan_out = valid.clone();
    nan_out[1 + 7 + 3] = f32::NAN.to_bits();
    assert!(!Transitions::validate(&nan_out), "NaN stop output must fail");

    // Non-monotonic input.
    let mut non_mono = valid.clone();
    non_mono[1 + 7 + 2] = 0.9f32.to_bits();
    non_mono[1 + 7 + 4] = 0.5f32.to_bits();
    assert!(!Transitions::validate(&non_mono), "non-monotonic stop input must fail");

    // Orphan trailing words on a non-linear resource.
    let plain = Transitions::new([TransitionSpec::new(TransitionProperty::Opacity, 100)]);
    let mut plain_extra = roundtrip_words(&plain);
    plain_extra.extend_from_slice(&[0.0f32.to_bits(), 1.0f32.to_bits()]);
    assert!(!Transitions::validate(&plain_extra), "orphan pool on non-linear resource must fail");
    assert_eq!(
        resolve_transition_from_bytes(&words_to_ne_bytes(&plain_extra), TransitionProperty::Opacity),
        None,
        "resolve_transition_from_bytes must reject orphan trailing bytes on non-linear payloads"
    );
    assert_eq!(
        resolve_transition_from_bytes(&words_to_ne_bytes(&extra), TransitionProperty::Opacity),
        None,
        "resolve_transition_from_bytes must reject orphan trailing bytes on linear payloads"
    );

    // Malformed earlier sibling entry must fail resolve_transition_from_bytes even when a later
    // matching entry is valid.
    let two_tr = Transitions::new([
        TransitionSpec::new(TransitionProperty::Opacity, 150).easing(curve),
        TransitionSpec::new(TransitionProperty::Transform, 250).easing(EasingCurve::EaseOut),
    ]);
    let mut corrupt_sibling = roundtrip_words(&two_tr);
    corrupt_sibling[1 + 5] = 99; // corrupt non-zero reserved payload[2] on entry 0 (Opacity)
    assert!(!Transitions::validate(&corrupt_sibling));
    assert_eq!(
        resolve_transition_from_bytes(
            &words_to_ne_bytes(&corrupt_sibling),
            TransitionProperty::Transform
        ),
        None,
        "resolve_transition_from_bytes must reject payloads with malformed earlier sibling entries"
    );

    // Odd word offsets, sub-slice reuse, shifted reuse, and cross-entry straddles must all fail.
    let curve_a = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, 0.25 40%, 1)").expect("parse a"),
    );
    let curve_b = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, 0.75 60%, 1)").expect("parse b"),
    );
    // 3 specs: [0] -> (0, 3), [1] -> (6, 3), [2] -> reuses (0, 3). Pool = 12 words.
    let multi = Transitions::new([
        TransitionSpec::new(TransitionProperty::Opacity, 100).easing(curve_a),
        TransitionSpec::new(TransitionProperty::Color, 100).easing(curve_b),
        TransitionSpec::new(TransitionProperty::Transform, 100).easing(curve_a),
    ]);
    let multi_valid = roundtrip_words(&multi);
    assert_eq!(multi_valid.len(), 1 + 3 * 7 + 12);
    let entry2_off_idx = 1 + 2 * 7 + 3;
    let entry2_cnt_idx = 1 + 2 * 7 + 4;

    for (label, off, cnt) in [
        ("odd word offset", 1u32, 2u32),
        ("sub-slice prefix of (0,3)", 0, 2),
        ("shifted suffix of (0,3)", 2, 2),
        ("cross-entry straddle across (0,3) and (6,3)", 4, 3),
    ] {
        let mut tampered = multi_valid.clone();
        tampered[entry2_off_idx] = off;
        tampered[entry2_cnt_idx] = cnt;
        assert!(!Transitions::validate(&tampered), "{label} must fail Transitions::validate");
        assert_eq!(
            resolve_transition_from_bytes(&words_to_ne_bytes(&tampered), TransitionProperty::Transform),
            None,
            "{label} must fail resolve_transition_from_bytes"
        );
    }

    // Same odd-offset and sub-slice checks on PresenceMotion::validate & decode_bytes.
    let pm = PresenceMotion {
        enter: Some(TransitionSpec::new(TransitionProperty::Opacity, 200).easing(curve_a)),
        exit: Some((
            MotionPose::new().opacity(0.0),
            TransitionSpec::new(TransitionProperty::Opacity, 200).easing(curve_a),
        )),
        exiting: Some(ExitToken::next()),
        pop_pinned: false,
    };
    let pm_valid = roundtrip_words(&pm);
    let exit_off_idx = 3 + 7 + 3;
    let exit_cnt_idx = 3 + 7 + 4;
    for (label, off, cnt) in [("presence odd offset", 1u32, 2u32), ("presence sub-slice", 0, 2)] {
        let mut tampered = pm_valid.clone();
        tampered[exit_off_idx] = off;
        tampered[exit_cnt_idx] = cnt;
        assert!(!PresenceMotion::validate(&tampered), "{label} must fail PresenceMotion::validate");
        assert_eq!(
            PresenceMotion::decode_bytes(&words_to_ne_bytes(&tampered)),
            None,
            "{label} must fail PresenceMotion::decode_bytes"
        );
    }

    // ScrollAnimationsView::copy_validated_bytes_into must reject oversized byte buffers BEFORE
    // reserving memory (`out.capacity()` stays 0).
    let oversized = vec![0u8; (525_313 + 1) * 4];
    let mut out = Vec::new();
    assert!(!nativeview_motion::ScrollAnimationsView::copy_validated_bytes_into(
        &oversized, &mut out
    ));
    assert!(out.is_empty());
    assert_eq!(out.capacity(), 0, "oversized buffer must be rejected before Vec::reserve");
}

#[test]
fn overflow_linear_stop_pool_validates_in_log_time_and_rejects_mismatched_overflow_reuse() {
    // 100 distinct 3-stop curves exceed INLINE_POOL_ENTRIES (64) and exercise binary search in
    // BOTH inline [0..64) and overflow [64..100) regions on repeated reuse.
    const DISTINCT: usize = 100;
    let curves: Vec<EasingCurve> = (0..DISTINCT)
        .map(|i| {
            let mid = 0.05 + (i as f32) * 0.008;
            EasingCurve::LinearStops(LinearCurve::intern(&[
                LinearStop::new(0.0, 0.0),
                LinearStop::new(0.5, mid),
                LinearStop::new(1.0, 1.0),
            ]))
        })
        .collect();

    let total_stops = DISTINCT * 2;
    let stops: Vec<KeyframeStop> = (0..total_stops)
        .map(|i| {
            let offset = i as f32 / (total_stops - 1) as f32;
            KeyframeStop::eased(offset, offset, curves[i % DISTINCT])
        })
        .collect();

    let sa = ScrollAnimations::new([ScrollAnimationSpec::new(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        stops,
    )]);
    let valid = roundtrip_words(&sa);
    let view = ScrollAnimations::view(ValidatedWords::try_new(&valid).expect("validated"));
    let spec = view.iter().next().expect("scroll spec");
    assert_eq!(spec.stop(0).unwrap().easing, curves[0]);
    assert_eq!(spec.stop(99).unwrap().easing, curves[99]);
    assert_eq!(spec.stop(199).unwrap().easing, curves[99]);

    // Stop 199 (last stop) reuses curve 99 at offset = 99 * 6 = 594, count = 3 inside overflow_entries.
    let stop199_base = 1 + 4 + 199 * 7;
    assert_eq!(valid[stop199_base + 3], (99 * 6) as u32);
    assert_eq!(valid[stop199_base + 4], 3);

    for (label, off, cnt) in [
        ("overflow sub-slice (wrong count)", (99 * 6) as u32, 2u32),
        ("overflow shifted suffix", (99 * 6 + 2) as u32, 2),
        ("overflow cross-entry straddle (98..99)", (98 * 6 + 4) as u32, 3),
        ("overflow odd word offset", (99 * 6 + 1) as u32, 2),
    ] {
        let mut tampered = valid.clone();
        tampered[stop199_base + 3] = off;
        tampered[stop199_base + 4] = cnt;
        assert!(!ScrollAnimations::validate(&tampered), "{label} must be rejected");
    }
}

#[test]
fn repeat_wire_decode_and_evaluation_are_strictly_zero_alloc() {
    let _guard = ALLOC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let curve = EasingCurve::LinearStops(
        LinearCurve::parse_css("linear(0, 0.2 20%, 0.8 60%, 1.1 85%, 1)").expect("parse"),
    );

    let tr = Transitions::new([TransitionSpec::new(TransitionProperty::Opacity, 200).easing(curve)]);
    let tr_words = roundtrip_words(&tr);
    let tr_bytes = words_to_ne_bytes(&tr_words);
    let tr_view = Transitions::view(ValidatedWords::try_new(&tr_words).unwrap());

    let pm = PresenceMotion {
        enter: Some(TransitionSpec::new(TransitionProperty::Opacity, 200).easing(curve)),
        exit: Some((
            MotionPose::new().opacity(0.0),
            TransitionSpec::new(TransitionProperty::Opacity, 150).easing(curve),
        )),
        exiting: Some(ExitToken::next()),
        pop_pinned: false,
    };
    let pm_words = roundtrip_words(&pm);
    let pm_bytes = words_to_ne_bytes(&pm_words);
    let pm_view = PresenceMotion::view(ValidatedWords::try_new(&pm_words).unwrap());

    let sa = ScrollAnimations::new([ScrollAnimationSpec::new(
        ScrollDrivenProperty::Opacity,
        ScrollTimelineSource::nearest_scroll(false),
        [KeyframeStop::eased(0.0, 0.0, curve), KeyframeStop::linear(1.0, 1.0)],
    )]);
    let sa_words = roundtrip_words(&sa);
    let sa_view = ScrollAnimations::view(ValidatedWords::try_new(&sa_words).unwrap());

    // Warm the global pool once before measuring steady-state decode.
    let _ = tr_view.get(0);
    let _ = resolve_transition_from_bytes(&tr_bytes, TransitionProperty::Opacity);
    let _ = pm_view.get();
    let _ = PresenceMotion::decode_bytes(&pm_bytes);
    let _ = sa_view.iter().next().unwrap().evaluate_at(0.5);

    let (sum, allocs) = count_allocs(|| {
        let mut acc = 0.0f32;
        for _ in 0..32 {
            let s = black_box(tr_view).get(0).unwrap();
            acc += s.easing.evaluate(0.4);
            let b = resolve_transition_from_bytes(black_box(&tr_bytes), TransitionProperty::Opacity).unwrap();
            acc += b.easing.evaluate(0.7);
            let p = black_box(pm_view).get().enter.unwrap();
            acc += p.easing.evaluate(0.25);
            let pb = PresenceMotion::decode_bytes(black_box(&pm_bytes)).unwrap().exit.unwrap().1;
            acc += pb.easing.evaluate(0.6);
            acc += black_box(sa_view).iter().next().unwrap().evaluate_at(0.5);
        }
        acc
    });
    assert_eq!(allocs, 0, "steady-state LinearStops wire decode must perform 0 allocs, saw {allocs}");
    assert!(sum.is_finite());
}

#[test]
fn tw_linear_easing_drives_declarative_motion_tick_hook_end_to_end() {
    register_core_tables();
    register_motion_style_hook();
    let theme = ThemeValues::light();
    let env = StyleEnv::default();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tw!("opacity-0 transition-opacity duration-200 ease-[linear(0,_0.5_25%_75%,_1)]")
            .resolve(&theme, &env)
            .apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };

    // Confirm the static linear stops landed in `nv.motion` via `register_motion_style_hook`.
    let row = store.try_row::<Motion>(node).expect("Motion row attached");
    let tr = store.resource::<Transitions>(row.transitions()).expect("Transitions stored");
    let spec = tr.get(0).expect("Opacity transition");
    assert_eq!(spec.property, TransitionProperty::Opacity);
    assert_eq!(spec.duration_ms.0, 200);
    assert!(matches!(spec.easing, EasingCurve::LinearStops(_)));

    let mut hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    // Even when host advertises full compositor offload, `LinearStops` must fall back cleanly to
    // CPU ticking (`compositor_animations` stays empty) rather than dropping the curve.
    FrameTickHook::set_compositor_anim_caps(&mut hook, NV_COMP_ANIM_CAP_ALL);
    FrameTickHook::on_commit(&mut hook, &store, &changes);

    // Mutate authored opacity 0.0 -> 1.0 to start the `linear(0, 0.5 25% 75%, 1)` transition.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).opacity(1.0);
        tx.commit_into(&mut changes);
    }
    let demand = FrameTickHook::on_commit(&mut hook, &store, &changes);
    assert_eq!(demand, TickDemand::NextFrame);

    let presented_opacity = |hook: &mut DeclarativeMotionTickHook, store: &NodeStore| -> (f32, usize) {
        let mut ov = ScenePublishOverrides::default();
        FrameTickHook::collect_publish_overrides(hook, &mut ov);
        let op = ov
            .entries
            .iter()
            .find(|e| e.node == node)
            .map(|e| e.opacity)
            .unwrap_or_else(|| store.row::<Visual>(node).opacity());
        (op, ov.compositor_animations.len())
    };

    // First publish clears `just_started` at t = 0.
    let (op_0, comp_0) = presented_opacity(&mut hook, &store);
    assert_eq!(op_0, 0.0);
    assert_eq!(comp_0, 0, "LinearStops must not offload onto cubic-bezier compositor ABI");

    // Step across the flat plateau (t = 50ms -> 25%, t = 100ms -> 50%, t = 150ms -> 75%).
    let mut now_ms = 0u64;
    let mut step = |dt_ms: u64, hook: &mut DeclarativeMotionTickHook, store: &mut NodeStore| {
        now_ms += dt_ms;
        {
            let mut tx = store.tx();
            let _ = FrameTickHook::tick(hook, &mut tx, dt_ms as f32 / 1000.0, now_ms);
        }
        presented_opacity(hook, store)
    };

    let (op_25, comp_25) = step(50, &mut hook, &mut store);
    assert_eq!(comp_25, 0);
    assert!((op_25 - 0.5).abs() < 1e-3, "expected 0.5 at 25%, got {op_25}");

    let (op_50, _) = step(50, &mut hook, &mut store);
    assert!((op_50 - 0.5).abs() < 1e-3, "expected plateau 0.5 at 50%, got {op_50}");

    let (op_75, _) = step(50, &mut hook, &mut store);
    assert!((op_75 - 0.5).abs() < 1e-3, "expected plateau 0.5 at 75%, got {op_75}");

    let (op_875, _) = step(25, &mut hook, &mut store);
    assert!((op_875 - 0.75).abs() < 1e-3, "expected 0.75 at 87.5%, got {op_875}");

    let (op_end, _) = step(50, &mut hook, &mut store);
    assert!((op_end - 1.0).abs() < 1e-4, "expected settled 1.0, got {op_end}");

    // Reduced motion snaps linear() transitions immediately.
    handle.set_reduced_motion(true);
    let _ = step(16, &mut hook, &mut store);
    {
        let mut tx = store.tx();
        let tr2 = TypedStyle::new()
            .transition_opacity()
            .duration_ms(200)
            .ease_linear_stops([
                LinearStop::new(0.0, 0.0),
                LinearStop::new(0.75, 0.25),
                LinearStop::new(1.0, 1.0),
            ]);
        write_transitions(
            &mut tx,
            node,
            &[TransitionSpec::new(TransitionProperty::Opacity, 200)
                .easing(tr2.motion_style().unwrap().effective_easing())],
        );
        tx.edit::<Visual>(node).opacity(0.0);
        tx.commit_into(&mut changes);
    }
    let rm_demand = FrameTickHook::on_commit(&mut hook, &store, &changes);
    assert_eq!(rm_demand, TickDemand::Idle);
    let (op_rm, _) = presented_opacity(&mut hook, &store);
    assert_eq!(op_rm, 0.0);
}
