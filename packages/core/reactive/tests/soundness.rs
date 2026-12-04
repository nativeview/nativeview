//! Soundness tests: ReadGuard lifetime & chunk growth, dispose during with_mut, Drop panic
//! isolation, Callback self-disposal & re-entrancy, stale handle detection, and runtime drop.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, current_scope_id, dispose_scope, has_current_runtime, in_scope, on_cleanup,
    Callback, FlushMode, LocalSignal, ReactiveError, ReactiveRuntime, ScopeId, Signal, StoredValue,
    CHUNK,
};

struct DropTracker {
    value: usize,
    drops: Rc<Cell<usize>>,
}

impl Drop for DropTracker {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}

struct PanicOnDrop {
    drops: Rc<Cell<usize>>,
    should_panic: bool,
}

impl Drop for PanicOnDrop {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
        if self.should_panic {
            #[expect(clippy::panic, reason = "intentional panic-safety test")]
            {
                panic!("intentional PanicOnDrop");
            }
        }
    }
}

#[test]
fn read_guard_outlives_reactive_runtime_without_uaf_or_double_drop() {
    let drops = Rc::new(Cell::new(0));
    let guard = {
        let rt = ReactiveRuntime::new();
        rt.run(|| {
            let sig = LocalSignal::new(DropTracker {
                value: 42,
                drops: Rc::clone(&drops),
            });
            sig.read()
        })
        // `rt` drops right here while `guard` is STILL alive!
    };

    assert_eq!(guard.value, 42);
    assert_eq!(
        drops.get(),
        0,
        "payload must NOT drop while ReadGuard holds Rc<Chunk>"
    );
    drop(guard);
    assert_eq!(
        drops.get(),
        1,
        "payload must drop exactly once when final ReadGuard drops after ReactiveRuntime"
    );
}

#[test]
fn chunk_growth_keeps_existing_read_guards_pinned_and_sound() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let first = LocalSignal::new(String::from("chunk-zero-pinned"));
        let guard = first.read();
        let addr_before = core::ptr::from_ref(&*guard) as usize;

        // Allocate across 4+ chunks (> 4 * CHUNK = 256 slots) forcing `Slab::chunks` Vec reallocation.
        let mut others = Vec::new();
        for i in 0..(CHUNK * 4 + 17) {
            others.push(LocalSignal::new(format!("slot-{i}")));
        }

        let addr_after = core::ptr::from_ref(&*guard) as usize;
        assert_eq!(addr_before, addr_after, "Chunk<T> address must remain pinned");
        assert_eq!(&*guard, "chunk-zero-pinned");
        assert_eq!(others[CHUNK * 3].get(), format!("slot-{}", CHUNK * 3));
        drop(guard);
    });
}

#[test]
fn dispose_scope_during_with_mut_defers_drop_until_closure_exits() {
    let rt = ReactiveRuntime::new();
    let drops = Rc::new(Cell::new(0));
    let drops_c = Rc::clone(&drops);

    rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child scope");
        let sig = LocalSignal::new_in_scope(
            child,
            DropTracker {
                value: 10,
                drops: Rc::clone(&drops_c),
            },
        );

        sig.with_mut(|tracker| {
            tracker.value = 99;
            // Dispose owning scope while exclusive borrow is active (`borrow_count == -1`)!
            dispose_scope(child);
            assert_eq!(
                drops_c.get(),
                0,
                "drop must be deferred while with_mut guard is active"
            );
            assert_eq!(tracker.value, 99);
            assert!(!sig.is_alive(), "handle must already appear disposed");
        });

        assert_eq!(
            drops_c.get(),
            1,
            "deferred drop must execute immediately when with_mut guard exits"
        );
        assert_eq!(sig.try_read().err(), Some(ReactiveError::Disposed));
    });
}

