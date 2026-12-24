//! Bounded transactional & burst-coalescing `UndoRedoStack<T>` + `use_undo_redo` tests.

use std::cell::Cell;
use std::hint::black_box;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_reactive::{create_effect, FlushMode, ReactiveRuntime};
use nativeview_ui::prelude::*;
use nativeview_view::{component, view, Node, View};

use crate::common::UiHarness;

#[test]
fn history_bounded_eviction_and_redo_branch_clearing() {
    // max_depth = 3 => up to 3 undo steps (4 total snapshots).
    let mut stack = UndoRedoStack::with_config(0u32, 3, 500);
    assert_eq!(stack.len(), 1);
    assert_eq!(stack.max_depth(), 3);
    assert!(!stack.can_undo());
    assert!(!stack.can_redo());

    for v in 1..=10u32 {
        stack.push(v);
        assert!(stack.len() <= 4);
    }
    assert_eq!(stack.len(), 4);
    assert_eq!(*stack.current(), 10);
    assert_eq!(stack.undo_len(), 3);
    assert_eq!(stack.redo_len(), 0);

    // Oldest entries (0..=6) were evicted; stack holds [7, 8, 9, 10].
    assert_eq!(stack.undo(), Some(&9));
    assert_eq!(stack.undo(), Some(&8));
    assert_eq!(stack.undo(), Some(&7));
    assert_eq!(stack.undo(), None);
    assert_eq!(stack.redo(), Some(&8));

    // Pushing a new state truncates the redo branch [9, 10].
    stack.push(99);
    assert!(!stack.can_redo());
    assert_eq!(stack.redo(), None);
    assert_eq!(*stack.current(), 99);
    assert_eq!(stack.undo(), Some(&8));
    assert_eq!(stack.redo(), Some(&99));

    // clear_history retains current() as sole baseline.
    stack.clear_history();
    assert_eq!(stack.len(), 1);
    assert_eq!(*stack.current(), 99);
    assert!(!stack.can_undo());
    assert!(!stack.can_redo());

    // Edge case: max_depth == 0 keeps only the current baseline.
    let mut tiny = UndoRedoStack::with_config("a", 0, 500);
    assert_eq!(tiny.max_depth(), 0);
    tiny.push("b");
    assert_eq!(tiny.len(), 1);
    assert_eq!(*tiny.current(), "b");
    assert!(!tiny.can_undo());

    // with_max_depth mid-history MUST NEVER evict current(): evict front up to cursor, then redo tail.
    let mut mid = UndoRedoStack::with_config(0u32, 10, 500);
    for v in 1..=4u32 {
        mid.push(v);
    }
    // entries = [0, 1, 2, 3, 4], undo back to 1 (cursor = 1, undo = [0], redo = [2, 3, 4]).
    assert_eq!(mid.undo(), Some(&3));
    assert_eq!(mid.undo(), Some(&2));
    assert_eq!(mid.undo(), Some(&1));
    assert_eq!(*mid.current(), 1);
    let mut mid = mid.with_max_depth(2); // max_entries = 3 -> evicts 0 (front), then 4 (back) -> [1, 2, 3], cursor = 0
    assert_eq!(*mid.current(), 1);
    assert_eq!(mid.len(), 3);
    assert_eq!(mid.undo_len(), 0);
    assert_eq!(mid.redo_len(), 2);
    assert_eq!(mid.redo(), Some(&2));
    assert_eq!(mid.redo(), Some(&3));
    assert_eq!(mid.redo(), None);

    // Shrinking to max_depth == 0 from middle preserves exact current().
    assert_eq!(mid.undo(), Some(&2));
    let mut shrunk = mid.with_max_depth(0);
    assert_eq!(*shrunk.current(), 2);
    assert_eq!(shrunk.len(), 1);
    assert_eq!(shrunk.undo(), None);
    assert_eq!(shrunk.redo(), None);
}

#[test]
fn history_burst_coalescing_window_and_keys() {
    let mut stack = UndoRedoStack::with_config(String::new(), 32, 400);
    let typing = coalesce_key("typing");
    let format = coalesce_key("format");

    // Rapid typing burst within 400ms coalesces into a single undoable step.
    stack.push_coalesced("h".into(), typing, 1000);
    stack.push_coalesced("he".into(), typing, 1120);
    stack.push_coalesced("hel".into(), typing, 1300);
    stack.push_coalesced("hello".into(), typing, 1500);
    assert_eq!(stack.len(), 2);
    assert_eq!(stack.current(), "hello");

    // Pause longer than window (2100 - 1500 = 600 > 400) starts a new undo entry.
    stack.push_coalesced("hello world".into(), typing, 2100);
    assert_eq!(stack.len(), 3);

    // Different coalesce key starts a new undo entry even within window.
    stack.push_coalesced("HELLO WORLD".into(), format, 2150);
    assert_eq!(stack.len(), 4);

    // Non-monotonic timestamp starts a new entry instead of corrupting previous.
    stack.push_coalesced("HELLO WORLD!".into(), format, 2000);
    assert_eq!(stack.len(), 5);

    assert_eq!(stack.undo().map(String::as_str), Some("HELLO WORLD"));
    assert_eq!(stack.undo().map(String::as_str), Some("hello world"));
    assert_eq!(stack.undo().map(String::as_str), Some("hello"));
    assert_eq!(stack.undo().map(String::as_str), Some(""));
    assert_eq!(stack.undo(), None);
}

