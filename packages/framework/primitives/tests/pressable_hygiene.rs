//! Edge-case tests for disabled-control hygiene, `Pressable` drag-off cancellation,
//! `ActivationLock`, cursor policies, disabled-click feedback, and IME Enter suppression.

#![cfg(feature = "button")]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_engine::tracker::PointerKey;
use nativeview_engine::InteractionTracker;
use nativeview_primitives::{
    disabled_shake_offset_px, use_activation_lock, ControlCursorPolicy,
    ControlCursorPolicyProvider, Pressable, DISABLED_SHAKE_DURATION_MS, IME_PROCESS_KEY_CODE,
};
use nativeview_reactive::{Callback, Signal};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::{CursorKind, InteractionState};
use nativeview_tables::tables::{Accessibility, AriaRole, DebugId, Interaction};
use nativeview_view::{AnyView, IntoAnyView, ReactiveSurface, Text};

fn find_test_id(store: &NodeStore, tid: &str) -> NodeId {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == tid)
        {
            return id;
        }
        for &c in store.children(id) {
            stack.push(c);
        }
    }
    panic!("missing test_id `{tid}`");
}

#[test]
fn interaction_tracker_suppresses_hover_on_disabled_node_and_descendants() {
    let parent = NodeId::from_raw(2).unwrap();
    let child = NodeId::from_raw(3).unwrap();
    let parent_of = |n: NodeId| match n {
        x if x == child => Some(parent),
        x if x == parent => Some(NodeId::ROOT),
        _ => None,
    };

    let mut tracker = InteractionTracker::new();
    let _ = tracker.pointer_move_with(PointerKey::MOUSE, Some(child), parent_of);
    assert!(tracker.state(child).contains(InteractionState::HOVER));
    assert!(tracker.state(parent).contains(InteractionState::HOVER));

    // Disabling parent immediately suppresses HOVER on both parent and hovered child.
    let dirty = tracker.set_disabled_slice(parent, true);
    assert!(dirty.contains(&parent));
    assert!(dirty.contains(&child));
    assert!(!tracker.state(parent).contains(InteractionState::HOVER));
    assert!(!tracker.state(child).contains(InteractionState::HOVER));
    assert!(tracker.state(parent).contains(InteractionState::DISABLED));

    // Re-enabling parent restores HOVER on both parent and child cleanly.
    let dirty = tracker.set_disabled_slice(parent, false);
    assert!(dirty.contains(&parent));
    assert!(dirty.contains(&child));
    assert!(tracker.state(parent).contains(InteractionState::HOVER));
    assert!(tracker.state(child).contains(InteractionState::HOVER));

    // Pressing child under a disabled parent must NEVER paint ACTIVE on child!
    let _ = tracker.set_disabled_slice(parent, true);
    let _ = tracker.pointer_down_with(PointerKey::MOUSE, [4.0, 4.0], TimestampUs(10), Some(child), parent_of);
    assert!(!tracker.state(child).contains(InteractionState::ACTIVE));
    assert!(!tracker.state(parent).contains(InteractionState::ACTIVE));
    let _ = tracker.pointer_up_with(PointerKey::MOUSE, Some(child), parent_of);

    // Disabling parent WHILE child is already active clears ACTIVE on child too.
    let _ = tracker.set_disabled_slice(parent, false);
    let _ = tracker.pointer_down_with(PointerKey::MOUSE, [4.0, 4.0], TimestampUs(11), Some(child), parent_of);
    assert!(tracker.state(child).contains(InteractionState::ACTIVE));
    let dirty = tracker.set_disabled_slice(parent, true);
    assert!(dirty.contains(&child));
    assert!(!tracker.state(child).contains(InteractionState::ACTIVE));
}

