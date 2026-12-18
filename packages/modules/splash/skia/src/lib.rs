//! Skia desktop leaf of `nativeview-splash`: thread-safe [`SkiaSplashHost`] implementing
//! [`SplashBackend`] with viewport-centered icon geometry, animated `Fade`/`ScaleFade` progress
//! tracking via [`SkiaSplashHost::tick`], dark-mode background selection, reduced-motion
//! fallback, and a post-scene [`SkiaSplashPaintLayer`] (`PaintLayer`) for Skia compositors.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

mod paint;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_splash::{
    validate_image_width_dp, validate_splash_exit_if_unchecked, validate_splash_metrics,
    NvModSplashHostOps, SplashBackend, SplashExit, SplashExitKind, SplashMetrics, SplashService,
    SplashState, DEFAULT_IMAGE_WIDTH_DP, EXIT_SCALE_IDENTITY_X1000,
};

pub use paint::SkiaSplashPaintLayer;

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

/// Parses a `#RRGGBB` or `RRGGBB` hex string into an opaque `0xRRGGBBFF` packed color.
#[must_use]
pub fn parse_hex_rgba(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().strip_prefix('#').unwrap_or_else(|| raw.trim());
    if trimmed.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(trimmed, 16).ok()?;
    Some((rgb << 8) | 0xFF)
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
    /// Whether the splash starts visible (`false` by default for unconfigured desktop launches).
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
            starts_visible: false,
        }
    }
}

impl SkiaSplashConfig {
    /// Reads declarative splash settings from environment variables (`NV_SPLASH_BACKGROUND`,
    /// `NV_SPLASH_DARK_BACKGROUND`, `NV_SPLASH_IMAGE_WIDTH`, `NV_SPLASH_HOLD`).
    ///
    /// Returns `starts_visible: false` when none of those variables are set so unconfigured
    /// desktop runs start [`SplashState::Hidden`].
    #[must_use]
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        let mut configured = false;

        if let Ok(raw) = std::env::var("NV_SPLASH_BACKGROUND")
            && let Some(rgba) = parse_hex_rgba(&raw)
        {
            cfg.background_rgba = rgba;
            configured = true;
        }
        if let Ok(raw) = std::env::var("NV_SPLASH_DARK_BACKGROUND")
            && let Some(rgba) = parse_hex_rgba(&raw)
        {
            cfg.dark_background_rgba = Some(rgba);
            configured = true;
        }
        if let Ok(raw) = std::env::var("NV_SPLASH_IMAGE_WIDTH")
            && let Ok(parsed) = raw.trim().parse::<u32>()
            && let Ok(valid) = validate_image_width_dp(parsed)
        {
            cfg.icon_width = valid as f32;
            cfg.icon_height = valid as f32;
            cfg.has_icon = true;
            configured = true;
        }
        if let Ok(raw) = std::env::var("NV_SPLASH_HOLD") {
            let trimmed = raw.trim();
            if trimmed.eq_ignore_ascii_case("manual") {
                cfg.hold_manual = true;
                configured = true;
            } else if trimmed.eq_ignore_ascii_case("first-frame") {
                cfg.hold_manual = false;
                configured = true;
            }
        }
        cfg.starts_visible = configured;
        cfg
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
/// Unconfigured desktop hosts ([`SkiaSplashHost::new`]) start [`SplashState::Hidden`];
/// configured hosts ([`SkiaSplashHost::with_config`] with `starts_visible: true`, or
/// [`SkiaSplashHost::from_env`]) start [`SplashState::Visible`], track live viewport geometry and
/// dark/reduced-motion state, animate `Fade`/`ScaleFade` exits via [`Self::tick`], and render via
/// [`SkiaSplashPaintLayer`].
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
    /// Creates an unconfigured [`SkiaSplashHost`] starting in [`SplashState::Hidden`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(SkiaSplashConfig::default())
    }

    /// Creates a [`SkiaSplashHost`] populated from [`SkiaSplashConfig::from_env`].
    #[must_use]
    pub fn from_env() -> Self {
        Self::with_config(SkiaSplashConfig::from_env())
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

    /// Returns `true` while an animated exit transition (`Fade`/`ScaleFade`) needs frame ticks.
    #[must_use]
    #[inline]
    pub fn is_animating(&self) -> bool {
        self.state.load(Ordering::Acquire) == STATE_HIDING
    }

    /// Returns `true` when the overlay is currently visible (`Visible` or `Hiding`).
    #[must_use]
    #[inline]
    pub fn is_visible(&self) -> bool {
        self.state.load(Ordering::Acquire) != STATE_HIDDEN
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

    /// Creates a [`SkiaSplashPaintLayer`] rendering this host's overlay onto a Skia canvas.
    #[must_use]
    pub fn paint_layer(self: &Arc<Self>) -> SkiaSplashPaintLayer {
        SkiaSplashPaintLayer::new(Arc::clone(self))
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
            target_scale: exit.scale_x1000 as f32 / EXIT_SCALE_IDENTITY_X1000 as f32,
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

/// Creates a default [`SkiaSplashHost`] backend instance (starts [`SplashState::Hidden`]).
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
mod tests;