#[test]
fn panic_in_drop_and_cleanup_does_not_double_drop_or_skip_siblings() {
    let rt = ReactiveRuntime::new();
    let drops = Rc::new(Cell::new(0));
    let sibling_ran = Rc::new(Cell::new(false));
    let cleanup_order = Rc::new(std::cell::RefCell::new(Vec::<&'static str>::new()));

    rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let drops_c = Rc::clone(&drops);
        let sib_c = Rc::clone(&sibling_ran);
        let ord_a = Rc::clone(&cleanup_order);
        let ord_b = Rc::clone(&cleanup_order);

        in_scope(child, || {
            let _sig = LocalSignal::new(PanicOnDrop {
                drops: Rc::clone(&drops_c),
                should_panic: cfg!(panic = "unwind"),
            });
            on_cleanup(move || {
                ord_a.borrow_mut().push("first_registered_runs_second");
                sib_c.set(true);
            });
            on_cleanup(move || {
                ord_b.borrow_mut().push("second_registered_runs_first");
                #[cfg(panic = "unwind")]
                panic!("intentional cleanup panic");
            });
        });

        dispose_scope(child);
        assert!(sibling_ran.get(), "sibling cleanup must still execute after panic");
        assert_eq!(
            *cleanup_order.borrow(),
            vec!["second_registered_runs_first", "first_registered_runs_second"]
        );
        assert_eq!(drops.get(), 1, "PanicOnDrop must be dropped exactly once (no double drop)");
    });
}

#[test]
fn callback_self_disposal_and_reentrancy_are_sound() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let depth_seen = Rc::new(Cell::new(0u32));
        let self_slot = StoredValue::new(Option::<Callback<u32, u32>>::None);

        let depth_c = Rc::clone(&depth_seen);
        let cb = in_scope(child, || {
            let cb = Callback::new(move |n: u32| -> u32 {
                assert_eq!(current_scope_id(), child);
                depth_c.set(depth_c.get() + 1);
                if n > 0 {
                    let me = self_slot.get().expect("callback stored");
                    let sub = me.call(n - 1);
                    return sub + 1;
                }
                // Self-dispose owning scope at base case!
                dispose_scope(child);
                0
            });
            self_slot.set(Some(cb));
            cb
        });

        let result = cb.call(3);
        assert_eq!(result, 3);
        assert_eq!(depth_seen.get(), 4);
        assert!(!cb.is_alive());
        assert_eq!(cb.try_call(1), None);
    });
}

#[test]
fn stale_handles_reject_access_after_slot_recycling() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let s1 = create_child_scope(ScopeId::ROOT).expect("s1");
        let old_flat = Signal::new_in_scope(s1, 10i32);
        let old_local = LocalSignal::new_in_scope(s1, String::from("old"));
        let old_stored = StoredValue::new_in_scope(s1, 77u64);
        let old_read = old_flat.read_only();
        let old_write = old_flat.write_only();

        dispose_scope(s1);

        // Allocate fresh handles that recycle the exact same slot indices!
        let s2 = create_child_scope(ScopeId::ROOT).expect("s2");
        let new_flat = Signal::new_in_scope(s2, 20i32);
        let new_local = LocalSignal::new_in_scope(s2, String::from("new"));
        let new_stored = StoredValue::new_in_scope(s2, 88u64);

        assert!(!old_flat.is_alive());
        assert!(!old_local.is_alive());
        assert!(!old_stored.is_alive());
        assert!(!old_read.is_alive());
        assert!(!old_write.is_alive());

        assert_eq!(old_flat.try_read().err(), Some(ReactiveError::Disposed));
        assert_eq!(old_flat.try_set(999).err(), Some(ReactiveError::Disposed));
        assert_eq!(old_read.try_read().err(), Some(ReactiveError::Disposed));
        assert_eq!(old_write.try_set(999).err(), Some(ReactiveError::Disposed));
        assert_eq!(old_local.try_read().err(), Some(ReactiveError::Disposed));
        assert_eq!(old_stored.try_read().err(), Some(ReactiveError::Disposed));

        assert_eq!(new_flat.get(), 20);
        assert_eq!(new_local.get(), "new");
        assert_eq!(new_stored.get(), 88);
    });
}

#[test]
fn runtime_drop_keeps_runtime_entered_during_root_cleanups() {
    let saw_runtime = Rc::new(Cell::new(false));
    let saw_disposed = Rc::new(Cell::new(false));
    {
        let rt = ReactiveRuntime::new();
        let saw_rt = Rc::clone(&saw_runtime);
        let saw_disp = Rc::clone(&saw_disposed);
        rt.run(|| {
            let sig = Signal::new(1i32);
            on_cleanup(move || {
                // Runtime MUST still be entered during Drop -> dispose_scope(ROOT)!
                saw_rt.set(has_current_runtime());
                // Writing to a signal during teardown must never panic with NoCurrentRuntime.
                let res = sig.try_set(2);
                saw_disp.set(res.is_ok() || res == Err(ReactiveError::Disposed));
            });
        });
    }
    assert!(saw_runtime.get());
    assert!(saw_disposed.get());
}
