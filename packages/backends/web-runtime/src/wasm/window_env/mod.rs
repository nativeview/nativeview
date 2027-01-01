//! The browser window environment a surface reads as traits: safe-area insets
//! (`env(safe-area-inset-*)`), soft-keyboard insets ([`keyboard`]), the preferred color scheme
//! (`prefers-color-scheme`), the primary pointer, and whether the page is being printed.
//!
//! One source samples them, keeps the last delivered [`WindowEnv`], and hands only what
//! changed to the session: inset changes as one canonical `SERVICE_WINDOW` host-event batch
//! (`NV_EVENT_WINDOW_SAFE_AREA_INSETS`, `NV_EVENT_WINDOW_KEYBOARD_INSETS`, the records every other
//! host sends), the color scheme and printing through the session's own inputs. Before Frame 1 the
//! values are seeded without a frame; afterwards one frame commits all changes of a sample.

pub mod keyboard;
#[cfg(target_arch = "wasm32")] mod live;
#[cfg(target_arch = "wasm32")] mod reveal;
#[cfg(target_arch = "wasm32")] mod safari_probe;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "dev"))]
mod paired_tests;

use nativeview_abi::{keyboard::KeyboardInsets, BrowserViewportAlignment, ColorScheme, DisplayCornerRadii, DisplayCutout, DisplayCutoutEdge, NvHostEventBatchBuilder, ScreenOrientationKind, NV_EVENT_WINDOW_DISPLAY_CORNERS, NV_EVENT_WINDOW_DISPLAY_CUTOUT, NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW};
use nativeview_interop::{traits::PointerKind, SafeAreaInsets};
#[cfg(target_arch = "wasm32")]
pub(crate) use live::{WindowEnvGuard, WindowEnvHandle};
#[cfg(all(target_arch = "wasm32", feature = "dev"))]
pub(crate) use live::{schedule_target_microtask_retry, EnvState, EnvSyncHandler, WindowEnvTarget};

/// Maps a `(prefers-color-scheme: dark)` match to [`ColorScheme`].
#[inline] pub const fn color_scheme_from_dark_match(matches_dark: bool) -> ColorScheme { if matches_dark { ColorScheme::Dark } else { ColorScheme::Light } }

/// The side the device's top points to, from `screen.orientation.angle`.
#[inline] pub const fn landscape_cutout_edge(angle: Option<u16>) -> DisplayCutoutEdge { match angle { Some(90) => DisplayCutoutEdge::Left, Some(270) => DisplayCutoutEdge::Right, _ => DisplayCutoutEdge::None } }

/// Maps `screen.orientation.type` to [`ScreenOrientationKind`].
#[inline] #[must_use] pub fn screen_orientation_kind(raw: Option<&str>) -> ScreenOrientationKind { ScreenOrientationKind::from_web_type(raw) }

/// Parses a CSS pixel value string (e.g. `"59px"`, `"0px"`) into a finite non-negative `f32`.
#[inline] pub(crate) fn parse_css_px(raw: &str) -> f32 {
    let t = raw.trim();
    match nativeview_abi::num::parse_f32(t.strip_suffix("px").unwrap_or(t).trim()) { Some(v) if v.is_finite() && v > 0.0 => v, _ => 0.0 }
}

/// Resolves hardware display corner radii from calibrated Safari/iPhone viewport alignment,
/// falling back to [`DisplayCornerRadii::from_iphone_screen`] only in standalone/fullscreen PWA mode.
#[inline] #[must_use] pub const fn resolve_browser_display_corners(
    alignment: BrowserViewportAlignment, screen_w: f32, screen_h: f32, dpr: f32, safe_area: SafeAreaInsets, standalone_fullscreen: bool,
) -> DisplayCornerRadii {
    let s = safe_area.sanitized();
    let notch = if s.top >= s.left && s.top >= s.right { s.top } else if s.left >= s.right { s.left } else { s.right };
    alignment.resolve_display_corners(screen_w, screen_h, dpr, if notch > 0.0 { notch } else { s.bottom }, standalone_fullscreen)
}

