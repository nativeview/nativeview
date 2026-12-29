//! Web `ParamOverrideStore` sampler & observer bridge tests:
//! - registers sampler on `ParamOverrideStore::global()`,
//! - `.set()`, `.animate()`, `.bind_param_*()`, `.unbind_param_key()`, `.set_time_scale()`
//!   notify wake subscribers strictly AFTER dropping the arena mutex (verified by re-entrant
//!   `ParamOverrideStore::global().sample_into(...)` inside the wake callback!),
//! - live springs report `any_animating = true` while in flight and `false` once settled,
//! - derived chains feed live values and wake on source changes,
//! - closing / replacing the driver unregisters the sampler cleanly.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{xxh64, ColorRgba, NodeId, NvParamOverride};
use nativeview_engine::ParamOverrideStore;
use nativeview_motion::value::{
    with_spring, ColorMapping, Extrapolation, ScalarMapping,
};
use nativeview_motion::{MotionValues, SpringSpec};

use super::super::params::{flush_deferred_param_completions, install_param_driver_with_clock};

static CLOCK_MICROS: AtomicU64 = AtomicU64::new(0);
static SERIAL_PARAM_TEST: Mutex<()> = Mutex::new(());

fn test_clock_s() -> f64 {
    CLOCK_MICROS.load(Ordering::Acquire) as f64 / 1_000_000.0
}

fn set_clock_ms(ms: u64) {
    CLOCK_MICROS.store(ms * 1000, Ordering::Release);
}

