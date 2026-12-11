//! Soundness tests: ReadGuard lifetime & chunk growth, dispose during with_mut, Drop panic
//! isolation, Callback self-disposal & re-entrancy, stale handle detection, and runtime drop.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect_in_scope, current_scope_id, dispose_scope,
    has_current_runtime, in_scope, on_cleanup, Callback, FlatState, FlatStateOwned, FlushMode,
    LocalSignal, ReactiveError, ReactiveRuntime, ScopeId, Signal, SlabData, StoredValue, CHUNK,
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

#[test]
fn signal_with_view_allows_reading_signals_writing_local_and_creating_scopes_and_effects() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let text = Signal::new(String::from("hello"));
        let num = Signal::new(10i32);
        let local = LocalSignal::new(1i32);
        let effect_seen = Rc::new(Cell::new(0usize));

        let seen_c = Rc::clone(&effect_seen);
        let len = text.with_view(|s: &str| {
            // 1. Read a second flat Signal inside `with_view`.
            assert_eq!(num.get(), 10);
            // 2. Write a LocalSignal inside `with_view`.
            local.set(42);
            // 3. Create a child scope AND an Effect that reads `text` (subscribing via RuntimeCore
            //    while `state_slab` is borrowed read-only!).
            let child = create_child_scope(ScopeId::ROOT).expect("child");
            create_effect_in_scope(child, move || {
                let n = text.with_view(str::len) + local.get() as usize;
                seen_c.set(n);
            });
            // 4. Attempting to mutate a flat Signal while `state_slab` is read-borrowed returns
            //    `Err(ReactiveError::BorrowConflict)` cleanly instead of panicking.
            assert_eq!(num.try_set(99), Err(ReactiveError::BorrowConflict));
            s.len()
        });

        assert_eq!(len, 5);
        assert_eq!(effect_seen.get(), 5 + 42);
        text.set_str("world!!");
        assert_eq!(effect_seen.get(), 7 + 42);
    });
}

struct ReentrantDropFlat {
    val: u32,
    probe_sig: Signal<i32>,
    observed: Rc<Cell<i32>>,
}

impl Drop for ReentrantDropFlat {
    fn drop(&mut self) {
        // Reading a flat signal inside Drop proves StateSlab::borrow_mut() was already released!
        if let Ok(v) = self.probe_sig.try_peek() {
            self.observed.set(v);
        }
    }
}

impl FlatState for ReentrantDropFlat {
    const TYPE_TAG: u64 = 0x1122_3344_5566_7788;
    const FIXED_WORDS: Option<usize> = Some(1);
    type View<'a> = u32;

    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        words_out.push(self.val);
    }
    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        matches!(data, SlabData::Words([_]))
    }
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Words([w, ..]) => *w,
            _ => 0,
        }
    }
    fn encode_words(&self, out: &mut Vec<u32>) {
        out.push(self.val);
    }
    fn validate_words(words: &[u32]) -> Option<usize> {
        (!words.is_empty()).then_some(1)
    }
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        (words.first().copied().unwrap_or(0), 1)
    }
}

impl FlatStateOwned for ReentrantDropFlat {
    fn from_slab(data: SlabData<'_>) -> Self {
        Self {
            val: Self::view_from_slab(data),
            probe_sig: Signal::new(0i32),
            observed: Rc::new(Cell::new(0)),
        }
    }
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        Some((
            Self {
                val: *words.first()?,
                probe_sig: Signal::new(0i32),
                observed: Rc::new(Cell::new(0)),
            },
            1,
        ))
    }
}

#[test]
fn write_signal_try_set_on_disposed_drops_payload_outside_slab_borrow() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let probe = Signal::new(123i32);
        let observed = Rc::new(Cell::new(0i32));
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let sig = Signal::new_in_scope(
            child,
            ReentrantDropFlat {
                val: 1,
                probe_sig: probe,
                observed: Rc::clone(&observed),
            },
        );
        let ws = sig.write_only();
        dispose_scope(child);

        observed.set(0);
        let res = ws.try_set(ReentrantDropFlat {
            val: 2,
            probe_sig: probe,
            observed: Rc::clone(&observed),
        });
        assert_eq!(res, Err(ReactiveError::Disposed));
        assert_eq!(
            observed.get(),
            123,
            "rejected WriteSignal::try_set value must drop strictly outside StateSlab borrow_mut"
        );
    });
}

