//! Deterministic in-memory [`SplashBackend`] for unit tests, headless runners, and SSR.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use nativeview_abi::NvModStatus;

use crate::contract::{validate_splash_exit_if_unchecked, validate_splash_metrics};
use crate::spec::{SplashBackend, SplashExit, SplashExitKind, SplashMetrics, SplashState};

const STATE_VISIBLE: u8 = SplashState::Visible as u8;
const STATE_HIDING: u8 = SplashState::Hiding as u8;
const STATE_HIDDEN: u8 = SplashState::Hidden as u8;

/// Reads a [`SplashState`] stored as its byte in `cell` (an unknown byte reads as
/// [`SplashState::Hidden`]); shared by every splash host that keeps its state in an `AtomicU8`.
#[inline]
pub fn load_splash_state(cell: &AtomicU8) -> SplashState {
    SplashState::from_repr(cell.load(Ordering::Acquire)).unwrap_or(SplashState::Hidden)
}

struct MemorySplashInner {
    auto_hide_prevented: bool,
    prevent_auto_hide_calls: u32,
    hide_calls: u32,
    deferred_settling: bool,
    last_exit: Option<SplashExit>,
    exit_history: Vec<SplashExit>,
    metrics: SplashMetrics,
}

/// Deterministic, thread-safe in-memory [`SplashBackend`] starting in [`SplashState::Visible`].
///
/// Tracks `prevent_auto_hide()` calls, validated [`SplashExit`] transitions, configurable
/// [`SplashMetrics`], and supports both immediate settling (`Visible -> Hidden`, default) and
/// deferred settling (`Visible -> Hiding`, then [`Self::finish_hide`] -> `Hidden`) for testing
/// animated exit lifecycles.
pub struct MemorySplash {
    state: AtomicU8,
    inner: Mutex<MemorySplashInner>,
}

impl MemorySplash {
    #[inline]
    fn current_state(&self) -> SplashState {
        load_splash_state(&self.state)
    }
}

impl Default for MemorySplash {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MemorySplash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let st = self.lock();
        f.debug_struct("MemorySplash")
            .field("state", &self.current_state())
            .field("auto_hide_prevented", &st.auto_hide_prevented)
            .field("prevent_auto_hide_calls", &st.prevent_auto_hide_calls)
            .field("hide_calls", &st.hide_calls)
            .field("deferred_settling", &st.deferred_settling)
            .field("last_exit", &st.last_exit)
            .finish()
    }
}