#[test]
fn web_param_driver_wakes_post_unlock_supports_reentrant_sample_and_cleans_up() {
    let _serial = SERIAL_PARAM_TEST.lock().unwrap_or_else(|e| e.into_inner());
    set_clock_ms(0);

    let values = MotionValues::new();
    let node = NodeId::new(77, 1);
    let key_tilt = xxh64(b"uTilt", 0);
    let key_tint = xxh64(b"uTint", 0);

    let tilt = values.create(0.0);
    let derived_tilt = values.derived(tilt, ScalarMapping::Affine { scale: 2.0, offset: 1.0 });
    let tint = values.derived_color(
        tilt,
        ColorMapping::interpolate(
            &[0.0, 10.0],
            &[ColorRgba::rgba(0, 0, 0, 255), ColorRgba::rgba(255, 0, 0, 255)],
            Extrapolation::Clamp,
        ),
    );

    install_param_driver_with_clock(values, test_clock_s);
    assert!(ParamOverrideStore::global().has_samplers());

    // Subscribe a wake callback that RE-ENTRANTLY calls `ParamOverrideStore::global().sample_into`.
    // If `notify_changed()` were invoked while the arena mutex is still locked, this would deadlock!
    let wake_count = Arc::new(AtomicU32::new(0));
    let last_sampled = Arc::new(Mutex::new(Vec::<NvParamOverride>::new()));
    let last_animating = Arc::new(AtomicBool::new(false));
    let wc = Arc::clone(&wake_count);
    let ls = Arc::clone(&last_sampled);
    let la = Arc::clone(&last_animating);
    let wake_id = ParamOverrideStore::global().subscribe_wake(Arc::new(move || {
        wc.fetch_add(1, Ordering::SeqCst);
        let mut buf = Vec::new();
        let animating = ParamOverrideStore::global().sample_into(node, &mut buf);
        la.store(animating, Ordering::SeqCst);
        *ls.lock().unwrap_or_else(|e| e.into_inner()) = buf;
    }));

    // 1. Binding params triggers post-unlock wake and re-entrant `sample_into` succeeds.
    assert!(values.bind_param_f32(node, key_tilt, derived_tilt));
    assert!(values.bind_param_color(node, key_tint, tint));
    assert_eq!(wake_count.load(Ordering::SeqCst), 2);
    {
        let snap = last_sampled.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(snap.len(), 2);
        assert!(snap.contains(&NvParamOverride::f32(node, key_tilt, 1.0)));
        assert!(snap.contains(&NvParamOverride::color_rgba(node, key_tint, [0.0, 0.0, 0.0, 1.0])));
    }

    // 2. Direct `.set(...)` (1:1 drag scrubbing) wakes immediately without starting an animation.
    let before = wake_count.load(Ordering::SeqCst);
    tilt.set(5.0);
    assert_eq!(
        wake_count.load(Ordering::SeqCst),
        before + 1,
        ".set() on a MotionValue feeding a param must notify ParamOverrideStore immediately"
    );
    {
        let snap = last_sampled.lock().unwrap_or_else(|e| e.into_inner());
        assert!(snap.contains(&NvParamOverride::f32(node, key_tilt, 11.0)));
    }

    // 3. `.set(...)` on an UNBOUND MotionValue must NOT emit spurious param wakeups.
    let unrelated = values.create(0.0);
    let before = wake_count.load(Ordering::SeqCst);
    unrelated.set(99.0);
    assert_eq!(wake_count.load(Ordering::SeqCst), before);

    // 4. `.animate(...)` with a live spring wakes post-unlock and reports `any_animating = true`
    //    while in flight, then `false` once the clock advances past settle duration.
    let before = wake_count.load(Ordering::SeqCst);
    tilt.animate(with_spring(10.0, SpringSpec::snappy()));
    assert_eq!(wake_count.load(Ordering::SeqCst), before + 1);
    assert!(last_animating.load(Ordering::SeqCst), "spring just started must report animating");

    // Advance clock mid-flight: lazy `sample_into` advances the spring without any rAF loop.
    set_clock_ms(60);
    let mut mid_buf = Vec::new();
    let mid_anim = ParamOverrideStore::global().sample_into(node, &mut mid_buf);
    assert!(mid_anim, "spring mid-flight must report any_animating = true");
    let mid_tilt = mid_buf
        .iter()
        .find(|ov| ov.key == key_tilt)
        .expect("uTilt present")
        .values[0];
    assert!(mid_tilt > 11.0 && mid_tilt < 25.0, "mid-flight spring value: {mid_tilt}");

    // Changing `time_scale` while params are bound notifies subscribers post-unlock.
    let before = wake_count.load(Ordering::SeqCst);
    values.set_time_scale(2.0);
    assert_eq!(wake_count.load(Ordering::SeqCst), before + 1);

    // Advance clock well past settle time: spring settles and reports `any_animating = false`.
    set_clock_ms(4000);
    let mut end_buf = Vec::new();
    let end_anim = ParamOverrideStore::global().sample_into(node, &mut end_buf);
    assert!(!end_anim, "settled spring must report any_animating = false");
    assert!(end_buf.contains(&NvParamOverride::f32(node, key_tilt, 21.0)));
    assert!(end_buf.contains(&NvParamOverride::color_rgba(node, key_tint, [1.0, 0.0, 0.0, 1.0])));

    // 5. Re-installing the driver on the same arena replaces cleanly without losing its sampler.
    install_param_driver_with_clock(values, test_clock_s);
    let mut reinstall_buf = Vec::new();
    let _ = ParamOverrideStore::global().sample_into(node, &mut reinstall_buf);
    assert_eq!(reinstall_buf.len(), 2, "re-install keeps active sampler registered");

    // 6. Unbinding wakes subscribers and removes the override.
    let before = wake_count.load(Ordering::SeqCst);
    values.unbind_param_key(node, key_tint);
    assert_eq!(wake_count.load(Ordering::SeqCst), before + 1);
    {
        let snap = last_sampled.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(snap.len(), 1);
        assert_eq!(snap[0].key, key_tilt);
    }

    // 7. Closing `MotionValues` drops the observer and unregisters the sampler cleanly.
    values.close();
    let mut after_close = Vec::new();
    let anim_after_close = ParamOverrideStore::global().sample_into(node, &mut after_close);
    assert!(!anim_after_close);
    assert!(after_close.is_empty(), "closing arena unregisters its sampler");

    ParamOverrideStore::global().unsubscribe_wake(wake_id);
}