#[test]
fn pressable_drag_off_cancels_activation_and_pointer_down_intent_fires() {
    nativeview_tables::tables::register_core_tables();
    let pressed = Rc::new(Cell::new(0u32));
    let started = Rc::new(Cell::new(0u32));
    let p_cb = Rc::clone(&pressed);
    let s_cb = Rc::clone(&started);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Pressable::builder()
            .test_id("btn")
            .on_press_start(Callback::new(move |()| {
                s_cb.set(s_cb.get() + 1);
            }))
            .on_press(Callback::new(move |()| {
                p_cb.set(p_cb.get() + 1);
            }))
            .children(Text("Save").into_any_view())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let btn = find_test_id(surface.store(), "btn");

    // 1. PointerDown -> PointerLeave (drag-off) -> Press must NOT fire on_press.
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(1),
        InteractionEvent::PointerDown,
        10.0,
        10.0,
    ));
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(2),
        InteractionEvent::PointerLeave,
        200.0,
        10.0,
    ));
    batch.push_press_with_detail(SurfaceId::ROOT, btn, TimestampUs(3), 200.0, 10.0, 1);
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(started.get(), 1, "pointer-down intent should fire on primary down");
    assert_eq!(pressed.get(), 0, "drag-off must cancel pointer-initiated activation");

    // 2. Clean PointerDown -> Press (detail=1) fires on_press.
    batch.clear();
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(4),
        InteractionEvent::PointerDown,
        10.0,
        10.0,
    ));
    batch.push_press_with_detail(SurfaceId::ROOT, btn, TimestampUs(5), 10.0, 10.0, 1);
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(started.get(), 2);
    assert_eq!(pressed.get(), 1);

    // 3. PointerDown -> PointerLeave (release outside, no Press) followed by a synthetic a11y
    //    Press at control center (50, 20) (TalkBack/Flutter `detail == 0`) OR Enter KeyDown
    //    must NEVER be swallowed by stale `dragged_off`!
    batch.clear();
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(6),
        InteractionEvent::PointerDown,
        10.0,
        10.0,
    ));
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(7),
        InteractionEvent::PointerLeave,
        200.0,
        10.0,
    ));
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs(8), 50.0, 20.0);
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(
        pressed.get(),
        2,
        "stale dragged_off must not swallow subsequent TalkBack/Flutter center-coordinate a11y Press"
    );

    batch.clear();
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(9),
        InteractionEvent::PointerDown,
        10.0,
        10.0,
    ));
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        btn,
        TimestampUs(10),
        InteractionEvent::PointerLeave,
        200.0,
        10.0,
    ));
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: btn,
        timestamp: TimestampUs(11),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 13,
    });
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(pressed.get(), 3, "stale dragged_off must not block subsequent keyboard Enter");
}

#[test]
fn pressable_activation_lock_and_busy_prevent_double_fire_and_set_aria_busy() {
    nativeview_tables::tables::register_core_tables();
    let pressed = Rc::new(Cell::new(0u32));
    let p_cb = Rc::clone(&pressed);
    let lock_out = Rc::new(Cell::new(None));
    let lock_holder = Rc::clone(&lock_out);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let lock = use_activation_lock();
        lock_holder.set(Some(lock));
        let p_cb = Rc::clone(&p_cb);
        Pressable::builder()
            .test_id("submit")
            .activation_lock(lock)
            .on_press(Callback::new(move |()| {
                if lock.acquire_manual() {
                    p_cb.set(p_cb.get() + 1);
                }
            }))
            .children(Text("Submit").into_any_view())
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let btn = find_test_id(surface.store(), "submit");
    let lock = lock_out.get().expect("lock initialized");

    // Double-click in the same event batch must only fire once because acquire_manual locks immediately.
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs(1), 5.0, 5.0);
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs(2), 5.0, 5.0);
    let _ = surface.dispatch_events(batch.as_validated());
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(pressed.get(), 1, "in-flight ActivationLock must block double-click");
    assert!(
        surface.store().try_row::<Accessibility>(btn).is_some_and(|a| a.busy()),
        "locked/busy Pressable must expose aria-busy=true"
    );

    // Releasing the lock allows subsequent activation.
    {
        let _enter = surface.runtime().enter();
        lock.release();
    }
    let _ = surface.reconcile(FrameId(3));
    assert!(!surface.store().try_row::<Accessibility>(btn).is_some_and(|a| a.busy()));
    batch.clear();
    batch.push_press(SurfaceId::ROOT, btn, TimestampUs(3), 5.0, 5.0);
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(pressed.get(), 2);
}

