//! The DOM bridge into the shared engine: pointer, ctrl+wheel and Safari input, timers,
//! blur, rows changing under a running gesture, listener demand and steady-state allocations.

use nativeview_abi::{EventFlags, NodeId, TimestampUs};
use nativeview_backend_web::is_derived_click;
use nativeview_engine::StoreBackend;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::PointerPhase::{Down, Move, Up};
use nativeview_engine::ext::gesture::PointerSample;
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{GestureEvent, LongPressConfig, NodeGestures};
use nativeview_test_support::count_allocs;

use super::{Fx, P, S};
use crate::GestureChain;
use crate::click::DERIVED_CLICK_MS;
use crate::trackpad::{Focal, WHEEL_PINCH_IDLE_MS, wheel_scale};

/// Runs the timer the core asks for until it is idle or `until_ms` passes; returns the time.
fn run_timers(f: &mut Fx, mut now: u64, until_ms: u64) -> u64 {
    loop {
        let demand = f.system.lock().demand(now);
        now += match demand {
            TickDemand::Idle => return now,
            TickDemand::NextFrame => 16,
            TickDemand::AfterMs(ms) => u64::from(ms),
        };
        if now > until_ms {
            return now;
        }
        f.tick(now);
    }
}

fn pinches(log: &[(NodeId, u16, GestureEvent)]) -> Vec<(P, f32)> {
    log.iter()
        .filter_map(|(_, _, e)| match e {
            GestureEvent::Pinch(p) => Some((p.common.phase, p.scale)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_single_tap_waits_for_the_double_tap_window_on_the_timer() {
    let mut f = Fx::new();
    let b = f.button;
    f.touch(Down, 1, 0, [10.0, 10.0], b);
    f.touch(Up, 1, 40, [10.0, 10.0], b);
    assert!(
        !f.take()
            .iter()
            .any(|(_, s, e)| *s == 1 && e.common().phase == P::End),
        "the single tap waits for a second one"
    );
    assert_ne!(
        f.system.lock().demand(40),
        TickDemand::Idle,
        "the double-tap window arms a timer"
    );
    run_timers(&mut f, 40, 2_000);
    let log = f.take();
    let tap = log.iter().find_map(|(n, s, e)| match e {
        GestureEvent::Tap(t) if *n == b && *s == 1 && t.common.phase == P::End => Some(*t),
        _ => None,
    });
    let tap = tap.expect("the timer fires the single tap");
    assert_eq!((tap.tap_count, tap.pointer_type), (1, PointerType::Touch));
    assert_eq!(
        f.system.lock().demand(5_000),
        TickDemand::Idle,
        "no timer once idle"
    );
    // Two quick taps: the double tap ends, the single tap never does.
    f.touch(Down, 2, 6_000, [10.0, 10.0], b);
    f.touch(Up, 2, 6_040, [10.0, 10.0], b);
    f.touch(Down, 3, 6_120, [12.0, 10.0], b);
    f.touch(Up, 3, 6_160, [12.0, 10.0], b);
    run_timers(&mut f, 6_160, 9_000);
    let log = f.phases(b);
    assert!(log.contains(&(0, P::End)), "{log:?}");
    assert!(!log.contains(&(1, P::End)), "{log:?}");
}

#[test]
fn a_two_finger_pinch_on_the_card_scales_with_the_contact_distance() {
    let mut f = Fx::new();
    let c = f.card;
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    f.touch(Down, 2, 8, [200.0, 100.0], c);
    for (i, x) in [220.0, 250.0, 300.0].into_iter().enumerate() {
        f.touch(Move, 2, 16 + i as u64 * 16, [x, 100.0], c);
    }
    let p = pinches(&f.take());
    let &(phase, scale) = p.last().expect("pinch events");
    assert_eq!(phase, P::Update);
    assert!((scale - 2.0).abs() < 1e-3, "distance 100 -> 200: {p:?}");
    f.touch(Up, 2, 80, [300.0, 100.0], c);
    f.touch(Up, 1, 90, [100.0, 100.0], c);
    assert!(f.phases(c).contains(&(0, P::End)));
    assert!(f.system.lock().no_contacts());
}

#[test]
fn moves_of_contacts_that_did_not_go_down_here_are_ignored() {
    let mut f = Fx::new();
    let c = f.card;
    f.touch(Move, 9, 0, [10.0, 10.0], c);
    f.touch(Up, 9, 10, [10.0, 10.0], c);
    assert!(f.take().is_empty());
    let core = f.system.lock();
    assert!(core.engine().is_idle() && core.no_contacts());
    drop(core);
    // A mouse button chord is one contact.
    f.pointer(Down, PointerType::Mouse, 1, 20, [10.0, 10.0], c);
    f.pointer(Down, PointerType::Mouse, 1, 30, [10.0, 10.0], c);
    f.pointer(Up, PointerType::Mouse, 1, 40, [10.0, 10.0], c);
    assert!(f.system.lock().no_contacts());
}

#[test]
fn ctrl_wheel_pinches_a_pinch_node_and_ends_on_the_idle_timer() {
    let mut f = Fx::new();
    let (c, plain, row) = (f.card, f.plain, f.row);
    assert!(
        !f.wheel(-10.0, 0, [5.0, 5.0], plain),
        "no pinch node: the page zooms"
    );
    assert!(
        !f.wheel(-10.0, 0, [5.0, 5.0], row),
        "a pan-only node does not claim pinch"
    );
    assert!(f.take().is_empty());
    assert!(
        f.wheel(-10.0, 1_000, [50.0, 60.0], c),
        "prevented over the card"
    );
    assert!(f.wheel(-10.0, 1_016, [50.0, 60.0], c));
    // The burst keeps its claim when the cursor leaves the card.
    assert!(f.wheel(20.0, 1_032, [5.0, 5.0], plain));
    let p = pinches(&f.take());
    assert_eq!(
        p.iter().map(|p| p.0).collect::<Vec<_>>(),
        [P::Began, P::Active, P::Update]
    );
    let want = wheel_scale(-10.0) * wheel_scale(-10.0) * wheel_scale(20.0);
    assert!((p[2].1 - want).abs() < 1e-5, "{p:?} vs {want}");
    assert_eq!(
        f.system.lock().demand(1_032),
        TickDemand::AfterMs(WHEEL_PINCH_IDLE_MS as u32)
    );
    f.tick(1_032 + WHEEL_PINCH_IDLE_MS - 1);
    assert!(f.take().is_empty(), "not idle long enough");
    run_timers(&mut f, 1_032, 3_000);
    assert_eq!(f.phases(c), [(0, P::End)]);
    let core = f.system.lock();
    assert!(!core.wheel_pinch().active() && core.engine().is_idle());
    assert_eq!(core.demand(3_000), TickDemand::Idle);
    drop(core);
    assert!(
        !f.wheel(-10.0, 4_000, [5.0, 5.0], plain),
        "after the burst the claim is gone"
    );
}

#[test]
fn a_wheel_burst_that_only_began_fails_and_a_trackpad_focal_is_surface_relative() {
    let mut f = Fx::new();
    let c = f.card;
    assert!(f.wheel(-5.0, 0, [70.0, 80.0], c));
    run_timers(&mut f, 0, 1_000);
    let log = f.take();
    assert_eq!(
        log.iter()
            .map(|(_, _, e)| e.common().phase)
            .collect::<Vec<_>>(),
        [P::Began, P::Failed]
    );
    assert_eq!((log[0].2.common().x, log[0].2.common().y), (70.0, 80.0));
    assert_eq!(log[0].2.common().modifiers, EventFlags::MOD_CTRL);
}

#[test]
fn safari_gesture_events_drive_pinch_and_rotation_together() {
    let mut f = Fx::new();
    let (c, row) = (f.card, f.row);
    let at = Focal {
        x: 30.0,
        y: 40.0,
        modifiers: EventFlags::EMPTY,
    };
    let ts = |ms: u64| TimestampUs(ms * 1_000);
    let (chain_row, chain_card) = (f.chain(row), f.chain(c));
    let mut core = f.system.lock();
    assert!(
        !core.safari_start(S, at, ts(0), &chain_row, &mut f.out),
        "the page zooms"
    );
    assert!(
        !core.safari_change(S, 2.0, 10.0, at, ts(10), &mut f.out),
        "unclaimed"
    );
    assert!(core.safari_start(S, at, ts(20), &chain_card, &mut f.out));
    assert!(core.safari_change(S, 1.0, 10.0, at, ts(30), &mut f.out));
    assert!(core.safari_change(S, 1.5, 20.0, at, ts(40), &mut f.out));
    assert!(core.safari_change(S, 3.0, 30.0, at, ts(50), &mut f.out));
    // A ctrl+wheel sample during the sequence is prevented but not fed twice.
    assert!(core.claims_wheel(&GestureChain::EMPTY));
    assert!(core.wheel(S, -50.0, at, ts(55), &GestureChain::EMPTY, &mut f.out));
    assert!(core.safari_end(S, ts(60), &mut f.out));
    assert!(!core.safari_end(S, ts(70), &mut f.out), "ends once");
    drop(core);
    let log = f.take();
    let p = pinches(&log);
    assert_eq!(p.last().map(|p| p.0), Some(P::End));
    assert!(
        (p.iter().rev().nth(1).unwrap().1 - 3.0).abs() < 1e-4,
        "cumulative scale: {p:?}"
    );
    let r: Vec<_> = log
        .iter()
        .filter_map(|(_, _, e)| match e {
            GestureEvent::Rotate(r) => Some((r.common.phase, r.rotation_rad)),
            _ => None,
        })
        .collect();
    assert_eq!(r.last().map(|r| r.0), Some(P::End));
    let rad = r.iter().rev().nth(1).unwrap().1;
    assert!(
        (rad - 30f32.to_radians()).abs() < 1e-4,
        "clockwise radians: {r:?}"
    );
    assert!(f.system.lock().engine().is_idle());
}

#[test]
fn blur_cancels_contacts_and_trackpad_streams() {
    let mut f = Fx::new();
    let c = f.card;
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    f.touch(Move, 1, 16, [140.0, 100.0], c);
    f.touch(Move, 1, 32, [180.0, 100.0], c);
    assert!(f.phases(c).contains(&(2, P::Active)), "the pan runs");
    f.system.lock().blur(S, TimestampUs(40_000), &mut f.out);
    assert_eq!(f.phases(c), [(2, P::Cancelled)]);
    {
        let core = f.system.lock();
        assert!(core.engine().is_idle() && core.no_contacts());
        assert_eq!(core.demand(40), TickDemand::Idle);
    }
    // Late events of the blurred contact are ignored.
    f.touch(Move, 1, 50, [200.0, 100.0], c);
    f.touch(Up, 1, 60, [200.0, 100.0], c);
    assert!(f.take().is_empty());
    assert!(f.system.lock().take_suppressed_click(true), "its click comes last");
    // A running ctrl+wheel pinch is cancelled and its idle timer disarmed.
    assert!(f.wheel(-10.0, 100, [100.0, 100.0], c));
    assert!(f.wheel(-10.0, 116, [100.0, 100.0], c));
    assert!(f.phases(c).contains(&(0, P::Active)));
    f.system.lock().blur(S, TimestampUs(120_000), &mut f.out);
    assert_eq!(f.phases(c), [(0, P::Cancelled)]);
    {
        let core = f.system.lock();
        assert!(core.engine().is_idle() && !core.wheel_pinch().active());
        assert_eq!(core.demand(120), TickDemand::Idle);
    }
    // A claimed Safari sequence too.
    let (chain, at) = (
        f.chain(c),
        Focal {
            x: 1.0,
            y: 1.0,
            modifiers: EventFlags::EMPTY,
        },
    );
    let mut core = f.system.lock();
    assert!(core.safari_start(S, at, TimestampUs(200_000), &chain, &mut f.out));
    assert!(core.safari_change(S, 1.0, 12.0, at, TimestampUs(210_000), &mut f.out));
    core.blur(S, TimestampUs(220_000), &mut f.out);
    assert!(!core.safari_active() && core.engine().is_idle());
    drop(core);
    assert_eq!(f.phases(c).last(), Some(&(1, P::Cancelled)));
    // Blur while idle reports nothing.
    f.system.lock().blur(S, TimestampUs(300_000), &mut f.out);
    assert!(f.take().is_empty());
}

#[test]
fn removing_a_node_mid_gesture_cancels_it_on_the_next_tick_and_releases_the_listeners() {
    let mut f = Fx::new();
    let (c, row) = (f.card, f.row);
    assert!(f.system.lock().wants_listeners());
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    f.touch(Move, 1, 16, [160.0, 100.0], c);
    assert!(f.phases(c).contains(&(2, P::Active)));
    // Rows changing while nothing is attached leave no stale mark.
    assert!(!f.system.lock().take_stale());
    f.commit(|tx| {
        tx.remove(c);
        tx.remove(row);
    });
    {
        let mut core = f.system.lock();
        assert_eq!(core.scene().rows(), 0);
        assert!(core.take_stale(), "the engine holds the removed card");
        assert!(core.wants_listeners(), "the gesture still has to end");
    }
    f.tick(20);
    assert_eq!(f.phases(c), [(2, P::Cancelled)]);
    // The contact's remaining events end it without reporting the dead node again.
    f.touch(Up, 1, 30, [160.0, 100.0], c);
    assert!(f.take().is_empty());
    assert!(f.system.lock().engine().is_idle());
    run_timers(&mut f, 30, 2_000);
    assert!(
        !f.system.lock().wants_listeners(),
        "no rows and nothing running: zero listeners"
    );
}

#[test]
fn a_long_press_blocks_the_browser_context_menu_while_held() {
    let mut f = Fx::new();
    let plain = f.plain;
    f.commit(|tx| {
        NodeGestures::new()
            .gesture(LongPressConfig::new())
            .compile()
            .unwrap()
            .write(tx, plain)
    });
    f.touch(Down, 1, 0, [5.0, 5.0], plain);
    assert!(!f.system.lock().blocks_context_menu());
    run_timers(&mut f, 0, 2_000);
    assert!(f.phases(plain).contains(&(0, P::Active)));
    assert!(
        f.system.lock().blocks_context_menu(),
        "the long press owns the menu gesture"
    );
    f.touch(Up, 1, 2_100, [5.0, 5.0], plain);
    assert!(
        !f.system.lock().blocks_context_menu(),
        "released with the contact"
    );
}

#[test]
fn backend_reset_forgets_rows_and_running_gestures() {
    let mut f = Fx::new();
    let c = f.card;
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    f.backend.reset();
    let core = f.system.lock();
    assert_eq!(core.scene().rows(), 0);
    assert!(core.engine().is_idle() && core.no_contacts() && !core.wants_listeners());
    drop(core);
    // Rows committed after the reset mirror again.
    f.commit(|tx| super::taps().compile().unwrap().write(tx, c));
    assert_eq!(f.system.lock().scene().rows(), 1);
}

#[test]
fn steady_state_input_runs_without_allocations() {
    let (_, probe) = count_allocs(|| std::hint::black_box(vec![1u8; 32]).len());
    assert!(probe >= 1, "CountingAlloc positive control");
    let mut f = Fx::new();
    let c = f.card;
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    f.touch(Down, 2, 8, [200.0, 100.0], c);
    f.touch(Move, 2, 16, [230.0, 120.0], c);
    f.out.clear();
    let mut now = 32;
    let (_, moves) = count_allocs(|| {
        for i in 0..64 {
            now += 8;
            let x = 230.0 + (i % 8) as f32;
            f.touch(Move, 2, now, [x, 120.0], c);
            f.touch(Move, 1, now, [100.0 - (i % 4) as f32, 100.0], c);
            f.out.clear();
        }
    });
    assert_eq!(moves, 0, "pinch + rotate + pan moves");
    let (_, chains) = count_allocs(|| std::hint::black_box(f.chain(f.button)).ids().len());
    assert_eq!(chains, 0, "chain collection");
    f.touch(Up, 1, 1_000, [100.0, 100.0], c);
    f.touch(Up, 2, 1_000, [230.0, 120.0], c);
    run_timers(&mut f, 1_000, 3_000);
    assert!(f.wheel(-4.0, 4_000, [100.0, 100.0], c));
    assert!(f.wheel(-4.0, 4_010, [100.0, 100.0], c));
    f.out.clear();
    let (_, wheels) = count_allocs(|| {
        for i in 0..64 {
            assert!(f.wheel(
                if i % 2 == 0 { -3.0 } else { 2.0 },
                4_020 + i,
                [100.0, 100.0],
                c
            ));
            f.out.clear();
        }
    });
    assert_eq!(wheels, 0, "ctrl+wheel pinch updates");
}

#[test]
fn a_plain_wheel_ends_a_running_burst_and_a_zero_sample_starts_none() {
    let mut f = Fx::new();
    let c = f.card;
    assert!(f.wheel(0.0, 0, [50.0, 60.0], c), "claimed (prevented) but no burst");
    assert!(f.take().is_empty() && !f.system.lock().wheel_pinch().active());
    assert!(f.wheel(-10.0, 100, [50.0, 60.0], c));
    assert!(f.wheel(-10.0, 116, [50.0, 60.0], c));
    f.take();
    let ended = f.system.lock().end_wheel_pinch(S, TimestampUs(130_000), &mut f.out);
    assert!(ended);
    assert_eq!(f.phases(c), [(0, P::End)]);
    let core = f.system.lock();
    assert!(!core.wheel_pinch().active() && core.demand(130).is_idle());
    drop(core);
    assert!(!f.system.lock().end_wheel_pinch(S, TimestampUs(140_000), &mut f.out), "nothing running");
}

#[test]
fn the_engine_queue_is_published_and_withdrawn_with_the_system() {
    use nativeview_gestures::{GestureCommandQueue, host_engine_installed};
    let mut f = Fx::new();
    assert!(host_engine_installed(), "the system marks the thread");
    f.system.lock().publish(S);
    assert!(GestureCommandQueue::published(S).is_some());
    // A reset withdraws the queue it published (and publishes again on the next input).
    f.backend.reset();
    assert!(GestureCommandQueue::published(S).is_none());
    let c = f.card;
    f.commit(|tx| super::photo().compile().unwrap().write(tx, c));
    f.touch(Down, 1, 0, [100.0, 100.0], c);
    assert!(GestureCommandQueue::published(S).is_some());
}

#[test]
fn post_drag_take_over_suppresses_only_one_derived_pointer_click() {
    use nativeview_gestures::{EdgeSwipeRecognizer, ScreenEdge};

    let mut f = Fx::new();
    let (row, button, plain) = (f.row, f.button, f.plain);

    // 1. Pan drag activates -> take_over arms one-shot click suppression that survives pointerup.
    f.pointer(Down, PointerType::Mouse, 1, 0, [100.0, 50.0], row);
    assert!(!f.system.lock().suppresses_click());
    f.pointer(Move, PointerType::Mouse, 1, 16, [145.0, 50.0], row);
    assert!(f.phases(row).contains(&(0, P::Active)));
    assert!(f.system.lock().suppresses_click(), "take_over must arm suppress_click");
    f.pointer(Up, PointerType::Mouse, 1, 32, [145.0, 50.0], row);
    assert!(f.system.lock().no_contacts());
    assert!(
        f.system.lock().suppresses_click(),
        "suppress_click must survive pointerup to swallow the derived browser click"
    );

    // Keyboard clicks (detail == 0) and untrusted synthetic clicks are NEVER suppressed.
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(true, 0)));
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(false, 1)));
    assert!(f.system.lock().suppresses_click(), "non-derived clicks do not consume the flag");

    // The real derived pointer click (trusted, detail > 0) is swallowed once.
    assert!(f.system.lock().take_suppressed_click(is_derived_click(true, 1)));
    assert!(!f.system.lock().suppresses_click(), "click suppression is one-shot");
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(true, 1)));

    // 2. Normal tap on a draggable node without takeover NEVER suppresses click.
    f.pointer(Down, PointerType::Mouse, 1, 100, [100.0, 50.0], row);
    f.pointer(Up, PointerType::Mouse, 1, 140, [100.0, 50.0], row);
    assert!(!f.system.lock().suppresses_click());
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(true, 1)));

    // 3. Discrete Tap recognizer completes without calling take_over -> click is preserved.
    f.touch(Down, 1, 200, [10.0, 10.0], button);
    f.touch(Up, 1, 240, [10.0, 10.0], button);
    run_timers(&mut f, 240, 2_000);
    assert!(!f.system.lock().suppresses_click());

    // 4. Stale suppression (drag ended off-target without firing click) clears on next pointerdown.
    f.pointer(Down, PointerType::Mouse, 1, 3_000, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 3_016, [150.0, 50.0], row);
    f.pointer(Up, PointerType::Mouse, 1, 3_032, [150.0, 50.0], row);
    assert!(f.system.lock().suppresses_click());
    f.pointer(Down, PointerType::Mouse, 1, 3_100, [100.0, 50.0], row);
    assert!(!f.system.lock().suppresses_click(), "fresh pointerdown clears stale suppression");
    f.pointer(Up, PointerType::Mouse, 1, 3_120, [100.0, 50.0], row);
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(true, 1)));

    // 5. Losing the window focus in the middle of a drag cancels the drag, but the button is still
    // down: the click of its release is as unwanted as after any other drag.
    f.pointer(Down, PointerType::Mouse, 1, 5_000, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 5_016, [150.0, 50.0], row);
    f.system.lock().blur(S, TimestampUs(5_020_000), &mut f.out);
    assert!(f.phases(row).contains(&(0, P::Cancelled)));
    f.pointer(Up, PointerType::Mouse, 1, 5_040, [150.0, 50.0], row);
    assert!(!f.system.lock().take_suppressed_click(is_derived_click(true, 0)), "keys still click");
    assert!(f.system.lock().take_suppressed_click(is_derived_click(true, 1)));
    // So is one whose finger went on with a modifier key held.
    f.pointer(Down, PointerType::Mouse, 1, 5_050, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 5_060, [150.0, 50.0], row);
    for modifiers in [EventFlags::MOD_SHIFT, EventFlags::MOD_META, EventFlags::EMPTY] {
        let sample = PointerSample { modifiers, ..f.sample(Move, PointerType::Mouse, 1, 5_070, [160.0, 50.0]) };
        f.system.lock().pointer(S, &sample, &GestureChain::EMPTY, &mut f.out);
        assert!(f.system.lock().suppresses_click(), "{modifiers:?}");
    }
    f.pointer(Up, PointerType::Mouse, 1, 5_080, [160.0, 50.0], row);
    assert!(f.system.lock().take_suppressed_click(is_derived_click(true, 1)));
    // Without such a click, the next contact starts clean.
    f.pointer(Down, PointerType::Mouse, 1, 5_100, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 5_116, [150.0, 50.0], row);
    f.system.lock().blur(S, TimestampUs(5_120_000), &mut f.out);
    f.pointer(Down, PointerType::Mouse, 1, 5_200, [100.0, 50.0], row);
    assert!(!f.system.lock().suppresses_click());
    f.pointer(Up, PointerType::Mouse, 1, 5_220, [100.0, 50.0], row);

    // 6. Multi-touch: a second finger going down while a drag is active keeps suppression armed.
    f.touch(Down, 1, 6_000, [100.0, 50.0], row);
    f.touch(Move, 1, 6_016, [160.0, 50.0], row);
    assert!(f.system.lock().suppresses_click());
    f.touch(Down, 2, 6_024, [200.0, 50.0], plain);
    assert!(f.system.lock().suppresses_click(), "second contact must not clear active drag suppression");
    f.touch(Up, 2, 6_032, [200.0, 50.0], plain);
    f.touch(Up, 1, 6_040, [160.0, 50.0], row);
    assert!(f.system.lock().take_suppressed_click(is_derived_click(true, 1)));

    // 7. Edge-swipe custom continuous recognizer also arms post-drag click suppression.
    f.commit(|tx| {
        NodeGestures::new()
            .gesture(EdgeSwipeRecognizer::config(ScreenEdge::LEFT, f32::MAX, 0.0))
            .compile()
            .unwrap()
            .write(tx, plain)
    });
    f.pointer(Down, PointerType::Mouse, 1, 7_000, [10.0, 50.0], plain);
    f.pointer(Move, PointerType::Mouse, 1, 7_016, [60.0, 50.0], plain);
    assert!(f.phases(plain).contains(&(0, P::Active)));
    assert!(f.system.lock().suppresses_click());
    f.pointer(Up, PointerType::Mouse, 1, 7_032, [60.0, 50.0], plain);
    assert!(f.system.lock().take_suppressed_click(is_derived_click(true, 1)));
}

