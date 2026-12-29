//! Portable PWA install prompt (`beforeinstallprompt` / `appinstalled`) and Service Worker
//! update (`NV_SKIP_WAITING` / `controllerchange`) state machine with RAII teardown and pluggable
//! browser host hooks.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Outcome of triggering the deferred browser PWA installation prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstallPromptOutcome {
    /// The user accepted the installation prompt.
    Accepted,
    /// The user dismissed the installation prompt.
    Dismissed,
    /// No deferred install prompt was available, one is already in flight, or the platform rejected it.
    Unavailable,
}

/// Snapshot of the current PWA installability lifecycle state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PwaInstallState {
    /// `true` when a deferred `beforeinstallprompt` event is captured and ready for [`prompt_install`].
    pub can_install: bool,
    /// `true` once the browser has fired `appinstalled` or accepted the install prompt.
    pub installed: bool,
}

/// Validation error returned by [`register_service_worker`] for unsafe script URLs or scopes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PwaUrlError {
    /// Human-readable validation failure reason.
    pub reason: &'static str,
}

impl fmt::Display for PwaUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for PwaUrlError {}

/// Browser/platform bridge implemented by `nativeview-backend-web-runtime` on `wasm32`.
pub trait PwaHostBridge: Send + Sync {
    /// Acquires ref-counted `beforeinstallprompt` + `appinstalled` host listeners.
    fn acquire_install_listeners(&self);
    /// Releases ref-counted `beforeinstallprompt` + `appinstalled` host listeners.
    fn release_install_listeners(&self);
    /// Acquires ref-counted `navigator.serviceWorker` `controllerchange` listener.
    fn acquire_controller_listener(&self);
    /// Releases ref-counted `navigator.serviceWorker` `controllerchange` listener.
    fn release_controller_listener(&self);
    /// Triggers the deferred install prompt with `on_outcome`, returning `true` if started.
    fn trigger_install_prompt(&self, on_outcome: Box<dyn FnOnce(InstallPromptOutcome)>) -> bool;
    /// Sends `{ type: "NV_SKIP_WAITING" }` to an actually waiting Service Worker, returning `true`
    /// only when a waiting worker was present and messaged.
    fn post_skip_waiting(&self) -> bool;
    /// Registers a validated same-origin Service Worker script with `scope`.
    fn register_service_worker(&self, script_url: &str, scope: &str);
}

static HOST_BRIDGE: OnceLock<&'static dyn PwaHostBridge> = OnceLock::new();

/// Registers the platform [`PwaHostBridge`] (called once by `wasm32` browser runtime).
pub fn register_pwa_host_bridge(bridge: &'static dyn PwaHostBridge) {
    let _ = HOST_BRIDGE.set(bridge);
}

/// Validates a same-origin Service Worker script URL or scope path via the single-source
/// [`nativeview_codec::web_url::validate_same_origin_web_path`] validator.
pub fn validate_pwa_sw_path(raw: &str) -> Result<&str, PwaUrlError> {
    nativeview_codec::web_url::validate_same_origin_web_path(raw, false)
        .map_err(|reason| PwaUrlError { reason })
}

type InstallStateCb = Arc<dyn Fn(PwaInstallState) + Send + Sync + 'static>;
type ControllerChangeCb = Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Default)]
struct PwaRuntimeState {
    install: PwaInstallState,
    install_listeners: Vec<(u64, InstallStateCb)>,
    controller_listeners: Vec<(u64, ControllerChangeCb)>,
    mock_outcome: Option<InstallPromptOutcome>,
    mock_sw_waiting: bool,
    mock_skip_waiting_calls: usize,
}

static NEXT_PWA_LISTENER_ID: AtomicU64 = AtomicU64::new(1);
static PROMPT_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static PWA_STATE: Mutex<PwaRuntimeState> = Mutex::new(PwaRuntimeState {
    install: PwaInstallState {
        can_install: false,
        installed: false,
    },
    install_listeners: Vec::new(),
    controller_listeners: Vec::new(),
    mock_outcome: None,
    mock_sw_waiting: false,
    mock_skip_waiting_calls: 0,
});

fn lock_state() -> std::sync::MutexGuard<'static, PwaRuntimeState> {
    PWA_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// RAII guard for a registered PWA installability listener (`beforeinstallprompt` + `appinstalled`).
#[derive(Debug)]
pub struct PwaInstallGuard {
    id: u64,
    active: bool,
}

impl PwaInstallGuard {
    /// Explicitly uninstalls this listener guard (idempotent).
    pub fn uninstall(mut self) {
        self.remove();
    }

    fn remove(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        lock_state()
            .install_listeners
            .retain(|(entry_id, _)| *entry_id != self.id);
        if let Some(bridge) = HOST_BRIDGE.get() {
            bridge.release_install_listeners();
        }
    }
}

impl Drop for PwaInstallGuard {
    fn drop(&mut self) {
        self.remove();
    }
}