#[test]
fn pressable_disabled_feedback_cursor_policy_and_ime_enter_guard() {
    nativeview_tables::tables::register_core_tables();
    let disabled_clicks = Rc::new(Cell::new(0u32));
    let dc_cb = Rc::clone(&disabled_clicks);
    let enabled_clicks = Rc::new(Cell::new(0u32));
    let ec_cb = Rc::clone(&enabled_clicks);
    let disabled_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let disabled_holder = Rc::clone(&disabled_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let disabled_sig = Signal::new(true);
        disabled_holder.set(Some(disabled_sig));
        let dc_cb = Rc::clone(&dc_cb);
        let ec_cb = Rc::clone(&ec_cb);
        ControlCursorPolicyProvider::builder()
            .policy(ControlCursorPolicy::Semantic)
            .children(AnyView::new((
                Pressable::builder()
                    .test_id("action-btn")
                    .disabled(disabled_sig)
                    .disabled_shake(true)
                    .on_disabled_press(Callback::new(move |()| {
                        dc_cb.set(dc_cb.get() + 1);
                    }))
                    .on_press(Callback::new(move |()| {
                        ec_cb.set(ec_cb.get() + 1);
                    }))
                    .children(Text("Action").into_any_view())
                    .build(),
                Pressable::builder()
                    .test_id("nav-link")
                    .role(AriaRole::Link)
                    .children(Text("Docs").into_any_view())
                    .build(),
            )))
            .build()
    });
    let _ = surface.reconcile(FrameId(1));
    let action_btn = find_test_id(surface.store(), "action-btn");
    let nav_link = find_test_id(surface.store(), "nav-link");
    let disabled_sig = disabled_slot.get().expect("disabled signal initialized");

    // Semantic cursor policy: disabled button is NotAllowed, enabled link is Pointer.
    assert_eq!(
        surface.store().row::<Interaction>(action_btn).cursor(),
        CursorKind::NotAllowed
    );
    assert_eq!(
        surface.store().row::<Interaction>(nav_link).cursor(),
        CursorKind::Pointer
    );

    // Primary PointerDown on disabled button invokes on_disabled_press and never on_press.
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(PointerEventInput::at(
        SurfaceId::ROOT,
        action_btn,
        TimestampUs(1),
        InteractionEvent::PointerDown,
        5.0,
        5.0,
    ));
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(disabled_clicks.get(), 1);
    assert_eq!(enabled_clicks.get(), 0);

    // Enabling button switches cursor to Default under Semantic policy (in-place control).
    {
        let _enter = surface.runtime().enter();
        disabled_sig.set(false);
    }
    let _ = surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<Interaction>(action_btn).cursor(),
        CursorKind::Default
    );

    // IME composition Enter (both `COMPOSING` flag and legacy `keyCode == 229`) must NOT fire on_press.
    batch.clear();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: action_btn,
        timestamp: TimestampUs(2),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::COMPOSING,
        key_code: 13,
    });
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: action_btn,
        timestamp: TimestampUs(3),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: IME_PROCESS_KEY_CODE,
    });
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(enabled_clicks.get(), 0, "IME Enter must never activate Pressable");

    // Non-composing Enter activates normally.
    batch.clear();
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: action_btn,
        timestamp: TimestampUs(4),
        key: "Enter",
        code: "Enter",
        flags: EventFlags::EMPTY,
        key_code: 13,
    });
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(enabled_clicks.get(), 1);

    // Reduced-motion skips disabled shake completely.
    assert_eq!(disabled_shake_offset_px(40.0, true), 0.0);
    assert_ne!(disabled_shake_offset_px(40.0, false), 0.0);
    assert_eq!(disabled_shake_offset_px(DISABLED_SHAKE_DURATION_MS, false), 0.0);
}