/// A swiped-away row is gone before its click, and most touches that moved make none: the bridge
/// waits for the click just long enough, and needs its listeners no longer than that.
#[test]
fn the_wait_for_the_click_of_a_gesture_ends_soon_after_the_release() {
    use nativeview_engine::ext::gesture::PointerPhase::Cancel;

    const WAIT: u64 = DERIVED_CLICK_MS as u64;
    for (kind, end, blurred) in [
        (PointerType::Mouse, Up, false),
        (PointerType::Mouse, Up, true),
        (PointerType::Touch, Up, false),
        (PointerType::Touch, Cancel, false),
    ] {
        let what = format!("{kind:?} {end:?}, blurred {blurred}");
        let mut f = Fx::new();
        let (card, row) = (f.card, f.row);
        f.pointer(Down, kind, 1, 0, [100.0, 50.0], row);
        f.pointer(Move, kind, 1, 16, [150.0, 50.0], row);
        if blurred {
            f.system.lock().blur(S, TimestampUs(20_000), &mut f.out);
        }
        f.commit(|tx| {
            tx.remove(card);
            tx.remove(row);
        });
        f.tick(32);
        // However long the contact stays down, its click is still to come.
        f.tick(60_000);
        assert_eq!(f.system.lock().demand(60_000), TickDemand::Idle, "{what}: no timer while held");
        assert!(f.system.lock().suppresses_click() && f.system.lock().wants_listeners(), "{what}: held");
        f.pointer(end, kind, 1, 90_000, [150.0, 50.0], row);
        assert_eq!(f.system.lock().demand(90_000), TickDemand::AfterMs(DERIVED_CLICK_MS), "{what}");
        f.tick(90_000 + WAIT - 1);
        assert!(f.system.lock().suppresses_click() && f.system.lock().wants_listeners(), "{what}: in time");
        f.tick(90_000 + WAIT);
        assert!(!f.system.lock().suppresses_click() && !f.system.lock().wants_listeners(), "{what}: over");
        assert_eq!(f.system.lock().demand(90_000 + WAIT), TickDemand::Idle, "{what}");
        assert!(!f.system.lock().take_suppressed_click(true), "{what}: a later click is another one");
    }
}