/// RAII guard for a registered Service Worker `controllerchange` listener.
#[derive(Debug)]
pub struct SwControllerChangeGuard {
    id: u64,
    active: bool,
}

impl SwControllerChangeGuard {
    /// Explicitly uninstalls this `controllerchange` listener guard (idempotent).
    pub fn uninstall(mut self) {
        self.remove();
    }

    fn remove(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        lock_state()
            .controller_listeners
            .retain(|(entry_id, _)| *entry_id != self.id);
        if let Some(bridge) = HOST_BRIDGE.get() {
            bridge.release_controller_listener();
        }
    }
}

impl Drop for SwControllerChangeGuard {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Returns the current [`PwaInstallState`] (`can_install` + `installed`).
#[must_use]
pub fn pwa_install_state() -> PwaInstallState {
    lock_state().install
}

/// Returns `true` when a deferred `beforeinstallprompt` event is captured and ready to show.
#[must_use]
pub fn can_prompt_install() -> bool {
    pwa_install_state().can_install
}

/// Installs a listener notified whenever PWA installability changes.
#[must_use]
pub fn install_pwa_prompt_listener<F>(on_change: F) -> PwaInstallGuard
where
    F: Fn(PwaInstallState) + Send + Sync + 'static,
{
    let id = NEXT_PWA_LISTENER_ID.fetch_add(1, Ordering::Relaxed);
    let cb: InstallStateCb = Arc::new(on_change);
    let current = {
        let mut st = lock_state();
        st.install_listeners.push((id, Arc::clone(&cb)));
        st.install
    };
    if let Some(bridge) = HOST_BRIDGE.get() {
        bridge.acquire_install_listeners();
    }
    if current.can_install || current.installed {
        cb(current);
    }
    PwaInstallGuard { id, active: true }
}

/// Triggers the captured `beforeinstallprompt` dialog and delivers its [`InstallPromptOutcome`] to
/// `on_outcome`. Preserves existing `installed` state when no prompt is available or one is
/// already in flight.
pub fn prompt_install<F>(on_outcome: F) -> bool
where
    F: FnOnce(InstallPromptOutcome) + 'static,
{
    if PROMPT_IN_FLIGHT
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        on_outcome(InstallPromptOutcome::Unavailable);
        return false;
    }

    if let Some(bridge) = HOST_BRIDGE.get() {
        // Clear `can_install` synchronously when the browser starts the prompt, preserving `installed`.
        let wrapped: Box<dyn FnOnce(InstallPromptOutcome)> = Box::new(move |outcome| {
            PROMPT_IN_FLIGHT.store(false, Ordering::Release);
            if outcome == InstallPromptOutcome::Accepted {
                notify_install_state_change(false, true);
            }
            on_outcome(outcome);
        });
        let started = bridge.trigger_install_prompt(wrapped);
        if started {
            let installed = pwa_install_state().installed;
            notify_install_state_change(false, installed);
            return true;
        }
        PROMPT_IN_FLIGHT.store(false, Ordering::Release);
        return false;
    }

    let (had_prompt, outcome, listeners, next_state) = {
        let mut st = lock_state();
        if !st.install.can_install {
            (false, InstallPromptOutcome::Unavailable, Vec::new(), st.install)
        } else {
            st.install.can_install = false;
            let chosen = st.mock_outcome.unwrap_or(InstallPromptOutcome::Accepted);
            if chosen == InstallPromptOutcome::Accepted {
                st.install.installed = true;
            }
            let cbs: Vec<InstallStateCb> =
                st.install_listeners.iter().map(|(_, f)| Arc::clone(f)).collect();
            (true, chosen, cbs, st.install)
        }
    };
    PROMPT_IN_FLIGHT.store(false, Ordering::Release);
    for cb in listeners {
        cb(next_state);
    }
    on_outcome(outcome);
    had_prompt
}

/// Installs a listener for Service Worker `controllerchange` events.
#[must_use]
pub fn install_sw_controller_change_listener<F>(on_change: F) -> SwControllerChangeGuard
where
    F: Fn() + Send + Sync + 'static,
{
    let id = NEXT_PWA_LISTENER_ID.fetch_add(1, Ordering::Relaxed);
    lock_state()
        .controller_listeners
        .push((id, Arc::new(on_change)));
    if let Some(bridge) = HOST_BRIDGE.get() {
        bridge.acquire_controller_listener();
    }
    SwControllerChangeGuard { id, active: true }
}

/// Sends `{ type: "NV_SKIP_WAITING" }` to any waiting Service Worker registration, returning
/// `true` only when a waiting Service Worker was present and messaged.
pub fn request_sw_skip_waiting() -> bool {
    if let Some(bridge) = HOST_BRIDGE.get() {
        return bridge.post_skip_waiting();
    }
    let mut st = lock_state();
    if !st.mock_sw_waiting {
        return false;
    }
    st.mock_sw_waiting = false;
    st.mock_skip_waiting_calls += 1;
    true
}

