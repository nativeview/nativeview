//! R4 cross-runtime isolation proofs across all public reactive handle types in both debug and
//! release builds (same-thread nested/sequential runtimes, cross-thread sends, and snapshots).

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect, dispose_scope, is_scope_alive, provide_context_in_scope,
    register_drain_hook, spawn, Callback, CopyProp, FieldSignal, LocalSignal, Memo, ReactiveError,
    ReactiveRuntime, ScopeId, Signal, StoredValue, Trigger,
};

#[test]
fn flat_local_stored_split_memo_and_erased_handles_cannot_cross_talk_between_runtimes() {
    let a = ReactiveRuntime::new_auto();
    let b = ReactiveRuntime::new_auto();

    let (sig_a, str_a, vec_a, loc_a, sv_a, memo_a, field_a, trig_a, cb_a, cp_a, scope_a, task_a, eff_a, hook_a) =
        a.run(|| {
            let sig = Signal::new(11i32);
            let s = Signal::new(String::from("alpha"));
            let v = Signal::new(vec![1u32, 2]);
            let loc = LocalSignal::new(1i32);
            let sv = StoredValue::new(100i32);
            let memo = Memo::new(move || sig.get() * 10);
            assert_eq!(memo.get(), 110);
            let trig = Trigger::new_detached();
            let field = FieldSignal::project_local(loc, trig, |x| x);
            let cb = Callback::new(|n: i32| n + 1);
            let cp = CopyProp::from_derived(move || sig.get() + 5);
            let scope = create_child_scope(ScopeId::ROOT).expect("child scope in a");
            let task = spawn(std::future::pending::<()>()).expect("task in a");
            let eff = create_effect(|| {});
            let hook = register_drain_hook(ScopeId::ROOT, || {}).expect("drain hook in a");
            (sig, s, v, loc, sv, memo, field, trig, cb, cp, scope, task, eff, hook)
        });

    let (read_a, write_a) = sig_a.split();
    let cp_flat_a = CopyProp::from_signal(sig_a);
    let cp_local_a = CopyProp::from_local(loc_a);
    let cp_memo_a = CopyProp::from_memo(memo_a);
    let read_memo_a = memo_a.read_only();
    let read_field_a = field_a.read_only();

    // Outside any runtime -> NoCurrentRuntime.
    assert_eq!(sig_a.try_read(), Err(ReactiveError::NoCurrentRuntime));
    assert_eq!(loc_a.try_with(|v| *v), Err(ReactiveError::NoCurrentRuntime));

    b.run(|| {
        // In empty runtime B -> WrongRuntime (not Disposed!).
        assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_set(99), Err(ReactiveError::WrongRuntime));
        assert!(!sig_a.is_alive());

        // Allocate matching slot indices `0@1` in runtime B.
        let sig_b = Signal::new(22i32);
        let str_b = Signal::new(String::from("beta"));
        let vec_b = Signal::new(vec![9u32]);
        let loc_b = LocalSignal::new(2i32);
        let sv_b = StoredValue::new(200i32);
        let memo_b = Memo::new(move || sig_b.get() * 10);
        assert_eq!(memo_b.get(), 220);
        let trig_b = Trigger::new_detached();
        let trig_b_hits = Rc::new(Cell::new(0u32));
        let hits_c = Rc::clone(&trig_b_hits);
        create_effect(move || {
            trig_b.track();
            hits_c.set(hits_c.get() + 1);
        });
        assert_eq!(trig_b_hits.get(), 1);
        let field_b = FieldSignal::project_local(loc_b, trig_b, |x| x);
        let cb_b = Callback::new(|n: i32| n + 100);
        let cp_b = CopyProp::from_derived(move || sig_b.get() + 5);
        let scope_b = create_child_scope(ScopeId::ROOT).expect("child scope in b");
        let task_b = spawn(std::future::pending::<()>()).expect("task in b");
        let eff_b = create_effect(|| {});
        let hook_b = register_drain_hook(ScopeId::ROOT, || {}).expect("drain hook in b");
        let (read_b, write_b) = sig_b.split();

        // Comparison & Hash: handles from different runtimes NEVER compare equal.
        assert_ne!(sig_a, sig_b);
        assert_ne!(loc_a, loc_b);
        assert_ne!(sv_a, sv_b);
        assert_ne!(read_a, read_b);
        assert_ne!(write_a, write_b);
        assert_ne!(memo_a, memo_b);
        assert_ne!(field_a, field_b);
        assert_ne!(trig_a, trig_b);
        assert_ne!(cb_a, cb_b);
        assert_ne!(cp_a, cp_b);
        assert_ne!(scope_a, scope_b);
        assert_ne!(task_a, task_b);
        assert_ne!(task_a.id(), task_b.id());
        assert_ne!(eff_a, eff_b);
        assert_ne!(hook_a, hook_b);

        let mut set = HashSet::new();
        set.insert(sig_a);
        set.insert(sig_b);
        assert_eq!(set.len(), 2);

        // Flat Signal: foreign reads/writes rejected, B's value untouched.
        assert!(!sig_a.is_alive());
        assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_peek(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_with_view(|v| v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_peek_view(|v| v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_set(99), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig_a.try_write(|v| *v = 99), Err(ReactiveError::WrongRuntime));
        sig_a.set(99);
        assert!(!sig_a.set_if_changed(99));
        assert_eq!(sig_b.get(), 22);

        // String & Vec collection helpers on foreign Signal.
        assert!(!str_a.set_str("pwned"));
        assert!(!str_a.push_str("!"));
        assert!(!str_a.clear());
        str_b.with_view(|s| assert_eq!(s, "beta"));
        vec_a.push(999);
        assert_eq!(vec_a.pop(), None);
        assert!(!vec_a.set_at(0, 999));
        assert!(!vec_a.clear());
        assert_eq!(vec_b.get(), vec![9u32]);

        // Split ReadSignal / WriteSignal.
        assert!(!read_a.is_alive());
        assert!(!write_a.is_alive());
        assert_eq!(read_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(write_a.try_set(77), Err(ReactiveError::WrongRuntime));
        assert_eq!(write_a.try_write(|v| *v = 77), Err(ReactiveError::WrongRuntime));
        write_a.set(77);
        assert_eq!(sig_b.get(), 22);

        // LocalSignal & StoredValue.
        assert!(!loc_a.is_alive());
        assert_eq!(loc_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(loc_a.try_set(44), Err(ReactiveError::WrongRuntime));
        assert_eq!(loc_a.try_write(|v| *v = 44), Err(ReactiveError::WrongRuntime));
        loc_a.set(44);
        assert_eq!(loc_b.get(), 2);

        assert!(!sv_a.is_alive());
        assert_eq!(sv_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(sv_a.try_set(999), Err(ReactiveError::WrongRuntime));
        sv_a.set(999);
        assert_eq!(sv_b.get(), 200);

        // Memo, FieldSignal, CopyProp, Callback.
        assert!(!memo_a.is_alive());
        assert_eq!(memo_a.state(), None);
        assert_eq!(memo_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(read_memo_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(memo_b.get(), 220);

        assert!(!field_a.is_alive());
        assert_eq!(field_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(read_field_a.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(field_b.get(), 2);

        assert_eq!(cp_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_flat_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_local_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_memo_a.try_with(|v| *v), Err(ReactiveError::WrongRuntime));
        assert_eq!(cp_b.get(), 27);

        assert!(!cb_a.is_alive());
        assert_eq!(cb_a.try_call(5), None);
        assert_eq!(cb_b.call(5), 105);

        // Trigger: fallible APIs reject in both debug and release; fire-and-forget no-ops in release.
        assert!(!trig_a.is_alive());
        assert_eq!(trig_a.try_track(), Err(ReactiveError::WrongRuntime));
        assert_eq!(trig_a.try_notify(), Err(ReactiveError::WrongRuntime));
        assert_eq!(trig_a.try_dispose(), Err(ReactiveError::WrongRuntime));
        #[cfg(not(debug_assertions))]
        {
            trig_a.track();
            trig_a.notify();
            trig_a.dispose();
        }
        assert!(trig_b.is_alive());
        assert_eq!(trig_b_hits.get(), 1);
        trig_b.dispose();

        // ScopeId & Task: foreign dispose/cancel never harms runtime B's matching slots.
        assert!(!is_scope_alive(scope_a));
        assert_eq!(create_child_scope(scope_a), None);
        provide_context_in_scope(scope_a, 9999u64);
        dispose_scope(scope_a);
        assert!(is_scope_alive(scope_b));

        assert!(!task_a.is_alive());
        task_a.cancel();
        assert!(task_b.is_alive());

        // Re-entering runtime A nested inside B still reads and updates A's original state.
        a.run(|| {
            assert!(sig_a.is_alive());
            assert_eq!(sig_a.get(), 11);
            assert_eq!(loc_a.get(), 1);
            assert_eq!(sv_a.get(), 100);
            assert_eq!(memo_a.get(), 110);
            assert_eq!(read_a.get(), 11);
            assert_eq!(cp_a.get(), 16);
            assert_eq!(cb_a.call(5), 6);
            assert!(is_scope_alive(scope_a));
            assert!(task_a.is_alive());
            write_a.set(12);
            assert_eq!(sig_a.get(), 12);
            assert_eq!(memo_a.get(), 120);
        });

        // Runtime B remained completely isolated during nested A execution.
        assert_eq!(sig_b.get(), 22);
        assert_eq!(loc_b.get(), 2);
        assert_eq!(memo_b.get(), 220);
    });

    // Cross-thread send of flat Signal + split WriteSignal to a third runtime C.
    let handle = std::thread::spawn(move || {
        ReactiveRuntime::new_auto().run(|| {
            let z = Signal::new(33i32);
            assert_ne!(sig_a, z);
            assert_eq!(sig_a.try_read(), Err(ReactiveError::WrongRuntime));
            assert_eq!(sig_a.try_set(88), Err(ReactiveError::WrongRuntime));
            assert_eq!(write_a.try_set(88), Err(ReactiveError::WrongRuntime));
            sig_a.set(88);
            assert_eq!(z.get(), 33);
        });
    });
    handle.join().expect("thread join");

    a.run(|| {
        assert_eq!(sig_a.get(), 12);
        trig_a.dispose();
    });
}

#[test]
fn persisted_snapshot_restoration_rebinds_cleanly_to_new_runtime_owner() {
    let rt1 = ReactiveRuntime::new_auto();
    let (sig1, snapshot) = rt1.run(|| {
        let s = Signal::persisted("r4.counter", 0i32);
        s.set(42);
        (s, rt1.dump_persisted_state())
    });

    let rt2 = ReactiveRuntime::new_auto();
    rt2.load_state_snapshot(&snapshot).expect("valid snapshot");
    rt2.run(|| {
        let sig2 = Signal::persisted("r4.counter", 0i32);
        assert_ne!(sig1, sig2);
        assert_eq!(sig2.get(), 42);
        assert_eq!(sig1.try_read(), Err(ReactiveError::WrongRuntime));
        assert_eq!(sig1.try_set(999), Err(ReactiveError::WrongRuntime));
        sig2.set(43);
        assert_eq!(sig2.get(), 43);
    });

    rt1.run(|| assert_eq!(sig1.get(), 42));
}