/// The deadline belongs to one release: a click ends it, and the next drag starts its own.
#[test]
fn a_swallowed_click_and_the_next_drag_leave_no_deadline_behind() {
    let mut f = Fx::new();
    let row = f.row;
    f.pointer(Down, PointerType::Mouse, 1, 0, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 16, [150.0, 50.0], row);
    f.pointer(Up, PointerType::Mouse, 1, 32, [150.0, 50.0], row);
    assert!(f.system.lock().take_suppressed_click(true));
    assert_eq!(f.system.lock().demand(32), TickDemand::Idle);
    f.pointer(Down, PointerType::Mouse, 1, 100, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 116, [150.0, 50.0], row);
    f.pointer(Up, PointerType::Mouse, 1, 132, [150.0, 50.0], row);
    f.pointer(Down, PointerType::Mouse, 1, 200, [100.0, 50.0], row);
    f.pointer(Move, PointerType::Mouse, 1, 216, [150.0, 50.0], row);
    f.tick(132 + u64::from(DERIVED_CLICK_MS));
    assert!(f.system.lock().suppresses_click(), "the deadline of the drag before does not end this one");
    f.pointer(Up, PointerType::Mouse, 1, 900, [150.0, 50.0], row);
    assert!(f.system.lock().take_suppressed_click(true));
}

