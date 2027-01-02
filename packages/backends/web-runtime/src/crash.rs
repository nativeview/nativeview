//! Re-entrancy-guarded crash observability hooks (`std::panic::set_hook`, `window.onerror`,
//! `unhandledrejection`, and `WebAssembly.RuntimeError` trap reporting).
//!
//! The panic hook is installed at most once via [`std::sync::Once`] and delegates to an active
//! registry of token-keyed recorders so repeatedly installing and dropping [`CrashReporterGuard`]
//! never leaks closures or chains nested panic hooks.

use std::cell::Cell;
use std::fmt;
use std::panic::PanicHookInfo;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};

use crate::host_direct::lock_unpoisoned;

/// Classification of a captured crash or unhandled browser runtime failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrashKind {
    /// A Rust panic intercepted via `std::panic::set_hook`.
    RustPanic,
    /// An uncaught JavaScript error delivered by `window`'s `error` event.
    WindowError,
    /// An unhandled Promise rejection delivered by `window`'s `unhandledrejection` event.
    UnhandledRejection,
    /// A `WebAssembly.RuntimeError` trap reported from the JS/WASM host seam.
    WasmTrap,
}

impl CrashKind {
    /// Canonical snake_case wire/JS string representation matching `window.__nvOnCrash`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RustPanic => "rust_panic",
            Self::WindowError => "window_error",
            Self::UnhandledRejection => "unhandled_rejection",
            Self::WasmTrap => "wasm_trap",
        }
    }
}

impl fmt::Display for CrashKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured crash diagnostic delivered to registered recorders and `window.__nvOnCrash`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashReport {
    /// Category of failure.
    pub kind: CrashKind,
    /// Human-readable diagnostic message.
    pub message: String,
    /// Optional `file:line:column` source location (from `PanicHookInfo::location()` or
    /// `ErrorEvent` coordinates).
    pub location: Option<String>,
    /// Optional JS or native stack trace string.
    pub stack: Option<String>,
    /// `true` when the failure aborts or poisons the active runtime instance (e.g. `wasm32`
    /// `panic = "abort"` or a `WebAssembly.RuntimeError` trap).
    pub fatal: bool,
}

type RecorderFn = Arc<dyn Fn(&CrashReport) + Send + Sync + 'static>;

/// A registered crash recorder. Dropping its last clone runs any captured destructors inside a
/// catch boundary (when unwinding is enabled) so teardown never unwinds through dispatch or guard
/// removal. Must never be dropped while [`RECORDERS`] is locked.
#[derive(Clone)]
struct Recorder(Option<RecorderFn>);

impl Recorder {
    fn new(recorder: impl Fn(&CrashReport) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(recorder)))
    }

    fn call(&self, report: &CrashReport) {
        let Some(cb) = self.0.as_deref() else {
            return;
        };
        let _ = nativeview_abi::catch_unwind_contained(|| cb(report));
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(arc) = self.0.take() {
            let _ = nativeview_abi::drop_contained(arc);
        }
    }
}

static NEXT_RECORDER_ID: AtomicU64 = AtomicU64::new(1);
static PANIC_HOOK_ONCE: Once = Once::new();
static RECORDERS: Mutex<Vec<(u64, Recorder)>> = Mutex::new(Vec::new());

thread_local! {
    static IN_CRASH_HANDLER: Cell<bool> = const { Cell::new(false) };
}

struct ReentrancyGuard;