#[test]
fn memo_pulled_inside_untrack_still_tracks_its_own_dependencies() {
    use nativeview_reactive::{create_effect, untrack, Memo};

    let rt = ReactiveRuntime::new_auto();
    rt.run(|| {
        let open = Signal::new(false);
        let memo = Memo::new(move || if open.get() { 42 } else { 0 });

        // First pull happens inside `untrack` (e.g. `memo.peek()` or component init):
        // the caller must NOT subscribe, while `memo` itself MUST still record `open`.
        let outer_runs = Rc::new(Cell::new(0u32));
        let outer_runs_c = Rc::clone(&outer_runs);
        create_effect(move || {
            outer_runs_c.set(outer_runs_c.get() + 1);
            assert_eq!(untrack(|| memo.get()), 0);
        });
        assert_eq!(outer_runs.get(), 1);

        open.set(true);
        assert_eq!(
            outer_runs.get(),
            1,
            "outer effect read memo inside untrack and must not re-run"
        );
        assert_eq!(
            memo.get(),
            42,
            "memo evaluated inside untrack must still track its own upstream signals"
        );
    });
}

#[test]
fn nested_enter_panic_unwind_and_out_of_order_drop_are_sound() {
    use nativeview_reactive::has_current_runtime;

    assert!(!has_current_runtime());

    let rt1 = ReactiveRuntime::new_auto();
    let rt2 = ReactiveRuntime::new_auto();
    let s1 = rt1.run(|| Signal::new(10u64));
    let s2 = rt2.run(|| Signal::new(20u64));

    // 1. Nested `enter()` switches active runtime and restores outer runtime on drop.
    {
        let _g1 = rt1.enter();
        assert!(has_current_runtime());
        assert_eq!(s1.get(), 10);
        {
            let _g2 = rt2.enter();
            assert_eq!(s2.get(), 20);
            s2.set(25);
            assert_eq!(s2.get(), 25);
        }
        // Restored back to `rt1`.
        assert_eq!(s1.get(), 10);
        s1.set(15);
        assert_eq!(s1.get(), 15);
    }
    assert!(!has_current_runtime());

    // 2. Panic unwinding through a nested `enter()` restores the outer runtime cleanly.
    #[cfg(panic = "unwind")]
    {
        let _g1 = rt1.enter();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt2.run(|| {
                assert_eq!(s2.get(), 25);
                panic!("intentional nested enter panic");
            });
        }));
        assert!(caught.is_err());
        assert!(has_current_runtime());
        assert_eq!(s1.get(), 15);
    }
    assert!(!has_current_runtime());
}

#[test]
fn out_of_order_enter_guard_drop_isolated_thread() {
    use nativeview_reactive::{has_current_runtime, ReactiveError};

    let handle = std::thread::spawn(|| {
        let rt_a = ReactiveRuntime::new();
        let rt_b = ReactiveRuntime::new();
        let sig_a = rt_a.run(|| Signal::new(999u64));

        let g_a = rt_a.enter();
        let g_b = rt_b.enter();
        drop(g_a);
        // Dropping `rt_a` disposes `ScopeId::ROOT`, while `g_b.prev` keeps `RuntimeInner` alive.
        drop(rt_a);
        drop(g_b);

        assert!(has_current_runtime());
        assert_eq!(sig_a.try_read(), Err(ReactiveError::Disposed));
    });
    handle.join().expect("isolated thread must not panic");
}

type RuntimeAndGuard =
    Rc<std::cell::RefCell<Option<(ReactiveRuntime, nativeview_reactive::EnterGuard)>>>;

fn make_entered_slot(mode: FlushMode) -> RuntimeAndGuard {
    let rt = ReactiveRuntime::with_flush_mode(mode);
    let guard = rt.enter();
    Rc::new(std::cell::RefCell::new(Some((rt, guard))))
}

fn drop_runtime_then_guard(slot: &RuntimeAndGuard) {
    if let Some((rt, guard)) = slot.borrow_mut().take() {
        drop(rt);
        drop(guard);
    }
}

#[test]
fn drop_runtime_and_enter_guard_inside_memo_closure_is_sound() {
    let slot = make_entered_slot(FlushMode::Manual);
    let slot_c = Rc::clone(&slot);
    let ran = Rc::new(Cell::new(false));
    let ran_c = Rc::clone(&ran);
    let memo = nativeview_reactive::Memo::new(move || {
        ran_c.set(true);
        drop_runtime_then_guard(&slot_c);
        42u64
    });
    assert_eq!(memo.try_with(|v| *v), Err(ReactiveError::Disposed));
    assert!(ran.get());
    assert!(!has_current_runtime());
}