/// Registers an origin-root Service Worker script (`script_url`, e.g. `"/sw.js"`) with optional
/// `scope` (default `"/"`), validating both paths before invoking host APIs.
pub fn register_service_worker(script_url: &str, scope: Option<&str>) -> Result<(), PwaUrlError> {
    let clean_url = validate_pwa_sw_path(script_url)?;
    let clean_scope = match scope {
        Some(s) => validate_pwa_sw_path(s)?,
        None => "/",
    };
    if let Some(bridge) = HOST_BRIDGE.get() {
        bridge.register_service_worker(clean_url, clean_scope);
    }
    Ok(())
}

/// Updates the shared PWA install state and notifies active listeners when state changed.
pub fn notify_install_state_change(can_install: bool, installed: bool) {
    let (cbs, state) = {
        let mut st = lock_state();
        let next = PwaInstallState {
            can_install,
            installed,
        };
        if st.install == next {
            return;
        }
        st.install = next;
        let cbs: Vec<InstallStateCb> = st
            .install_listeners
            .iter()
            .map(|(_, f)| Arc::clone(f))
            .collect();
        (cbs, st.install)
    };
    for cb in cbs {
        cb(state);
    }
}

/// Notifies all active `controllerchange` listeners.
pub fn notify_sw_controller_changed() {
    let cbs: Vec<ControllerChangeCb> = lock_state()
        .controller_listeners
        .iter()
        .map(|(_, f)| Arc::clone(f))
        .collect();
    for cb in cbs {
        cb();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    static TEST_MUTEX: Mutex<()> = Mutex::new(());

    fn reset_mock_state() {
        let mut st = lock_state();
        st.install = PwaInstallState::default();
        st.install_listeners.clear();
        st.controller_listeners.clear();
        st.mock_outcome = None;
        st.mock_sw_waiting = false;
        st.mock_skip_waiting_calls = 0;
        PROMPT_IN_FLIGHT.store(false, Ordering::Release);
    }

    #[test]
    fn install_prompt_preserves_installed_when_unavailable_and_cleans_up_guards() {
        let _serial = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        reset_mock_state();

        let observed = Arc::new(Mutex::new(Vec::<PwaInstallState>::new()));
        let obs_ref = Arc::clone(&observed);
        let guard = install_pwa_prompt_listener(move |st| {
            obs_ref.lock().unwrap_or_else(|e| e.into_inner()).push(st);
        });

        assert!(!can_prompt_install());
        notify_install_state_change(true, false);
        assert!(can_prompt_install());

        let outcome = Arc::new(Mutex::new(None));
        let out_ref = Arc::clone(&outcome);
        assert!(prompt_install(move |res| {
            *out_ref.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        }));
        assert_eq!(
            *outcome.lock().unwrap_or_else(|e| e.into_inner()),
            Some(InstallPromptOutcome::Accepted)
        );
        assert!(pwa_install_state().installed);
        let notifications_after_accept = observed.lock().unwrap_or_else(|e| e.into_inner()).len();

        // Calling prompt_install again while unavailable MUST preserve `installed = true` and not spam listeners.
        let second = Arc::new(Mutex::new(None));
        let second_ref = Arc::clone(&second);
        assert!(!prompt_install(move |res| {
            *second_ref.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        }));
        assert_eq!(
            *second.lock().unwrap_or_else(|e| e.into_inner()),
            Some(InstallPromptOutcome::Unavailable)
        );
        assert!(pwa_install_state().installed, "installed must remain true");
        assert_eq!(
            observed.lock().unwrap_or_else(|e| e.into_inner()).len(),
            notifications_after_accept
        );

        drop(guard);
        notify_install_state_change(true, true);
        assert_eq!(
            observed.lock().unwrap_or_else(|e| e.into_inner()).len(),
            notifications_after_accept
        );
    }

    #[test]
    fn sw_skip_waiting_controllerchange_and_url_validation() {
        let _serial = TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
        reset_mock_state();

        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let guard = install_sw_controller_change_listener(move || {
            calls_ref.fetch_add(1, AtomicOrdering::SeqCst);
        });

        assert!(!request_sw_skip_waiting());
        lock_state().mock_sw_waiting = true;
        assert!(request_sw_skip_waiting());
        assert!(!request_sw_skip_waiting());
        assert_eq!(lock_state().mock_skip_waiting_calls, 1);

        notify_sw_controller_changed();
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 1);

        drop(guard);
        notify_sw_controller_changed();
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 1);

        assert!(register_service_worker("/sw.js", Some("/")).is_ok());
        assert!(register_service_worker("/sw.js\n", Some("/")).is_err());
        assert!(register_service_worker("javascript:alert(1)", None).is_err());
        assert!(register_service_worker("../sw.js", Some("/")).is_err());
    }
}