#[test]
fn history_nested_transactions_and_abort_rollback() {
    let mut stack = UndoRedoStack::with_config(10i32, 16, 500);

    // Outer commit collapses multiple pushes into one undo step.
    stack.begin_transaction();
    assert!(stack.in_transaction());
    assert!(!stack.can_undo());
    stack.push(20);
    stack.push(30);
    assert_eq!(*stack.current(), 30);
    assert_eq!(stack.len(), 1);
    assert!(stack.commit_transaction());
    assert!(!stack.in_transaction());
    assert_eq!(stack.len(), 2);
    assert_eq!(*stack.current(), 30);

    // Nested transaction: inner aborts cleanly back to outer working state, then outer commits.
    stack.begin_transaction();
    stack.push(40);
    stack.begin_transaction();
    assert_eq!(stack.transaction_depth(), 2);
    stack.push(50);
    stack.push(60);
    assert_eq!(*stack.current(), 60);
    assert!(stack.abort_transaction());
    assert_eq!(stack.transaction_depth(), 1);
    assert_eq!(*stack.current(), 40);
    assert!(stack.commit_transaction());
    assert_eq!(stack.len(), 3);
    assert_eq!(*stack.current(), 40);

    // Nested transaction: inner commits into outer, then outer aborts -> full rollback.
    stack.begin_transaction();
    stack.push(70);
    stack.begin_transaction();
    stack.push(80);
    assert!(stack.commit_transaction());
    assert_eq!(*stack.current(), 80);
    assert!(stack.abort_transaction());
    assert!(!stack.in_transaction());
    assert_eq!(*stack.current(), 40);
    assert_eq!(stack.len(), 3);

    // Empty transaction commits as a no-op; stray commit/abort returns false.
    stack.begin_transaction();
    assert!(stack.commit_transaction());
    assert_eq!(stack.len(), 3);
    assert!(!stack.commit_transaction());
    assert!(!stack.abort_transaction());

    // Undo verifies exact history [10, 30, 40].
    assert_eq!(stack.undo(), Some(&30));
    assert_eq!(stack.undo(), Some(&10));
    assert_eq!(stack.undo(), None);
}

#[test]
fn history_steady_state_zero_alloc_with_positive_control() {
    let (_, probe) = nativeview_test_support::count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let mut stack = UndoRedoStack::with_config(0u64, 16, 500);
    for i in 1..=20u64 {
        stack.push(i);
    }

    let (_, allocs) = nativeview_test_support::count_allocs(|| {
        for _ in 0..10 {
            assert!(stack.can_undo());
            black_box(stack.undo());
        }
        for _ in 0..10 {
            assert!(stack.can_redo());
            black_box(stack.redo());
        }
        // Steady-state bounded pushes and coalesced pushes reuse ring capacity without allocating.
        stack.push(21);
        stack.push_coalesced(22, 7, 100);
        stack.push_coalesced(23, 7, 250);
        black_box((stack.can_undo(), stack.can_redo(), stack.undo_len(), stack.redo_len()));
    });
    assert_eq!(
        allocs, 0,
        "UndoRedoStack steady-state undo/redo/can_undo/can_redo/push must allocate 0 bytes"
    );
}

#[component]
fn UndoRedoReactiveApp() -> impl View {
    let history = use_undo_redo(0i32);

    let content = view! {
        Text(test_id: "undo-val", move || format!("{}", history.current()))
        Text(
            test_id: "undo-flags",
            move || format!("{}:{}", history.can_undo(), history.can_redo()),
        )
        Button(
            test_id: "btn-inc",
            on_press: move |()| history.push(history.peek_current(|v| v + 1)),
        ) { "Inc" }
        Button(
            test_id: "btn-undo",
            on_press: move |()| {
                history.undo();
            },
        ) { "Undo" }
        Button(
            test_id: "btn-redo",
            on_press: move |()| {
                history.redo();
            },
        ) { "Redo" }
    };

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            {Node::new()
                .test_id("undo-host")
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let _ = handle_undo_redo_key(history, cx.event());
                })
                .child(content)}
        }
    }
}

