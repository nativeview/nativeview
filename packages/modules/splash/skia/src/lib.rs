//! Skia desktop leaf of `nativeview-splash`: thread-safe [`SkiaSplashHost`] implementing
//! [`SplashBackend`] with viewport-centered icon geometry, animated `Fade`/`ScaleFade` progress
//! tracking via [`SkiaSplashHost::tick`], dark-mode background selection, and reduced-motion
//! fallback.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_splash::{
    validate_splash_exit_if_unchecked, validate_splash_metrics, NvModSplashHostOps, SplashBackend,
    SplashExit, SplashExitKind, SplashMetrics, SplashService, SplashState, DEFAULT_IMAGE_WIDTH_DP,
};

const STATE_VISIBLE: u8 = SplashState::Visible as u8;
const STATE_HIDING: u8 = SplashState::Hiding as u8;
const STATE_HIDDEN: u8 = SplashState::Hidden as u8;

#[inline]
const fn decode_state(raw: u8) -> SplashState {
    match raw {
        STATE_VISIBLE => SplashState::Visible,
        STATE_HIDING => SplashState::Hiding,
        _ => SplashState::Hidden,
    }
}

/// Static and initial runtime configuration for [`SkiaSplashHost`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkiaSplashConfig {
    /// Light-mode background color packed as `0xRRGGBBAA` (default opaque white).
    pub background_rgba: u32,
    /// Optional dark-mode background color packed as `0xRRGGBBAA`.
    pub dark_background_rgba: Option<u32>,
    /// Logical icon width in `dp` (`0.0` when no icon is shown).
    pub icon_width: f32,
    /// Logical icon height in `dp` (`0.0` when no icon is shown).
    pub icon_height: f32,
    /// Whether a centered splash icon/logo rectangle should be reported in [`SplashMetrics`].
    pub has_icon: bool,
    /// Initial logical viewport width in `dp`.
    pub viewport_width: f32,
    /// Initial logical viewport height in `dp`.
    pub viewport_height: f32,
    /// When `true`, [`SkiaSplashHost::notify_first_frame`] holds the splash until explicit `hide`.
    pub hold_manual: bool,
    /// When `true`, `ScaleFade` downgrades to opacity-only fade without scaling.
    pub reduced_motion: bool,
    /// Whether the splash starts visible (`true`) or already dismissed (`false`).
    pub starts_visible: bool,
}

impl Default for SkiaSplashConfig {
    fn default() -> Self {
        let default_icon = DEFAULT_IMAGE_WIDTH_DP as f32;
        Self {
            background_rgba: 0xFFFF_FFFF,
            dark_background_rgba: None,
            icon_width: default_icon,
            icon_height: default_icon,
            has_icon: true,
            viewport_width: 0.0,
            viewport_height: 0.0,
            hold_manual: false,
            reduced_motion: false,
            starts_visible: true,
        }
    }
}

/// Compositor snapshot returned by [`SkiaSplashHost::tick`] and [`SkiaSplashHost::overlay_frame`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplashOverlayFrame {
    /// Whether the Skia compositor should still paint the splash overlay on this frame.
    pub visible: bool,
    /// Lifecycle state after applying this frame's animation progress.
    pub state: SplashState,
    /// Current overlay opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// Current icon/overlay scale factor (`1.0` for `Visible` / `Fade` / reduced motion).
    pub scale: f32,
    /// Active background color packed as `0xRRGGBBAA` (respecting dark mode).
    pub background_rgba: u32,
    /// Current splash geometry and visibility metrics.
    pub metrics: SplashMetrics,
}

#[derive(Debug, Clone, Copy)]
struct ActiveExit {
    kind: SplashExitKind,
    duration_ms: u32,
    target_scale: f32,
    started_at_ms: Option<u64>,
    progress: f32,
}

#[derive(Debug)]
struct SkiaSplashInner {
    background_rgba: u32,
    dark_background_rgba: Option<u32>,
    dark_mode: bool,
    icon_width: f32,
    icon_height: f32,
    has_icon: bool,
    viewport_width: f32,
    viewport_height: f32,
    hold_manual: bool,
    auto_hide_prevented: bool,
    reduced_motion: bool,
    active_exit: Option<ActiveExit>,
}

