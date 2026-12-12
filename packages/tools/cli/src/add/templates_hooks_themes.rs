//! Built-in copy-in reactive hooks (`use-debounce`, `use-media-query`) and installable theme packs
//! (`theme-shadcn-zinc`, `theme-rose`, `theme-emerald`) for `nv add`.

pub(crate) const USE_DEBOUNCE_HOOK: &str = r#"//! Copy-in reactive hook: monotonic debounce controller (`use-debounce`).

use nativeview_reactive::LocalSignal;

/// Debounced reactive state tracking a pending draft value and a committed value.
///
/// Call [`DebouncedState::push`] on every input change (with the current monotonic timestamp in ms)
/// and call [`DebouncedState::flush_if_ready`] from your tick/timer callback once `delay_ms` has
/// elapsed since the latest edit.
#[derive(Clone, Copy)]
pub struct DebouncedState<T: Clone + 'static> {
    latest: LocalSignal<T>,
    committed: LocalSignal<T>,
    last_edit_ms: LocalSignal<u64>,
    delay_ms: u64,
}

impl<T: Clone + PartialEq + 'static> DebouncedState<T> {
    /// Creates a new debounced signal pair with `initial` and `delay_ms`.
    #[must_use]
    pub fn new(initial: T, delay_ms: u64) -> Self {
        Self {
            latest: LocalSignal::new(initial.clone()),
            committed: LocalSignal::new(initial),
            last_edit_ms: LocalSignal::new(0),
            delay_ms,
        }
    }

    /// Records a new draft value at `now_ms`.
    pub fn push(&self, value: T, now_ms: u64) {
        self.latest.set(value);
        self.last_edit_ms.set(now_ms);
    }

    /// Commits the pending draft value if at least `delay_ms` have elapsed since the last edit.
    pub fn flush_if_ready(&self, now_ms: u64) -> bool {
        let elapsed = now_ms.saturating_sub(self.last_edit_ms.get());
        if elapsed >= self.delay_ms {
            let next = self.latest.get();
            if self.committed.get() != next {
                self.committed.set(next);
                return true;
            }
        }
        false
    }

    /// Returns the currently committed (debounced) value.
    #[must_use]
    pub fn value(&self) -> T {
        self.committed.get()
    }

    /// Returns the un-debounced latest draft value.
    #[must_use]
    pub fn draft(&self) -> T {
        self.latest.get()
    }
}

/// Constructs a [`DebouncedState`] with `initial` and `delay_ms`.
#[must_use]
pub fn use_debounce<T: Clone + PartialEq + 'static>(initial: T, delay_ms: u64) -> DebouncedState<T> {
    DebouncedState::new(initial, delay_ms)
}
"#;

pub(crate) const USE_MEDIA_QUERY_HOOK: &str = r#"//! Copy-in reactive hook: responsive viewport breakpoint matching (`use-media-query`).

use nativeview_reactive::LocalSignal;

/// Standard responsive breakpoint thresholds (in logical px).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaBreakpoint {
    /// Narrow phone portrait (`< 640px`).
    Sm,
    /// Tablet portrait (`>= 640px`).
    Md,
    /// Tablet landscape / small laptop (`>= 768px`).
    Lg,
    /// Desktop (`>= 1024px`).
    Xl,
    /// Wide desktop (`>= 1280px`).
    Xl2,
}

impl MediaBreakpoint {
    /// Minimum logical width in px for this breakpoint.
    #[must_use]
    pub const fn min_width_px(self) -> f32 {
        match self {
            Self::Sm => 0.0,
            Self::Md => 640.0,
            Self::Lg => 768.0,
            Self::Xl => 1024.0,
            Self::Xl2 => 1280.0,
        }
    }

    /// Returns `true` when `viewport_width_px` satisfies this breakpoint.
    #[must_use]
    pub fn matches(self, viewport_width_px: f32) -> bool {
        viewport_width_px >= self.min_width_px()
    }
}