#[test]
fn reactive_use_undo_redo_and_keyboard_shortcuts_respect_composing() {
    assert_eq!(
        match_undo_redo_key("z", true, false, false, false, false),
        Some(UndoRedoKeyAction::Undo)
    );
    assert_eq!(
        match_undo_redo_key("z", false, true, false, false, false),
        Some(UndoRedoKeyAction::Undo)
    );
    assert_eq!(
        match_undo_redo_key("Z", true, false, true, false, false),
        Some(UndoRedoKeyAction::Redo)
    );
    assert_eq!(
        match_undo_redo_key("z", false, true, true, false, false),
        Some(UndoRedoKeyAction::Redo)
    );
    assert_eq!(
        match_undo_redo_key("y", false, true, false, false, false),
        Some(UndoRedoKeyAction::Redo)
    );
    // Composing IME and Alt chords are never intercepted.
    assert_eq!(match_undo_redo_key("z", true, false, false, false, true), None);
    assert_eq!(match_undo_redo_key("z", false, true, false, true, false), None);

    let mut h = UiHarness::new(|| UndoRedoReactiveApp::builder().build());
    assert_eq!(h.text_of("undo-val"), "0");
    assert_eq!(h.text_of("undo-flags"), "false:false");

    h.press("btn-inc");
    h.press("btn-inc");
    assert_eq!(h.text_of("undo-val"), "2");
    assert_eq!(h.text_of("undo-flags"), "true:false");

    let host_id = h.find("undo-host");
    let dispatch_key = |h: &mut UiHarness, key: &str, flags: EventFlags| {
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: host_id, timestamp: TimestampUs(1), key, code: "", flags, key_code: 0 });
        assert!(h.dispatch_events(batch.as_validated()));
        h.render();
    };

    // Composing Cmd+Z must be ignored.
    dispatch_key(&mut h, "z", EventFlags::MOD_META.union(EventFlags::COMPOSING));
    assert_eq!(h.text_of("undo-val"), "2");

    // Cmd+Z undoes 2 -> 1.
    dispatch_key(&mut h, "z", EventFlags::MOD_META);
    assert_eq!(h.text_of("undo-val"), "1");
    assert_eq!(h.text_of("undo-flags"), "true:true");

    // Ctrl+Z undoes 1 -> 0.
    dispatch_key(&mut h, "z", EventFlags::MOD_CTRL);
    assert_eq!(h.text_of("undo-val"), "0");
    assert_eq!(h.text_of("undo-flags"), "false:true");

    // Cmd+Shift+Z redoes 0 -> 1.
    dispatch_key(&mut h, "z", EventFlags::MOD_META.union(EventFlags::MOD_SHIFT));
    assert_eq!(h.text_of("undo-val"), "1");

    // Ctrl+Y redoes 1 -> 2.
    dispatch_key(&mut h, "y", EventFlags::MOD_CTRL);
    assert_eq!(h.text_of("undo-val"), "2");
    assert_eq!(h.text_of("undo-flags"), "true:false");
}

#[test]
fn reactive_undo_redo_in_transaction_updates_without_spurious_current_rerun() {
    let current_runs = Rc::new(Cell::new(0u32));
    let tx_runs = Rc::new(Cell::new(0u32));
    let last_in_tx = Rc::new(Cell::new(false));
    let cur_runs_c = current_runs.clone();
    let tx_runs_c = tx_runs.clone();
    let last_in_tx_c = last_in_tx.clone();

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let handle = use_undo_redo(10i32);
        create_effect(move || {
            let _ = handle.current();
            cur_runs_c.set(cur_runs_c.get() + 1);
        });
        create_effect(move || {
            last_in_tx_c.set(handle.in_transaction());
            tx_runs_c.set(tx_runs_c.get() + 1);
        });

        assert_eq!(current_runs.get(), 1);
        assert_eq!(tx_runs.get(), 1);
        assert!(!last_in_tx.get());

        // begin_transaction notifies in_transaction() subscribers WITHOUT re-running current() readers.
        handle.begin_transaction();
        assert!(last_in_tx.get());
        assert_eq!(tx_runs.get(), 2);
        assert_eq!(current_runs.get(), 1);

        // Nested begin_transaction keeps in_transaction == true without redundant notification.
        handle.begin_transaction();
        assert!(last_in_tx.get());
        assert_eq!(tx_runs.get(), 2);
        assert_eq!(current_runs.get(), 1);

        handle.push(20);
        assert_eq!(current_runs.get(), 2);

        // Inner abort leaves outer transaction open (in_transaction stays true).
        assert!(handle.abort_transaction());
        assert!(last_in_tx.get());
        assert_eq!(tx_runs.get(), 2);

        // Outer commit closes transaction -> in_transaction() reactively transitions to false.
        assert!(handle.commit_transaction());
        assert!(!last_in_tx.get());
        assert_eq!(tx_runs.get(), 3);
    });
}

#[test]
fn a_burst_can_be_ended_and_steps_can_be_looked_at_without_moving() {
    let mut h = UndoRedoStack::new(0);
    assert_eq!((h.peek_undo(), h.peek_redo()), (None, None));
    h.push_coalesced(1, 7, 10);
    h.push_coalesced(2, 7, 11);
    h.end_burst();
    h.push_coalesced(3, 7, 12);
    assert_eq!((h.undo_len(), h.peek_undo(), h.current()), (2, Some(&2), &3));
    assert_eq!(h.undo(), Some(&2));
    assert_eq!((h.peek_undo(), h.peek_redo()), (Some(&0), Some(&3)));
    assert_eq!(h.current(), &2);
    h.begin_transaction();
    assert_eq!((h.peek_undo(), h.peek_redo()), (None, None), "no steps inside a transaction");
}