impl SkiaSplashInner {
    fn active_background_rgba(&self) -> u32 {
        if self.dark_mode {
            self.dark_background_rgba.unwrap_or(self.background_rgba)
        } else {
            self.background_rgba
        }
    }

    fn compute_metrics(&self, state: SplashState) -> SplashMetrics {
        let visible = state != SplashState::Hidden;
        let vp_w = if self.viewport_width.is_finite() && self.viewport_width >= 0.0 {
            self.viewport_width
        } else {
            0.0
        };
        let vp_h = if self.viewport_height.is_finite() && self.viewport_height >= 0.0 {
            self.viewport_height
        } else {
            0.0
        };
        let valid_icon = self.has_icon
            && self.icon_width.is_finite()
            && self.icon_height.is_finite()
            && self.icon_width > 0.0
            && self.icon_height > 0.0;
        if valid_icon {
            let icon_x = if vp_w > 0.0 { (vp_w - self.icon_width) * 0.5 } else { 0.0 };
            let icon_y = if vp_h > 0.0 { (vp_h - self.icon_height) * 0.5 } else { 0.0 };
            SplashMetrics {
                visible,
                has_icon_rect: true,
                icon_x,
                icon_y,
                icon_width: self.icon_width,
                icon_height: self.icon_height,
                viewport_width: vp_w,
                viewport_height: vp_h,
            }
        } else {
            SplashMetrics {
                visible,
                has_icon_rect: false,
                icon_x: 0.0,
                icon_y: 0.0,
                icon_width: 0.0,
                icon_height: 0.0,
                viewport_width: vp_w,
                viewport_height: vp_h,
            }
        }
    }

    fn frame_snapshot(&self, state: SplashState) -> SplashOverlayFrame {
        let (opacity, scale) = match state {
            SplashState::Visible => (1.0, 1.0),
            SplashState::Hiding => {
                if let Some(exit) = self.active_exit {
                    let t = exit.progress.clamp(0.0, 1.0);
                    let opacity = (1.0 - t).clamp(0.0, 1.0);
                    let scale = if exit.kind == SplashExitKind::ScaleFade && !self.reduced_motion {
                        1.0 + (exit.target_scale - 1.0) * t
                    } else {
                        1.0
                    };
                    (opacity, scale)
                } else {
                    (0.0, 1.0)
                }
            }
            SplashState::Hidden => (0.0, 1.0),
        };
        SplashOverlayFrame {
            visible: state != SplashState::Hidden,
            state,
            opacity,
            scale,
            background_rgba: self.active_background_rgba(),
            metrics: self.compute_metrics(state),
        }
    }
}

/// Thread-safe Skia desktop splash host implementing [`SplashBackend`].
///
/// Tracks hold policy, viewport-centered icon geometry, and animated `Fade` / `ScaleFade` exit
/// progress so the Skia desktop shell can paint and dismiss the splash overlay cleanly and apps
/// using `SplashHandoff` receive pixel-accurate [`SplashMetrics`].
#[derive(Debug)]
pub struct SkiaSplashHost {
    state: AtomicU8,
    inner: Mutex<SkiaSplashInner>,
}

impl Default for SkiaSplashHost {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaSplashHost {
    /// Creates a [`SkiaSplashHost`] with [`SkiaSplashConfig::default`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(SkiaSplashConfig::default())
    }

