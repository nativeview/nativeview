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
#[cfg(target_arch = "wasm32")]
mod live;
#[cfg(target_arch = "wasm32")]
mod reveal;
#[cfg(test)]
mod tests;

use nativeview_abi::{
    ColorScheme, DisplayCutout, DisplayCutoutEdge, NvHostEventBatchBuilder, NV_EVENT_WINDOW_DISPLAY_CUTOUT,
    NV_EVENT_WINDOW_KEYBOARD_INSETS, NV_EVENT_WINDOW_POINTER_KIND, NV_EVENT_WINDOW_REDUCED_MOTION, NV_EVENT_WINDOW_SAFE_AREA_INSETS,
    SERVICE_WINDOW,
};
use nativeview_interop::traits::PointerKind;
use nativeview_interop::SafeAreaInsets;
use nativeview_abi::keyboard::KeyboardInsets;

#[cfg(target_arch = "wasm32")]
pub(crate) use live::{WindowEnvGuard, WindowEnvHandle};

/// Maps a `(prefers-color-scheme: dark)` match to [`ColorScheme`].
#[inline]
pub const fn color_scheme_from_dark_match(matches_dark: bool) -> ColorScheme {
    if matches_dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    }
}

/// The side the device's top points to, from `screen.orientation.angle` (degrees the content is
/// turned clockwise against the device).
#[inline]
pub const fn landscape_cutout_edge(angle: Option<u16>) -> DisplayCutoutEdge {
    match angle {
        Some(90) => DisplayCutoutEdge::Left,
        Some(270) => DisplayCutoutEdge::Right,
        _ => DisplayCutoutEdge::None,
    }
}

/// Parses a CSS pixel value string (e.g. `"59px"`, `"0px"`) into a finite non-negative `f32`.
#[inline]
pub(crate) fn parse_css_px(raw: &str) -> f32 {
    let trimmed = raw.trim();
    let num = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
    match nativeview_abi::num::parse_f32(num) {
        Some(v) if v.is_finite() && v > 0.0 => v,
        _ => 0.0,
    }
}

/// One sample of the browser window environment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowEnv {
    /// `env(safe-area-inset-*)`.
    pub safe_area: SafeAreaInsets,
    /// Inferred or configured hardware display cutout geometry (`DisplayCutout::NONE` on desktop).
    pub display_cutout: DisplayCutout,
    /// Soft-keyboard occlusion.
    pub keyboard: KeyboardInsets,
    /// `prefers-color-scheme`; `None` until delivered (SSR hydration defers it past Frame 1 so
    /// the hydrated tree matches the server HTML).
    pub color_scheme: Option<ColorScheme>,
    /// Kind of the primary pointer (`(pointer: coarse)`).
    pub pointer_kind: Option<PointerKind>,
    /// Between `beforeprint` and `afterprint`.
    pub printing: bool,
    /// `prefers-reduced-motion: reduce`.
    pub reduced_motion: bool,
}

impl WindowEnv {
    /// What a session assumes before the first delivery.
    pub const INITIAL: Self = Self {
        safe_area: SafeAreaInsets::ZERO,
        display_cutout: DisplayCutout::NONE,
        keyboard: KeyboardInsets::HIDDEN,
        color_scheme: None,
        pointer_kind: None,
        printing: false,
        reduced_motion: false,
    };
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
    /// [`WindowEnv::printing`] ends. It wins over [`Self::PRINT_BEGIN`]: when both had to wait, the
    /// paper is out already.
    pub const PRINT_END: Self = Self(16);
    /// [`WindowEnv::printing`] begins. Only its event tells, so [`Self::ALL`] does not have it.
    pub const PRINT_BEGIN: Self = Self(32);
    /// [`WindowEnv::reduced_motion`].
    pub const REDUCED_MOTION: Self = Self(64);
    /// Every field, sampled outside of printing.
    pub const ALL: Self = Self(1 | 2 | 4 | 8 | 16 | 64);

    /// What these signals make of [`WindowEnv::printing`].
    #[inline]
    #[must_use]
    pub const fn printing(self, before: bool) -> bool {
        !self.contains(Self::PRINT_END) && (before || self.contains(Self::PRINT_BEGIN))
    }

    /// `self ∪ other`.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `self \ other`.
    #[inline]
    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether every signal of `other` is in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no signal is set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// The `SERVICE_WINDOW` host-event batch carrying the insets, pointer kind, and motion
/// preference of `next` that differ from `prev` (`None` when they are unchanged). Safe area precedes keyboard, as on native hosts.
pub fn encode_env_changes(prev: &WindowEnv, next: &WindowEnv) -> Option<Vec<u8>> {
    let safe_area = next.safe_area.sanitized();
    let safe_area_changed = safe_area != prev.safe_area.sanitized();
    let cutout = next.display_cutout.sanitized();
    let cutout_changed = cutout != prev.display_cutout.sanitized();
    let keyboard_changed = next.keyboard != prev.keyboard;
    let pointer = next.pointer_kind.filter(|_| next.pointer_kind != prev.pointer_kind);
    let motion_changed = next.reduced_motion != prev.reduced_motion;
    if !safe_area_changed && !cutout_changed && !keyboard_changed && !motion_changed && pointer.is_none() {
        return None;
    }
    let mut builder = NvHostEventBatchBuilder::with_capacity(224);
    if safe_area_changed {
        builder
            .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &safe_area.to_le_bytes())
            .ok()?;
    }
    if cutout_changed {
        let (buf, len) = cutout.to_le_bytes();
        builder
            .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_DISPLAY_CUTOUT, &buf[..len])
            .ok()?;
    }
    if keyboard_changed {
        builder
            .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_KEYBOARD_INSETS, &next.keyboard.to_le_bytes())
            .ok()?;
    }
    if let Some(kind) = pointer {
        builder
            .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_POINTER_KIND, &u32::from(kind as u8).to_le_bytes())
            .ok()?;
    }
    if motion_changed {
        builder
            .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_REDUCED_MOTION, &u32::from(next.reduced_motion).to_le_bytes())
            .ok()?;
    }
    Some(builder.into_bytes())
}