/// Evaluates whether `viewport_width` currently satisfies `breakpoint`.
#[must_use]
pub fn use_media_query(viewport_width: LocalSignal<f32>, breakpoint: MediaBreakpoint) -> bool {
    breakpoint.matches(viewport_width.get())
}
"#;

pub(crate) const THEME_SHADCN_ZINC_TEMPLATE: &str = r#"//! Copy-in theme pack: Shadcn Neutral Zinc (`theme-shadcn-zinc`).

use nativeview_interop::traits::UiDensity;
use nativeview_ui::{
    PresentationPresetKey, StylePreset, ThemeMode, ThemePresetCode, UiProvider,
};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the Shadcn Neutral Zinc theme pack.
#[must_use]
pub fn shadcn_zinc_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        preset: StylePreset::Shadcn,
        mode: ThemeMode::System,
        density: UiDensity::Comfortable,
        radius_px: 6,
        accent: None,
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the Shadcn Neutral Zinc theme pack.
#[component]
pub fn ShadcnZincThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    let mut cfg = shadcn_zinc_preset_code();
    cfg.mode = mode;
    UiProvider::builder()
        .preset(cfg.preset)
        .mode(cfg.mode)
        .density(Some(cfg.density))
        .theme_override(Some(cfg.to_theme_override()))
        .presentation(Some(cfg.to_presentation_policy()))
        .children(children)
        .build()
}
"#;

pub(crate) const THEME_ROSE_TEMPLATE: &str = r#"//! Copy-in theme pack: OKLCH Rose Accent (`theme-rose`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_ui::{
    Accent, PresentationPresetKey, StylePreset, ThemeMode, ThemePresetCode, UiProvider,
};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the OKLCH Rose theme pack.
#[must_use]
pub fn rose_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        preset: StylePreset::Shadcn,
        mode: ThemeMode::System,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: Some(Accent::from_srgb(ColorRgba::rgb(0xe1, 0x1d, 0x48))),
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the OKLCH Rose theme pack.
#[component]
pub fn RoseThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    let mut cfg = rose_preset_code();
    cfg.mode = mode;
    UiProvider::builder()
        .preset(cfg.preset)
        .mode(cfg.mode)
        .accent(cfg.accent)
        .density(Some(cfg.density))
        .theme_override(Some(cfg.to_theme_override()))
        .presentation(Some(cfg.to_presentation_policy()))
        .children(children)
        .build()
}
"#;

pub(crate) const THEME_EMERALD_TEMPLATE: &str = r#"//! Copy-in theme pack: OKLCH Emerald Accent (`theme-emerald`).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::UiDensity;
use nativeview_ui::{
    Accent, PresentationPresetKey, StylePreset, ThemeMode, ThemePresetCode, UiProvider,
};
use nativeview_view::{component, AnyView, View};

/// Portable `nv1:...` preset code for the OKLCH Emerald theme pack.
#[must_use]
pub fn emerald_preset_code() -> ThemePresetCode {
    ThemePresetCode {
        preset: StylePreset::Precision,
        mode: ThemeMode::System,
        density: UiDensity::Comfortable,
        radius_px: 8,
        accent: Some(Accent::from_srgb(ColorRgba::rgb(0x10, 0xb9, 0x81))),
        presentation: PresentationPresetKey::Adaptive,
    }
}

/// Root provider applying the OKLCH Emerald theme pack.
#[component]
pub fn EmeraldThemeProvider(
    #[prop(default = ThemeMode::System)] mode: ThemeMode,
    children: AnyView,
) -> impl View {
    let mut cfg = emerald_preset_code();
    cfg.mode = mode;
    UiProvider::builder()
        .preset(cfg.preset)
        .mode(cfg.mode)
        .accent(cfg.accent)
        .density(Some(cfg.density))
        .theme_override(Some(cfg.to_theme_override()))
        .presentation(Some(cfg.to_presentation_policy()))
        .children(children)
        .build()
}
"#;