    /// Creates a [`SkiaSplashHost`] with explicit `config`.
    #[must_use]
    pub fn with_config(config: SkiaSplashConfig) -> Self {
        let initial = if config.starts_visible { STATE_VISIBLE } else { STATE_HIDDEN };
        let icon_w = if config.icon_width.is_finite() && config.icon_width >= 0.0 {
            config.icon_width
        } else {
            0.0
        };
        let icon_h = if config.icon_height.is_finite() && config.icon_height >= 0.0 {
            config.icon_height
        } else {
            0.0
        };
        let vp_w = if config.viewport_width.is_finite() && config.viewport_width >= 0.0 {
            config.viewport_width
        } else {
            0.0
        };
        let vp_h = if config.viewport_height.is_finite() && config.viewport_height >= 0.0 {
            config.viewport_height
        } else {
            0.0
        };
        Self {
            state: AtomicU8::new(initial),
            inner: Mutex::new(SkiaSplashInner {
                background_rgba: config.background_rgba,
                dark_background_rgba: config.dark_background_rgba,
                dark_mode: false,
                icon_width: icon_w,
                icon_height: icon_h,
                has_icon: config.has_icon && icon_w > 0.0 && icon_h > 0.0,
                viewport_width: vp_w,
                viewport_height: vp_h,
                hold_manual: config.hold_manual,
                auto_hide_prevented: false,
                reduced_motion: config.reduced_motion,
                active_exit: None,
            }),
        }
    }

    #[inline]
    fn lock(&self) -> std::sync::MutexGuard<'_, SkiaSplashInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Updates the current logical viewport dimensions (`dp`) used to center the splash icon.
    pub fn set_viewport(&self, width: f32, height: f32) {
        if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
            return;
        }
        let mut inner = self.lock();
        inner.viewport_width = width;
        inner.viewport_height = height;
    }

    /// Updates the logical icon dimensions (`dp`) and marks an icon present when both are `> 0`.
    pub fn set_icon_size(&self, width: f32, height: f32) {
        if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
            return;
        }
        let mut inner = self.lock();
        inner.icon_width = width;
        inner.icon_height = height;
        inner.has_icon = width > 0.0 && height > 0.0;
    }

    /// Clears the splash icon so [`SplashMetrics::has_icon_rect`] reports `false`.
    pub fn clear_icon(&self) {
        let mut inner = self.lock();
        inner.icon_width = 0.0;
        inner.icon_height = 0.0;
        inner.has_icon = false;
    }

    /// Switches between light and dark splash background colors.
    pub fn set_dark_mode(&self, dark: bool) {
        self.lock().dark_mode = dark;
    }

    /// Enables or disables reduced-motion fallback (suppresses `ScaleFade` zoom transform).
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.lock().reduced_motion = reduced;
    }

    /// Returns whether [`SplashBackend::prevent_auto_hide`] has been called.
    #[must_use]
    pub fn auto_hide_prevented(&self) -> bool {
        self.lock().auto_hide_prevented
    }

    /// Returns whether this host was configured with manual hold (`hold = "manual"`).
    #[must_use]
    pub fn hold_manual(&self) -> bool {
        self.lock().hold_manual
    }

    /// Returns the currently active background color (`0xRRGGBBAA`) respecting dark mode.
    #[must_use]
    pub fn active_background_rgba(&self) -> u32 {
        self.lock().active_background_rgba()
    }

    /// Called by the Skia shell after rendering the application's first frame.
    ///
    /// Dismisses the splash immediately (`Instant`) when currently [`SplashState::Visible`] and
    /// neither `hold_manual` nor `prevent_auto_hide()` is active. Returns `true` if dismissed.
    pub fn notify_first_frame(&self) -> bool {
        let mut inner = self.lock();
        if self.state.load(Ordering::Acquire) != STATE_VISIBLE {
            return false;
        }
        if inner.hold_manual || inner.auto_hide_prevented {
            return false;
        }
        inner.active_exit = None;
        self.state.store(STATE_HIDDEN, Ordering::Release);
        true
    }

    /// Advances any active `Fade` / `ScaleFade` exit transition to `now_ms` (monotonic
    /// milliseconds) and returns the compositor overlay parameters for this frame.
    #[must_use]
    pub fn tick(&self, now_ms: u64) -> SplashOverlayFrame {
        let mut inner = self.lock();
        let mut state = decode_state(self.state.load(Ordering::Acquire));
        if state == SplashState::Hiding {
            if let Some(mut exit) = inner.active_exit {
                let start_ms = *exit.started_at_ms.get_or_insert(now_ms);
                let elapsed = now_ms.saturating_sub(start_ms);
                if exit.duration_ms == 0 || elapsed >= u64::from(exit.duration_ms) {
                    inner.active_exit = None;
                    self.state.store(STATE_HIDDEN, Ordering::Release);
                    state = SplashState::Hidden;
                } else {
                    exit.progress = (elapsed as f32 / exit.duration_ms as f32).clamp(0.0, 1.0);
                    inner.active_exit = Some(exit);
                }
            } else {
                self.state.store(STATE_HIDDEN, Ordering::Release);
                state = SplashState::Hidden;
            }
        }
        inner.frame_snapshot(state)
    }

    /// Returns a snapshot of the current overlay frame without advancing animation time.
    #[must_use]
    pub fn overlay_frame(&self) -> SplashOverlayFrame {
        let inner = self.lock();
        let state = decode_state(self.state.load(Ordering::Acquire));
        inner.frame_snapshot(state)
    }
}