/// The view layer gives these to the node, so that whoever follows the same contact lets go of it.
#[test]
fn a_gesture_says_which_contacts_it_took() {
    let mut f = Fx::new();
    let row = f.row;
    let taken = |f: &Fx| f.system.commands().taken_by(row).into_iter().flatten().collect::<Vec<_>>();
    for kind in [PointerType::Mouse, PointerType::Pen, PointerType::Touch] {
        f.pointer(Down, kind, 1, 0, [100.0, 50.0], row);
        assert_eq!(taken(&f), [], "{kind:?}: a press decides nothing");
        f.pointer(Move, kind, 1, 16, [145.0, 50.0], row);
        assert_eq!(taken(&f), [PointerKey::new(kind, 1)], "{kind:?}");
        f.pointer(Move, kind, 1, 32, [160.0, 50.0], row);
        assert_eq!(taken(&f), [], "{kind:?}: once");
        f.pointer(Up, kind, 1, 48, [160.0, 50.0], row);
        // Nobody asked about this one before its next press.
        f.pointer(Down, kind, 1, 1_000, [100.0, 50.0], row);
        f.pointer(Move, kind, 1, 1_016, [145.0, 50.0], row);
        f.pointer(Up, kind, 1, 1_032, [145.0, 50.0], row);
        f.pointer(Down, kind, 1, 2_000, [100.0, 50.0], row);
        assert_eq!(taken(&f), [], "{kind:?}: a new press is free");
        f.pointer(Up, kind, 1, 2_016, [100.0, 50.0], row);
    }
}