#[test]
fn drop_runtime_and_enter_guard_inside_read_signal_with_is_sound() {
    let slot = make_entered_slot(FlushMode::Manual);
    let rs = Signal::new(77u64).read_only();
    let out = rs.with(|v| {
        drop_runtime_then_guard(&slot);
        *v
    });
    assert_eq!(out, 77);
    assert!(!has_current_runtime());
}

struct DropGuardFlat(u32, Option<RuntimeAndGuard>, Option<RuntimeAndGuard>);

thread_local! {
    static FROM_SLAB_DROP_SLOT: std::cell::RefCell<Option<RuntimeAndGuard>> =
        const { std::cell::RefCell::new(None) };
}

impl Drop for DropGuardFlat {
    fn drop(&mut self) {
        if let Some(slot) = self.1.take() {
            drop_runtime_then_guard(&slot);
        }
    }
}

impl FlatState for DropGuardFlat {
    const TYPE_TAG: u64 = 0x55AA_1234_9876_FEDC;
    const FIXED_WORDS: Option<usize> = Some(1);
    type View<'a> = u32;
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        if let Some(ref slot) = self.2 {
            drop_runtime_then_guard(slot);
        }
        words_out.push(self.0);
    }
    fn validate_slab_bytes(data: SlabData<'_>) -> bool { matches!(data, SlabData::Words([_])) }
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data { SlabData::Words([w, ..]) => *w, _ => 0 }
    }
    fn encode_words(&self, out: &mut Vec<u32>) { out.push(self.0); }
    fn validate_words(words: &[u32]) -> Option<usize> { (!words.is_empty()).then_some(1) }
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        (words.first().copied().unwrap_or(0), 1)
    }
}

impl FlatStateOwned for DropGuardFlat {
    fn from_slab(data: SlabData<'_>) -> Self {
        FROM_SLAB_DROP_SLOT.with(|c| {
            if let Some(slot) = c.borrow_mut().take() {
                drop_runtime_then_guard(&slot);
            }
        });
        Self(Self::view_from_slab(data), None, None)
    }
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        Some((Self(*words.first()?, None, None), 1))
    }
}

#[test]
fn drop_runtime_and_enter_guard_inside_write_signal_try_set_drop_is_sound() {
    let slot = make_entered_slot(FlushMode::Auto);
    let ws = Signal::new(DropGuardFlat(1, None, None)).write_only();
    assert_eq!(ws.try_set(DropGuardFlat(2, Some(Rc::clone(&slot)), None)), Ok(()));
    assert!(!has_current_runtime());

    let slot2 = make_entered_slot(FlushMode::Manual);
    let child = create_child_scope(ScopeId::ROOT).expect("child");
    let ws2 = Signal::new_in_scope(child, DropGuardFlat(1, None, None)).write_only();
    dispose_scope(child);
    assert_eq!(
        ws2.try_set(DropGuardFlat(3, Some(Rc::clone(&slot2)), None)),
        Err(ReactiveError::Disposed)
    );
    assert!(!has_current_runtime());
}

#[test]
fn drop_runtime_and_enter_guard_inside_auto_flush_effect_is_sound() {
    let slot = make_entered_slot(FlushMode::Auto);
    let slot_c = Rc::clone(&slot);
    let sig = Signal::new(0u64);
    let runs = Rc::new(Cell::new(0u32));
    let runs_c = Rc::clone(&runs);
    nativeview_reactive::create_effect(move || {
        let v = sig.get();
        runs_c.set(runs_c.get() + 1);
        if v == 1 {
            drop_runtime_then_guard(&slot_c);
        }
    });
    assert_eq!(runs.get(), 1);
    sig.set(1);
    assert_eq!(runs.get(), 2);
    assert!(!has_current_runtime());
}

#[test]
fn drop_runtime_and_enter_guard_inside_custom_flat_state_is_sound() {
    let slot_w = make_entered_slot(FlushMode::Auto);
    let sig_w = Signal::new(DropGuardFlat(10, None, None));
    sig_w.set(DropGuardFlat(20, None, Some(Rc::clone(&slot_w))));
    assert!(!has_current_runtime());

    let slot_r = make_entered_slot(FlushMode::Manual);
    let sig_r = Signal::new(DropGuardFlat(33, None, None));
    FROM_SLAB_DROP_SLOT.with(|c| *c.borrow_mut() = Some(Rc::clone(&slot_r)));
    assert_eq!(sig_r.get().0, 33);
    assert!(!has_current_runtime());
}