impl SplashBackend for SkiaSplashHost {
    #[inline]
    fn prevent_auto_hide(&self) -> Result<(), NvModStatus> {
        self.lock().auto_hide_prevented = true;
        Ok(())
    }

    fn hide(&self, exit: SplashExit) -> Result<(), NvModStatus> {
        validate_splash_exit_if_unchecked(&exit)?;
        let mut inner = self.lock();
        let current = self.state.load(Ordering::Acquire);
        if current == STATE_HIDING || current == STATE_HIDDEN {
            return Ok(());
        }
        if exit.kind == SplashExitKind::Instant || exit.duration_ms == 0 {
            inner.active_exit = None;
            self.state.store(STATE_HIDDEN, Ordering::Release);
            return Ok(());
        }
        inner.active_exit = Some(ActiveExit {
            kind: exit.kind,
            duration_ms: exit.duration_ms,
            target_scale: exit.scale_x1000 as f32 / 1000.0,
            started_at_ms: None,
            progress: 0.0,
        });
        self.state.store(STATE_HIDING, Ordering::Release);
        Ok(())
    }

    #[inline]
    fn state(&self) -> Result<SplashState, NvModStatus> {
        Ok(decode_state(self.state.load(Ordering::Acquire)))
    }

    #[inline]
    fn metrics(&self) -> Result<SplashMetrics, NvModStatus> {
        let inner = self.lock();
        let state = decode_state(self.state.load(Ordering::Acquire));
        let metrics = inner.compute_metrics(state);
        validate_splash_metrics(&metrics)?;
        Ok(metrics)
    }
}

/// Alias for [`SkiaSplashHost`].
pub type SkiaSplash = SkiaSplashHost;

/// Creates a default [`SkiaSplashHost`] backend instance.
#[must_use]
pub fn skia_splash() -> Arc<SkiaSplashHost> {
    Arc::new(SkiaSplashHost::new())
}

/// Wraps [`skia_splash`] in a [`SplashService`] for `ServiceSlots`.
#[must_use]
pub fn skia_splash_service() -> SplashService {
    SplashService::new(skia_splash())
}