/// One sample of the browser window environment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowEnv {
    /// `env(safe-area-inset-*)`.
    pub safe_area: SafeAreaInsets,
    /// Inferred or configured hardware display cutout geometry.
    pub display_cutout: DisplayCutout,
    /// Hardware display corner radii (`DisplayCornerRadii::ZERO` on desktop).
    pub display_corners: DisplayCornerRadii,
    /// Calibrated iPhone/Safari/Duo viewport geometry (`BrowserViewportAlignment::NONE` elsewhere).
    pub browser_alignment: BrowserViewportAlignment,
    /// Soft-keyboard occlusion.
    pub keyboard: KeyboardInsets,
    /// `prefers-color-scheme`; `None` until delivered.
    pub color_scheme: Option<ColorScheme>,
    /// Kind of the primary pointer (`(pointer: coarse)`).
    pub pointer_kind: Option<PointerKind>,
    /// Between `beforeprint` and `afterprint`.
    pub printing: bool,
    /// `prefers-reduced-motion: reduce`.
    pub reduced_motion: bool,
    /// `(prefers-contrast: more), (forced-colors: active)`.
    pub high_contrast: bool,
}

impl WindowEnv {
    /// What a session assumes before the first delivery.
    pub const INITIAL: Self = Self { safe_area: SafeAreaInsets::ZERO, display_cutout: DisplayCutout::NONE, display_corners: DisplayCornerRadii::ZERO, browser_alignment: BrowserViewportAlignment::NONE, keyboard: KeyboardInsets::HIDDEN, color_scheme: None, pointer_kind: None, printing: false, reduced_motion: false, high_contrast: false };
}

/// Which [`WindowEnv`] fields an event invalidates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EnvSignals(u8);

impl EnvSignals {
    /// Nothing.
    pub const NONE: Self = Self(0);
    /// [`WindowEnv::safe_area`].
    pub const SAFE_AREA: Self = Self(1);
    /// [`WindowEnv::keyboard`].
    pub const KEYBOARD: Self = Self(2);
    /// [`WindowEnv::color_scheme`].
    pub const COLOR_SCHEME: Self = Self(4);
    /// [`WindowEnv::pointer_kind`].
    pub const POINTER: Self = Self(8);
    /// [`WindowEnv::printing`] ends. Wins over [`Self::PRINT_BEGIN`].
    pub const PRINT_END: Self = Self(16);
    /// [`WindowEnv::printing`] begins. Excluded from [`Self::ALL`].
    pub const PRINT_BEGIN: Self = Self(32);
    /// [`WindowEnv::reduced_motion`].
    pub const REDUCED_MOTION: Self = Self(64);
    /// [`WindowEnv::high_contrast`].
    pub const HIGH_CONTRAST: Self = Self(128);
    /// Every field, sampled outside of printing.
    pub const ALL: Self = Self(1 | 2 | 4 | 8 | 16 | 64 | 128);

    /// What these signals make of [`WindowEnv::printing`].
    #[inline] #[must_use] pub const fn printing(self, before: bool) -> bool { !self.contains(Self::PRINT_END) && (before || self.contains(Self::PRINT_BEGIN)) }
    /// `self ∪ other`.
    #[inline] #[must_use] pub const fn union(self, other: Self) -> Self { Self(self.0 | other.0) }
    /// `self \ other`.
    #[inline] #[must_use] pub const fn without(self, other: Self) -> Self { Self(self.0 & !other.0) }
    /// Whether every signal of `other` is in `self`.
    #[inline] pub const fn contains(self, other: Self) -> bool { self.0 & other.0 == other.0 }
    /// Whether no signal is set.
    #[inline] pub const fn is_empty(self) -> bool { self.0 == 0 }
}

/// Appends the `SERVICE_WINDOW` host-event records of `next` that differ from `prev` into
/// `builder`. Returns `true` when at least one record was pushed. Safe area precedes keyboard.
pub fn encode_env_changes_into(
    prev: &WindowEnv,
    next: &WindowEnv,
    builder: &mut NvHostEventBatchBuilder,
) -> bool {
    let (sa, cu, dc) = (next.safe_area.sanitized(), next.display_cutout.sanitized(), next.display_corners.sanitized());
    let (sa_ch, cu_ch, dc_ch, kb_ch) = (
        sa != prev.safe_area.sanitized(),
        cu != prev.display_cutout.sanitized(),
        dc != prev.display_corners.sanitized(),
        next.keyboard != prev.keyboard,
    );
    let pointer = next.pointer_kind.filter(|_| next.pointer_kind != prev.pointer_kind);
    if !sa_ch && !cu_ch && !dc_ch && !kb_ch && pointer.is_none() {
        return false;
    }
    let mut wrote = false;
    if sa_ch && builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &sa.to_le_bytes()).is_ok() {
        wrote = true;
    }
    if cu_ch {
        let (buf, len) = cu.to_le_bytes();
        if builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &buf[..len]).is_ok() {
            wrote = true;
        }
    }
    if dc_ch && builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CORNERS, &dc.to_le_bytes()).is_ok() {
        wrote = true;
    }
    if kb_ch && builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &next.keyboard.to_le_bytes()).is_ok() {
        wrote = true;
    }
    if let Some(kind) = pointer
        && builder.push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &u32::from(kind as u8).to_le_bytes()).is_ok()
    {
        wrote = true;
    }
    wrote
}