impl ReentrancyGuard {
    fn try_enter() -> Option<Self> {
        IN_CRASH_HANDLER.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for ReentrancyGuard {
    fn drop(&mut self) {
        IN_CRASH_HANDLER.with(|flag| flag.set(false));
    }
}

/// RAII handle keeping a registered crash recorder active until dropped.
///
/// Dropping the guard removes only its own registration without disturbing sibling recorders or
/// leaking panic-hook closures.
#[derive(Debug)]
pub struct CrashReporterGuard {
    id: u64,
    active: bool,
}

impl CrashReporterGuard {
    /// Explicitly unregisters this crash recorder (idempotent).
    pub fn uninstall(mut self) {
        self.remove();
    }

    fn remove(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        // The recorder goes after the lock: what it owns may panic when it is dropped, and the panic hook
        // needs the lock, or it may remove another recorder.
        let removed = {
            let mut recorders = lock_unpoisoned(&RECORDERS);
            recorders.iter().position(|(id, _)| *id == self.id).map(|at| recorders.remove(at))
        };
        drop(removed);
    }
}

impl Drop for CrashReporterGuard {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Installs the global `std::panic::set_hook` bridge (at most once per process, chaining to the
/// previous hook) and registers `recorder` for all [`CrashReport`] events until the returned
/// [`CrashReporterGuard`] is dropped.
///
/// `recorder` runs on the thread that panicked, and that thread still holds its locks. A recorder that
/// waits for one of them freezes the thread, so let it send the report or use `try_lock`. When it panics
/// itself during a Rust panic, the standard library ends the process.
///
/// On `wasm32` browsers, prefer [`crate::install_crash_reporter`], which additionally attaches
/// `window` `error` and `unhandledrejection` listeners with matching RAII teardown.
#[must_use]
pub fn install_panic_reporter<F>(recorder: F) -> CrashReporterGuard
where
    F: Fn(&CrashReport) + Send + Sync + 'static,
{
    ensure_panic_hook_installed();
    let id = NEXT_RECORDER_ID.fetch_add(1, Ordering::Relaxed);
    let cb = Recorder::new(recorder);
    lock_unpoisoned(&RECORDERS).push((id, cb));
    CrashReporterGuard { id, active: true }
}

/// Dispatches `report` to every active recorder and (on `wasm32`) to `window.__nvOnCrash`,
/// protected by a thread-local re-entrancy guard so recursive errors inside a crash hook never cause
/// infinite recursion. Outside of a panic, a recorder that panics does not keep the others from running.
///
/// Returns `true` when dispatched, or `false` if suppressed due to active re-entrancy.
pub fn record_crash(report: &CrashReport) -> bool {
    let Some(_guard) = ReentrancyGuard::try_enter() else {
        return false;
    };

    let callbacks: Vec<Recorder> = {
        let guard = lock_unpoisoned(&RECORDERS);
        guard.iter().map(|(_, cb)| cb.clone()).collect()
    };

    for cb in callbacks {
        cb.call(report);
    }

    #[cfg(target_arch = "wasm32")]
    crate::wasm::crash::dispatch_window_on_crash(report);

    true
}

/// Reports a `WebAssembly.RuntimeError` trap from the JS/WASM host seam as a fatal
/// [`CrashKind::WasmTrap`] report.
pub fn report_wasm_trap(message: impl Into<String>, stack: Option<String>) -> bool {
    let report = CrashReport {
        kind: CrashKind::WasmTrap,
        message: message.into(),
        location: None,
        stack,
        fatal: true,
    };
    record_crash(&report)
}

/// Extracts a [`CrashReport`] from a Rust [`PanicHookInfo`].
#[must_use]
pub fn crash_report_from_panic_info(info: &PanicHookInfo<'_>, stack: Option<String>) -> CrashReport {
    let message = info
        .payload_as_str()
        .unwrap_or("panic occurred (non-string payload)")
        .to_owned();
    let location = info
        .location()
        .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
    CrashReport {
        kind: CrashKind::RustPanic,
        message,
        location,
        stack,
        fatal: cfg!(panic = "abort"),
    }
}

/// Deterministic ref-count transition helper for shared host event listener attachment (`0 -> 1`
/// attaches once; `1 -> 0` detaches once; extra releases are no-ops).
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Default)]
pub(crate) struct ListenerRefCounter {
    count: usize,
}

#[cfg(any(target_arch = "wasm32", test))]
impl ListenerRefCounter {
    /// Increments the active count and returns `true` iff this transitioned `0 -> 1` (attach).
    pub(crate) fn acquire(&mut self) -> bool {
        let should_attach = self.count == 0;
        self.count = self.count.saturating_add(1);
        should_attach
    }

    /// Decrements the active count and returns `true` iff this transitioned `1 -> 0` (detach).
    pub(crate) fn release(&mut self) -> bool {
        if self.count == 0 {
            return false;
        }
        self.count -= 1;
        self.count == 0
    }

    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.count
    }
}

fn has_active_recorders() -> bool {
    !lock_unpoisoned(&RECORDERS).is_empty()
}

fn ensure_panic_hook_installed() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Check re-entrancy BEFORE capturing a JS stack or touching crash hooks.
            if IN_CRASH_HANDLER.with(Cell::get) {
                return;
            }
            if has_active_recorders() {
                #[cfg(target_arch = "wasm32")]
                let stack = crate::wasm::crash::capture_js_stack();
                #[cfg(not(target_arch = "wasm32"))]
                let stack = None;

                let report = crash_report_from_panic_info(info, stack);
                let _ = record_crash(&report);
            }
            prev(info);
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    /// Registers a recorder that sends on the reports whose message begins with `tag`: every test of the
    /// process, and every panic in it, reaches the recorders of all others.
    fn reporter(tag: &'static str) -> (CrashReporterGuard, Receiver<CrashReport>) {
        let (sender, reports) = channel();
        let guard = install_panic_reporter(move |report| {
            if report.message.starts_with(tag) {
                let _ = sender.send(report.clone());
            }
        });
        (guard, reports)
    }