/// Boxes [`SkiaSplashHost`] into a Direct-FFI `NvModSplashHostOps` table.
#[must_use]
pub fn skia_splash_host_ops(splash: Arc<SkiaSplashHost>) -> OwnedHostOps<NvModSplashHostOps> {
    nativeview_splash::box_splash_host_ops(splash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_splash::SplashExit;

    #[test]
    fn centered_metrics_match_viewport_and_icon_size() {
        let host = SkiaSplashHost::with_config(SkiaSplashConfig {
            viewport_width: 1280.0,
            viewport_height: 720.0,
            icon_width: 160.0,
            icon_height: 120.0,
            ..Default::default()
        });
        let m = host.metrics().expect("valid metrics");
        assert!(m.visible);
        assert!(m.has_icon_rect);
        assert_eq!(m.viewport_width, 1280.0);
        assert_eq!(m.viewport_height, 720.0);
        assert_eq!(m.icon_x, 560.0);
        assert_eq!(m.icon_y, 300.0);
        assert_eq!(m.icon_width, 160.0);
        assert_eq!(m.icon_height, 120.0);

        host.set_viewport(800.0, 600.0);
        let m2 = host.metrics().expect("updated metrics");
        assert_eq!(m2.icon_x, 320.0);
        assert_eq!(m2.icon_y, 240.0);
    }

    #[test]
    fn first_frame_auto_hides_unless_held() {
        let auto_host = SkiaSplashHost::new();
        assert!(auto_host.notify_first_frame());
        assert_eq!(auto_host.state(), Ok(SplashState::Hidden));
        assert!(!auto_host.notify_first_frame());

        let prevented_host = SkiaSplashHost::new();
        prevented_host.prevent_auto_hide().unwrap();
        assert!(!prevented_host.notify_first_frame());
        assert_eq!(prevented_host.state(), Ok(SplashState::Visible));

        let manual_host = SkiaSplashHost::with_config(SkiaSplashConfig {
            hold_manual: true,
            ..Default::default()
        });
        assert!(!manual_host.notify_first_frame());
        assert_eq!(manual_host.state(), Ok(SplashState::Visible));
    }

    #[test]
    fn fade_and_scale_fade_animate_via_tick_and_respect_reduced_motion() {
        let host = SkiaSplashHost::with_config(SkiaSplashConfig {
            background_rgba: 0xFFFF_FFFF,
            dark_background_rgba: Some(0x0F17_2AFF),
            ..Default::default()
        });
        host.set_dark_mode(true);
        assert_eq!(host.active_background_rgba(), 0x0F17_2AFF);

        host.hide(SplashExit::scale_fade(200, 1.2)).unwrap();
        assert_eq!(host.state(), Ok(SplashState::Hiding));
        // Idempotent while Hiding.
        host.hide(SplashExit::instant()).unwrap();
        assert_eq!(host.state(), Ok(SplashState::Hiding));

        let f0 = host.tick(1_000);
        assert!(f0.visible);
        assert_eq!(f0.state, SplashState::Hiding);
        assert!((f0.opacity - 1.0).abs() < 1e-4);
        assert!((f0.scale - 1.0).abs() < 1e-4);

        let f_mid = host.tick(1_100);
        assert!(f_mid.visible);
        assert!((f_mid.opacity - 0.5).abs() < 1e-4);
        assert!((f_mid.scale - 1.1).abs() < 1e-4);

        let f_end = host.tick(1_200);
        assert!(!f_end.visible);
        assert_eq!(f_end.state, SplashState::Hidden);
        assert_eq!(f_end.opacity, 0.0);
        assert_eq!(host.state(), Ok(SplashState::Hidden));
        assert!(!host.metrics().unwrap().visible);

        // Reduced motion suppresses scale transform during ScaleFade.
        let rm_host = SkiaSplashHost::with_config(SkiaSplashConfig {
            reduced_motion: true,
            ..Default::default()
        });
        rm_host.hide(SplashExit::scale_fade(200, 1.5)).unwrap();
        let _ = rm_host.tick(0);
        let rm_mid = rm_host.tick(100);
        assert!((rm_mid.opacity - 0.5).abs() < 1e-4);
        assert!((rm_mid.scale - 1.0).abs() < 1e-4);
    }

    #[test]
    fn instant_and_zero_duration_hide_settle_synchronously_and_invalid_args_reject() {
        let host = SkiaSplashHost::new();
        assert_eq!(
            host.hide(SplashExit {
                kind: SplashExitKind::Instant,
                duration_ms: 100,
                scale_x1000: 0,
            }),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(host.state(), Ok(SplashState::Visible));

        assert_eq!(
            host.hide(SplashExit {
                kind: SplashExitKind::ScaleFade,
                duration_ms: 200,
                scale_x1000: 100,
            }),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(host.state(), Ok(SplashState::Visible));

        host.hide(SplashExit::instant()).unwrap();
        assert_eq!(host.state(), Ok(SplashState::Hidden));
        assert!(!host.overlay_frame().visible);
    }
}