/// The `SERVICE_WINDOW` host-event batch carrying the insets and pointer kind of `next` that
/// differ from `prev` (`None` when unchanged). Safe area precedes keyboard, as on native hosts.
pub fn encode_env_changes(prev: &WindowEnv, next: &WindowEnv) -> Option<Vec<u8>> {
    let mut b = NvHostEventBatchBuilder::with_capacity(288);
    encode_env_changes_into(prev, next, &mut b).then(|| b.into_bytes())
}

/// Routes changed insets, display corners, pointer kind, reduced-motion, and `MediaEnv` state
/// from `(prev, next)` directly into a [`crate::pairing::PairedWebSession`]'s reusable host-event
/// scratch buffer (zero intermediate `Vec<u8>` allocation in steady state), refreshing pure-Rust
/// style-driven visibility transitions when needed. Returns `true` when host events or visibility
/// events were forwarded/queued.
#[cfg(feature = "dev")]
pub fn deliver_env_changes_to_paired(
    session: &mut crate::pairing::PairedWebSession,
    prev: &WindowEnv,
    next: &WindowEnv,
) -> bool {
    let corners = next.display_corners.sanitized();
    if corners != prev.display_corners.sanitized() {
        session.backend_mut().set_display_corners(corners);
    }
    let reduced_changed = next.reduced_motion != prev.reduced_motion;
    let scheme_changed = next.color_scheme != prev.color_scheme;
    let contrast_changed = next.high_contrast != prev.high_contrast;
    let printing_changed = next.printing != prev.printing;
    let host_sent = session.report_host_events_with(|builder| {
        let mut wrote = encode_env_changes_into(prev, next, builder);
        if reduced_changed
            && builder
                .push_push(
                    SERVICE_WINDOW,
                    nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION,
                    &u32::from(next.reduced_motion).to_le_bytes(),
                )
                .is_ok()
        {
            wrote = true;
        }
        if scheme_changed
            && let Some(scheme) = next.color_scheme
            && builder
                .push_push(
                    SERVICE_WINDOW,
                    nativeview_abi::NV_EVENT_WINDOW_COLOR_SCHEME,
                    &u32::from(scheme as u8).to_le_bytes(),
                )
                .is_ok()
        {
            wrote = true;
        }
        if contrast_changed
            && builder
                .push_push(
                    SERVICE_WINDOW,
                    nativeview_abi::NV_EVENT_WINDOW_HIGH_CONTRAST,
                    &u32::from(next.high_contrast).to_le_bytes(),
                )
                .is_ok()
        {
            wrote = true;
        }
        if printing_changed
            && builder
                .push_push(
                    SERVICE_WINDOW,
                    nativeview_abi::NV_EVENT_WINDOW_PRINTING,
                    &u32::from(next.printing).to_le_bytes(),
                )
                .is_ok()
        {
            wrote = true;
        }
        wrote
    });
    {
        let media = session.backend_mut().media_env_mut();
        if next.color_scheme != prev.color_scheme
            && let Some(scheme) = next.color_scheme
        {
            media.dark_mode = scheme == ColorScheme::Dark;
        }
        if next.printing != prev.printing {
            media.is_print = next.printing;
        }
        if reduced_changed {
            media.reduced_motion = next.reduced_motion;
        }
        if next.pointer_kind != prev.pointer_kind
            && let Some(kind) = next.pointer_kind
        {
            media.coarse_pointer = kind == PointerKind::Coarse;
        }
        if next.high_contrast != prev.high_contrast {
            if next.high_contrast {
                if media.contrast == nativeview_tables::media::MediaContrastPref::NoPreference
                    && !media.forced_colors
                {
                    media.contrast = nativeview_tables::media::MediaContrastPref::More;
                }
            } else if media.contrast == nativeview_tables::media::MediaContrastPref::More {
                media.contrast = nativeview_tables::media::MediaContrastPref::NoPreference;
            }
        }
    }
    let vis_queued = if next != prev {
        session.refresh_visibility_and_queue_events()
    } else {
        false
    };
    host_sent || vis_queued
}