#[test]
fn completion_during_sample_into_defers_without_deadlock_and_runs_on_flush() {
    use std::cell::RefCell;

    let _serial = SERIAL_PARAM_TEST.lock().unwrap_or_else(|e| e.into_inner());
    flush_deferred_param_completions();
    set_clock_ms(0);

    let values = MotionValues::new();
    let node = NodeId::new(88, 1);
    let key = xxh64(b"uProgress", 0);
    let progress = values.create(0.0);

    install_param_driver_with_clock(values, test_clock_s);
    assert!(values.bind_param_f32(node, key, progress));

    // Simulate a Web consumer (`ShaderWebSystem`) holding a RefCell runtime while sampling and
    // verify `on_complete` NEVER fires synchronously inside `sample_into` (which holds
    // `ParamOverrideStore::samplers.read()`), so mutating `ParamOverrideStore` (write lock!)
    // and re-entering the consumer inside `on_complete` neither deadlocks nor panics.
    let completed = Arc::new(AtomicBool::new(false));
    let finished_flag = Arc::new(AtomicBool::new(false));
    let reentrant_mutated = Arc::new(AtomicBool::new(false));
    let reentrant_saw_final = Arc::new(AtomicBool::new(false));
    let nested_completed = Arc::new(AtomicBool::new(false));

    let second = values.create(0.0);
    let key2 = xxh64(b"uSecondary", 0);
    assert!(values.bind_param_f32(node, key2, second));

    let completed_cb = Arc::clone(&completed);
    let finished_cb = Arc::clone(&finished_flag);
    let mutated_cb = Arc::clone(&reentrant_mutated);
    let saw_final_cb = Arc::clone(&reentrant_saw_final);
    let nested_cb = Arc::clone(&nested_completed);

    progress.animate_with_on_complete(
        with_spring(10.0, SpringSpec::snappy()),
        move |finished| {
            completed_cb.store(true, Ordering::SeqCst);
            finished_cb.store(finished, Ordering::SeqCst);

            // Acquires `ParamOverrideStore::samplers.write()` — would immediately deadlock if
            // invoked synchronously inside `sample_into`!
            let temp_owner = 0xDEAD_BEEF_u64;
            ParamOverrideStore::global().register_sampler(temp_owner, Arc::new(|_, _| false));
            ParamOverrideStore::global().unregister_sampler(temp_owner);
            mutated_cb.store(true, Ordering::SeqCst);

            // Re-entrant `sample_into` must see final value and may itself queue a nested
            // deferred completion which `flush_deferred_param_completions` drains cleanly.
            second.animate_with_on_complete(
                with_spring(5.0, SpringSpec::snappy()),
                move |ok| {
                    assert!(ok);
                    nested_cb.store(true, Ordering::SeqCst);
                },
            );
            set_clock_ms(8000);
            let mut re_buf = Vec::new();
            let anim = ParamOverrideStore::global().sample_into(node, &mut re_buf);
            assert!(!anim);
            if re_buf.contains(&NvParamOverride::f32(node, key, 10.0)) {
                saw_final_cb.store(true, Ordering::SeqCst);
            }
        },
    );

    // Advance past spring settle time and sample via `ParamOverrideStore::sample_into`.
    set_clock_ms(4000);
    let runtime = RefCell::new(0u32);
    let mut out = Vec::new();
    let animating = ParamOverrideStore::global().sample_into(node, &mut out);
    assert!(!animating, "completed spring must report any_animating = false");
    assert!(out.contains(&NvParamOverride::f32(node, key, 10.0)));
    assert!(
        !completed.load(Ordering::SeqCst),
        "on_complete must be deferred out of sample_into, never run synchronously"
    );

    // Borrowing runtime across check still works cleanly; now flush deferred microtask queue.
    *runtime.borrow_mut() += 1;
    let _ = runtime;
    flush_deferred_param_completions();

    assert!(completed.load(Ordering::SeqCst), "deferred on_complete must run on flush");
    assert!(finished_flag.load(Ordering::SeqCst), "natural completion must pass finished = true");
    assert!(
        reentrant_mutated.load(Ordering::SeqCst),
        "on_complete must safely mutate ParamOverrideStore without RwLock deadlock"
    );
    assert!(
        reentrant_saw_final.load(Ordering::SeqCst),
        "re-entrant sample_into inside on_complete must observe final value"
    );
    assert!(
        nested_completed.load(Ordering::SeqCst),
        "nested completion deferred during flush must also drain cleanly"
    );

    values.close();
    flush_deferred_param_completions();
}