impl MemorySplash {
    /// Creates an in-memory splash backend starting in [`SplashState::Visible`] with an empty
    /// viewport/icon geometry (`metrics.visible == true`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_metrics(SplashMetrics {
            visible: true,
            has_icon_rect: false,
            icon_x: 0.0,
            icon_y: 0.0,
            icon_width: 0.0,
            icon_height: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
        })
    }

    /// Creates an in-memory splash backend starting in [`SplashState::Visible`] with `metrics`.
    #[must_use]
    pub fn with_metrics(mut metrics: SplashMetrics) -> Self {
        metrics.visible = true;
        Self {
            state: AtomicU8::new(STATE_VISIBLE),
            inner: Mutex::new(MemorySplashInner {
                auto_hide_prevented: false,
                prevent_auto_hide_calls: 0,
                hide_calls: 0,
                deferred_settling: false,
                last_exit: None,
                exit_history: Vec::new(),
                metrics,
            }),
        }
    }

    /// Enables or disables deferred settling for animated exits (`Fade` / `ScaleFade`).
    ///
    /// When enabled, `hide(Fade | ScaleFade)` transitions `Visible -> Hiding` until
    /// [`Self::finish_hide`] is called. [`SplashExitKind::Instant`] always settles to
    /// [`SplashState::Hidden`] immediately.
    #[must_use]
    pub fn with_deferred_settling(self, deferred: bool) -> Self {
        self.set_deferred_settling(deferred);
        self
    }

    #[inline]
    fn lock(&self) -> std::sync::MutexGuard<'_, MemorySplashInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Toggles deferred settling for animated exits (`Fade` / `ScaleFade`).
    pub fn set_deferred_settling(&self, deferred: bool) {
        self.lock().deferred_settling = deferred;
    }

    /// Updates the reported [`SplashMetrics`] geometry (`visible` is synchronized with the
    /// current lifecycle state on read).
    pub fn set_metrics(&self, metrics: SplashMetrics) {
        self.lock().metrics = metrics;
    }

    /// Completes an in-flight [`SplashState::Hiding`] transition, moving to [`SplashState::Hidden`].
    ///
    /// Returns `true` if a transition was settled, or `false` if the splash was not `Hiding`.
    pub fn finish_hide(&self) -> bool {
        let mut st = self.lock();
        if self.state.load(Ordering::Acquire) == STATE_HIDING {
            self.state.store(STATE_HIDDEN, Ordering::Release);
            st.metrics.visible = false;
            true
        } else {
            false
        }
    }

    /// Returns whether [`SplashBackend::prevent_auto_hide`] has been called.
    #[must_use]
    pub fn auto_hide_prevented(&self) -> bool {
        self.lock().auto_hide_prevented
    }

    /// Returns how many times [`SplashBackend::prevent_auto_hide`] was invoked.
    #[must_use]
    pub fn prevent_auto_hide_calls(&self) -> u32 {
        self.lock().prevent_auto_hide_calls
    }

    /// Returns how many times a validated [`SplashBackend::hide`] call reached this backend.
    #[must_use]
    pub fn hide_calls(&self) -> u32 {
        self.lock().hide_calls
    }

    /// Returns the most recent validated [`SplashExit`] passed to [`SplashBackend::hide`].
    #[must_use]
    pub fn last_exit(&self) -> Option<SplashExit> {
        self.lock().last_exit
    }

    /// Returns a chronological snapshot of every validated [`SplashExit`] passed to `hide`.
    #[must_use]
    pub fn exit_history(&self) -> Vec<SplashExit> {
        self.lock().exit_history.clone()
    }

    /// Resets the backend back to [`SplashState::Visible`] and clears recorded call counters.
    pub fn reset(&self) {
        let mut st = self.lock();
        self.state.store(STATE_VISIBLE, Ordering::Release);
        st.auto_hide_prevented = false;
        st.prevent_auto_hide_calls = 0;
        st.hide_calls = 0;
        st.last_exit = None;
        st.exit_history.clear();
        st.metrics.visible = true;
    }
}

impl SplashBackend for MemorySplash {
    #[inline]
    fn prevent_auto_hide(&self) -> Result<(), NvModStatus> {
        let mut st = self.lock();
        st.auto_hide_prevented = true;
        st.prevent_auto_hide_calls = st.prevent_auto_hide_calls.saturating_add(1);
        Ok(())
    }

    fn hide(&self, exit: SplashExit) -> Result<(), NvModStatus> {
        validate_splash_exit_if_unchecked(&exit)?;
        let mut st = self.lock();
        st.hide_calls = st.hide_calls.saturating_add(1);
        st.last_exit = Some(exit);
        st.exit_history.push(exit);

        let current = self.state.load(Ordering::Acquire);
        if current == STATE_HIDDEN {
            st.metrics.visible = false;
            return Ok(());
        }

        if st.deferred_settling && exit.kind != SplashExitKind::Instant {
            self.state.store(STATE_HIDING, Ordering::Release);
            st.metrics.visible = true;
        } else {
            self.state.store(STATE_HIDDEN, Ordering::Release);
            st.metrics.visible = false;
        }
        Ok(())
    }

    #[inline]
    fn state(&self) -> Result<SplashState, NvModStatus> {
        Ok(self.current_state())
    }

    #[inline]
    fn metrics(&self) -> Result<SplashMetrics, NvModStatus> {
        let mut metrics = self.lock().metrics;
        metrics.visible = self.state.load(Ordering::Acquire) != STATE_HIDDEN;
        validate_splash_metrics(&metrics)?;
        Ok(metrics)
    }
}