/// The DOM side says where a control ends that the browser drags, such as `<input type=range>`.
#[test]
fn a_control_that_drags_by_itself_keeps_the_press_from_the_gestures_around_it() {
    let mut f = Fx::new();
    let (row, card, button) = (f.row, f.card, f.button);
    let press = |f: &mut Fx, chain: &GestureChain, ms: u64| {
        for (phase, x, ms) in [(Down, 100.0, ms), (Move, 145.0, ms + 16), (Move, 190.0, ms + 32), (Up, 190.0, ms + 48)] {
            let sample = f.sample(phase, PointerType::Touch, 1, ms, [x, 50.0]);
            let chain = if phase == Down { *chain } else { GestureChain::EMPTY };
            f.system.lock().pointer(S, &sample, &chain, &mut f.out);
        }
        f.system.commands().taken_by(row).into_iter().flatten().count()
    };
    let around = |f: &Fx, inner: &[NodeId], outer: &[NodeId]| {
        let core = f.system.lock();
        let mut chain = GestureChain::collect(core.scene(), inner.iter().copied());
        chain.leave_control();
        outer.iter().for_each(|&node| chain.visit(core.scene(), node));
        chain
    };
    let in_row = around(&f, &[], &[row]);
    assert_eq!(in_row.around_control(), [row]);
    assert_eq!(press(&mut f, &in_row, 0), 0, "the slider has it");
    let beside = f.chain(row);
    assert!(beside.around_control().is_empty());
    assert_eq!(press(&mut f, &beside, 1_000), 1, "beside the slider, the row has it");
    // What is inside the control is its own business.
    assert_eq!(around(&f, &[button], &[card]).around_control(), [card]);
}