    fn report(message: &str) -> CrashReport {
        CrashReport {
            kind: CrashKind::WindowError,
            message: message.into(),
            location: Some("app.js:10:4".into()),
            stack: Some("at init (app.js:10:4)".into()),
            fatal: false,
        }
    }

    /// Runs `work` on a thread of its own and fails when it does not end.
    fn ends(work: impl FnOnce() + Send + 'static) {
        let (sender, done) = channel();
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            let _ = sender.send(());
        });
        done.recv_timeout(Duration::from_secs(20)).expect("the crash code waits for itself");
    }

    #[test]
    fn record_crash_fans_out_and_guard_drop_removes_only_self() {
        let (guard_a, seen_a) = reporter("fan-out");
        let (guard_b, seen_b) = reporter("fan-out");

        let first = report("fan-out: ReferenceError");
        assert!(record_crash(&first));
        assert_eq!(seen_a.try_iter().collect::<Vec<_>>(), std::slice::from_ref(&first));
        assert_eq!(seen_b.try_iter().collect::<Vec<_>>(), [first]);

        drop(guard_a);
        assert!(report_wasm_trap("fan-out: unreachable executed", Some("wasm-func[1]".into())));
        assert_eq!(seen_a.try_iter().count(), 0, "a dropped guard gets no further reports");
        let trap = seen_b.try_recv().unwrap();
        assert_eq!((trap.kind, trap.fatal), (CrashKind::WasmTrap, true));
        assert!(seen_b.try_recv().is_err());

        guard_b.uninstall();
        assert!(record_crash(&report("fan-out: nobody listens")));
        assert_eq!(seen_b.try_iter().count(), 0);
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn reentrant_crash_and_panicking_recorder_do_not_recurse_or_stick_guard() {
        let (sender, nested) = channel();
        let _guard = install_panic_reporter(move |r| {
            if r.message.starts_with("reentrant") {
                let _ = sender.send(record_crash(r));
                assert!(r.message != "reentrant: panic", "recorder threw inside crash hook");
            }
        });
        let (_later, seen_later) = reporter("reentrant");

        assert!(record_crash(&report("reentrant: panic")));
        assert_eq!(nested.try_iter().collect::<Vec<_>>(), [false], "a crash inside the handler is suppressed");
        assert_eq!(seen_later.try_iter().count(), 1, "the next recorder still gets the report");

        assert!(record_crash(&report("reentrant: after it")), "the panic did not leave the handler closed");
        assert_eq!(nested.try_iter().collect::<Vec<_>>(), [false]);
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn panic_hook_captures_rust_panic_message_and_location() {
        let (_guard, seen) = reporter("hook");
        assert!(std::panic::catch_unwind(|| panic!("hook: a panic")).is_err());
        let reports: Vec<_> = seen.try_iter().collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].kind, CrashKind::RustPanic);
        assert_eq!(reports[0].message, "hook: a panic");
        let location = reports[0].location.as_deref();
        assert!(location.is_some_and(|loc| loc.contains("crash.rs")), "file:line:col, got {location:?}");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn threads_that_panic_together_do_not_wait_for_each_other() {
        const THREADS: usize = 8;
        const PANICS: usize = 50;
        let (_guard, seen) = reporter("together");
        ends(|| {
            std::thread::scope(|scope| {
                for _ in 0..THREADS {
                    scope.spawn(|| {
                        for _ in 0..PANICS {
                            // Recorders come and go meanwhile.
                            let _mine = install_panic_reporter(|_| {});
                            let _ = std::panic::catch_unwind(|| panic!("together"));
                        }
                    });
                }
            });
        });
        assert_eq!(seen.try_iter().count(), THREADS * PANICS, "no report is lost");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_recorder_whose_captures_panic_on_drop_does_not_freeze_the_thread() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("on-drop: a panic");
            }
        }
        let (_guard, seen) = reporter("on-drop");
        ends(|| {
            let captured = PanicsOnDrop;
            install_panic_reporter(move |_| {
                let _ = &captured;
            })
            .uninstall();
        });
        assert_eq!(seen.try_iter().count(), 1);
    }

    #[test]
    fn a_recorder_may_own_the_guard_of_another_one() {
        let (inner, seen) = reporter("owned");
        ends(move || {
            drop(install_panic_reporter(move |_| {
                let _ = &inner;
            }));
        });
        assert!(record_crash(&report("owned")));
        assert_eq!(seen.try_iter().count(), 0, "both are gone");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_recorder_that_removes_itself_and_panics_on_drop_does_not_stop_dispatch() {
        use std::sync::atomic::AtomicBool;
        struct Bomb(Arc<AtomicBool>);
        impl Drop for Bomb {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                panic!("self-drop: recorder drop");
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let slot: Arc<Mutex<Option<CrashReporterGuard>>> = Arc::new(Mutex::new(None));
        let s = Arc::clone(&slot);
        let bomb = Bomb(Arc::clone(&dropped));
        *lock_unpoisoned(&slot) = Some(install_panic_reporter(move |r| {
            let _ = &bomb;
            if r.message == "self-drop: trap" {
                drop(lock_unpoisoned(&s).take());
            }
        }));
        let (_sibling, seen) = reporter("self-drop");

        let dispatched = std::panic::catch_unwind(|| report_wasm_trap("self-drop: trap", None));
        assert!(dispatched.is_ok(), "recorder drop panic escaped record_crash");
        assert!(dispatched.unwrap());
        assert!(dropped.load(Ordering::Acquire), "captured Bomb must have been dropped");
        assert_eq!(seen.try_iter().count(), 1, "sibling recorder must still run");

        assert!(record_crash(&report("self-drop: after")), "re-entrancy guard must not stick");
        assert_eq!(seen.try_iter().count(), 1);
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_recorder_that_removes_itself_and_panics_in_body_and_drop_does_not_abort_or_stop_dispatch() {
        use std::sync::atomic::AtomicBool;
        struct Bomb(Arc<AtomicBool>);
        impl Drop for Bomb {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                panic!("self-both: recorder drop");
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let slot: Arc<Mutex<Option<CrashReporterGuard>>> = Arc::new(Mutex::new(None));
        let s = Arc::clone(&slot);
        let bomb = Bomb(Arc::clone(&dropped));
        *lock_unpoisoned(&slot) = Some(install_panic_reporter(move |r| {
            let _ = &bomb;
            if r.message == "self-both: trap" {
                drop(lock_unpoisoned(&s).take());
                panic!("self-both: recorder body");
            }
        }));
        let (_sibling, seen) = reporter("self-both");

        let dispatched = std::panic::catch_unwind(|| report_wasm_trap("self-both: trap", None));
        assert!(dispatched.is_ok(), "body+drop panics must not escape record_crash");
        assert!(dispatched.unwrap());
        assert!(dropped.load(Ordering::Acquire), "captured Bomb must have been dropped");
        assert_eq!(seen.try_iter().count(), 1, "sibling recorder must still run");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn concurrent_removal_with_panicking_drop_does_not_stop_dispatch() {
        use std::sync::atomic::AtomicBool;
        struct Bomb(Arc<AtomicBool>);
        impl Drop for Bomb {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                panic!("concurrent-drop: recorder drop");
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let (entered_tx, entered_rx) = channel();
        let (removed_tx, removed_rx) = channel();
        let entered_tx = Mutex::new(Some(entered_tx));
        let removed_rx = Mutex::new(removed_rx);
        let bomb = Bomb(Arc::clone(&dropped));
        let guard = install_panic_reporter(move |r| {
            let _ = &bomb;
            if r.message == "concurrent-drop: trap" {
                if let Some(tx) = lock_unpoisoned(&entered_tx).take() {
                    let _ = tx.send(());
                }
                let _ = lock_unpoisoned(&removed_rx).recv_timeout(Duration::from_secs(5));
            }
        });
        let (_sibling, seen) = reporter("concurrent-drop");

        let remover = std::thread::spawn(move || {
            entered_rx.recv_timeout(Duration::from_secs(5)).expect("recorder entered");
            guard.uninstall();
            let _ = removed_tx.send(());
        });

        let dispatched = std::panic::catch_unwind(|| report_wasm_trap("concurrent-drop: trap", None));
        remover.join().expect("remover thread finished");
        assert!(dispatched.is_ok(), "concurrently removed drop panic escaped record_crash");
        assert!(dispatched.unwrap());
        assert!(dropped.load(Ordering::Acquire), "captured Bomb must have been dropped");
        assert_eq!(seen.try_iter().count(), 1, "sibling recorder must still run");
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_recorder_panicking_with_a_bomb_payload_does_not_stop_dispatch() {
        use std::sync::atomic::AtomicBool;
        struct Bomb(Arc<AtomicBool>);
        impl Drop for Bomb {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                panic!("bomb-call: payload drop");
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dropped);
        let guard = install_panic_reporter(move |r| {
            if r.message == "bomb-call: trap" {
                std::panic::panic_any(Bomb(Arc::clone(&flag)));
            }
        });
        let (_sibling, seen) = reporter("bomb-call");

        let dispatched = std::panic::catch_unwind(|| report_wasm_trap("bomb-call: trap", None));
        drop(guard);
        assert!(dispatched.is_ok(), "panicking payload Drop escaped record_crash");
        assert!(dispatched.unwrap());
        assert!(dropped.load(Ordering::Acquire), "Bomb payload must have been dropped");
        assert_eq!(seen.try_iter().count(), 1, "sibling recorder must still run");
        assert!(record_crash(&report("bomb-call: after")), "re-entrancy guard must not stick");
        assert_eq!(seen.try_iter().count(), 1);
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn a_recorder_dropping_with_bomb_and_recursive_bomb_does_not_stop_dispatch() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        struct DropBomb(Arc<AtomicBool>);
        impl Drop for DropBomb {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                panic!("bomb-drop: inner payload drop");
            }
        }
        struct CaptureBomb(Arc<AtomicBool>);
        impl Drop for CaptureBomb {
            fn drop(&mut self) { std::panic::panic_any(DropBomb(Arc::clone(&self.0))); }
        }
        struct RecursiveBomb(Arc<AtomicUsize>);
        impl Drop for RecursiveBomb {
            fn drop(&mut self) {
                if self.0.fetch_add(1, Ordering::AcqRel) < 32 {
                    std::panic::panic_any(RecursiveBomb(Arc::clone(&self.0)));
                }
            }
        }
        let inner_dropped = Arc::new(AtomicBool::new(false));
        let slot: Arc<Mutex<Option<CrashReporterGuard>>> = Arc::new(Mutex::new(None));
        let s = Arc::clone(&slot);
        let capture = CaptureBomb(Arc::clone(&inner_dropped));
        *lock_unpoisoned(&slot) = Some(install_panic_reporter(move |r| {
            let _ = &capture;
            if r.message == "bomb-drop: trap" { drop(lock_unpoisoned(&s).take()); }
        }));
        let rec_drops = Arc::new(AtomicUsize::new(0));
        let rec_flag = Arc::clone(&rec_drops);
        let rec_guard = install_panic_reporter(move |r| {
            if r.message == "bomb-drop: trap" {
                std::panic::panic_any(RecursiveBomb(Arc::clone(&rec_flag)));
            }
        });
        let (_sibling, seen) = reporter("bomb-drop");
        let dispatched = std::panic::catch_unwind(|| report_wasm_trap("bomb-drop: trap", None));
        drop(rec_guard);
        assert!(dispatched.is_ok(), "drop bomb / recursive bomb escaped record_crash");
        assert!(dispatched.unwrap());
        assert!(inner_dropped.load(Ordering::Acquire), "DropBomb payload must have been dropped");
        let attempts = rec_drops.load(Ordering::Acquire);
        assert!((1..=8).contains(&attempts), "recursive bomb must stop after bounded drops, got {attempts}");
        assert_eq!(seen.try_iter().count(), 1, "sibling recorder must still run");
    }

    #[test]
    fn shared_listener_ref_counter_attaches_and_detaches_exactly_once_for_n_guards() {
        let mut rc = ListenerRefCounter::default();
        assert!(rc.acquire(), "0 -> 1 must attach");
        assert!(!rc.acquire(), "1 -> 2 must not attach duplicate listener");
        assert!(!rc.acquire(), "2 -> 3 must not attach duplicate listener");
        assert_eq!(rc.count(), 3);
        assert!(!rc.release(), "3 -> 2 must keep shared listener attached");
        assert!(!rc.release(), "2 -> 1 must keep shared listener attached");
        assert!(rc.release(), "1 -> 0 must detach shared listener");
        assert_eq!(rc.count(), 0);
        assert!(!rc.release(), "extra release must be a safe no-op");
    }
}
