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

static NEXT_RECORDER_ID: AtomicU64 = AtomicU64::new(1);
static PANIC_HOOK_ONCE: Once = Once::new();
static RECORDERS: Mutex<Vec<(u64, RecorderFn)>> = Mutex::new(Vec::new());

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
        let mut guard = lock_unpoisoned(&RECORDERS);
        guard.retain(|(entry_id, _)| *entry_id != self.id);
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
/// On `wasm32` browsers, prefer [`crate::install_crash_reporter`], which additionally attaches
/// `window` `error` and `unhandledrejection` listeners with matching RAII teardown.
#[must_use]
pub fn install_panic_reporter<F>(recorder: F) -> CrashReporterGuard
where
    F: Fn(&CrashReport) + Send + Sync + 'static,
{
    ensure_panic_hook_installed();
    let id = NEXT_RECORDER_ID.fetch_add(1, Ordering::Relaxed);
    let cb: RecorderFn = Arc::new(recorder);
    lock_unpoisoned(&RECORDERS).push((id, cb));
    CrashReporterGuard { id, active: true }
}

/// Dispatches `report` to every active recorder and (on `wasm32`) to `window.__nvOnCrash`,
/// protected by a thread-local re-entrancy guard so recursive errors or panics inside a crash
/// hook never cause infinite recursion or a double-panic abort.
///
/// Returns `true` when dispatched, or `false` if suppressed due to active re-entrancy.
pub fn record_crash(report: &CrashReport) -> bool {
    let Some(_guard) = ReentrancyGuard::try_enter() else {
        return false;
    };

    let callbacks: Vec<RecorderFn> = {
        let guard = lock_unpoisoned(&RECORDERS);
        guard.iter().map(|(_, cb)| Arc::clone(cb)).collect()
    };

    for cb in callbacks {
        #[cfg(panic = "unwind")]
        {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(report)));
        }
        #[cfg(not(panic = "unwind"))]
        {
            cb(report);
        }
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
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    #[test]
    fn record_crash_fans_out_and_guard_drop_removes_only_self() {
        let seen_a = Arc::new(Mutex::new(Vec::<CrashReport>::new()));
        let seen_b = Arc::new(Mutex::new(Vec::<CrashReport>::new()));
        let a_ref = Arc::clone(&seen_a);
        let b_ref = Arc::clone(&seen_b);

        let guard_a = install_panic_reporter(move |r| {
            lock_unpoisoned(&a_ref).push(r.clone());
        });
        let guard_b = install_panic_reporter(move |r| {
            lock_unpoisoned(&b_ref).push(r.clone());
        });

        let report1 = CrashReport {
            kind: CrashKind::WindowError,
            message: "ReferenceError: boom".into(),
            location: Some("app.js:10:4".into()),
            stack: Some("at init (app.js:10:4)".into()),
            fatal: false,
        };
        assert!(record_crash(&report1));
        assert_eq!(lock_unpoisoned(&seen_a).len(), 1);
        assert_eq!(lock_unpoisoned(&seen_b).len(), 1);

        drop(guard_a);
        assert!(report_wasm_trap("unreachable executed", Some("wasm-func[1]".into())));
        assert_eq!(lock_unpoisoned(&seen_a).len(), 1, "dropped guard must not receive further reports");
        let b_list = lock_unpoisoned(&seen_b);
        assert_eq!(b_list.len(), 2);
        assert_eq!(b_list[1].kind, CrashKind::WasmTrap);
        assert!(b_list[1].fatal);
        drop(b_list);
        drop(guard_b);
    }

    #[test]
    fn reentrant_crash_and_panicking_recorder_do_not_recurse_or_stick_guard() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);

        let _guard = install_panic_reporter(move |r| {
            calls_ref.fetch_add(1, AtomicOrdering::SeqCst);
            let nested = record_crash(r);
            assert!(!nested, "re-entrant record_crash must be suppressed");
            if r.message == "trigger-recorder-panic" {
                panic!("recorder threw inside crash hook");
            }
        });

        let r1 = CrashReport {
            kind: CrashKind::UnhandledRejection,
            message: "trigger-recorder-panic".into(),
            location: None,
            stack: None,
            fatal: false,
        };
        assert!(record_crash(&r1));
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 1);

        // Re-entrancy flag MUST be cleared even after the recorder panicked!
        let r2 = CrashReport {
            kind: CrashKind::WindowError,
            message: "after-recovery".into(),
            location: None,
            stack: None,
            fatal: false,
        };
        assert!(record_crash(&r2));
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 2);
    }

    #[cfg(panic = "unwind")]
    #[test]
    fn panic_hook_captures_rust_panic_message_and_location() {
        let captured = Arc::new(Mutex::new(Vec::<CrashReport>::new()));
        let cap_ref = Arc::clone(&captured);
        let _guard = install_panic_reporter(move |r| {
            if r.message == "nv-crash-test-panic" {
                lock_unpoisoned(&cap_ref).push(r.clone());
            }
        });

        let res = std::panic::catch_unwind(|| {
            panic!("nv-crash-test-panic");
        });
        assert!(res.is_err());

        let reports = lock_unpoisoned(&captured);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].kind, CrashKind::RustPanic);
        assert_eq!(reports[0].message, "nv-crash-test-panic");
        assert!(
            reports[0]
                .location
                .as_deref()
                .is_some_and(|loc| loc.contains("crash.rs")),
            "expected file:line:col location, got {:?}",
            reports[0].location
        );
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
