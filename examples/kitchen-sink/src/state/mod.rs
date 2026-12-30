//! Kitchen Sink v2 application state, env/prop bootstrap, theme builder, RTL layout direction,
//! thread-local mount handoff, and versioned binary state snapshots (`NV_KITCHEN_SINK`).

mod codec;
mod presets;

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_desktop_menu::DesktopMenuCapabilities;
use nativeview_i18n::CalendarDate;
use nativeview_tables::LayoutDirection;
use nativeview_ui::{
    DateRange, PlatformLook, PresentationPresetKey, Skin, Theme, ThemeConfig, use_system_appearance,
};

pub use codec::{
    decode_kitchen_sink_state, encode_kitchen_sink_state, KITCHEN_SINK_STATE_MAGIC,
    KITCHEN_SINK_STATE_VERSION,
};
/// The theme control uses the shared `nativeview_ui` modes: `System` ("Auto") follows the OS appearance.
pub use nativeview_ui::ThemeMode;
pub use presets::{
    density_id, density_label, next_density, next_theme_mode, parse_theme_mode, AccentPreset,
    ChromeMode, DensityPreset, GalleryGroup, GallerySection, LocalePreset, TextScalePreset,
};
pub use nativeview_motion::SpringPreset;

/// The gallery's showcase date (default selection, calendar "today", and fallback for
/// date-dependent readouts).
pub const SHOWCASE_DATE: CalendarDate = CalendarDate { year: 2026, month: 11, day: 25 };

/// Complete persisted & runtime state for `KitchenSinkApp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitchenSinkState {
    pub active_section: GallerySection,
    pub theme_mode: ThemeMode,
    /// Shell chrome visibility (`Full` vs `Minimal` stage-only mode, runtime/bootstrap state).
    pub chrome_mode: ChromeMode,
    /// Control presentation policy for the whole gallery (`NV_PRESENTATION` / `presentation`
    /// prop; runtime/bootstrap state, not persisted).
    pub presentation: PresentationPresetKey,
    /// Active OS design-language look layered over the resolved theme.
    pub platform_look: PlatformLook,
    /// Optional OKLCH accent override from the Workbench popover.
    pub accent: AccentPreset,
    /// Optional interactive Dynamic Type override (runtime-only, not persisted). When `None`,
    /// the gallery tracks live OS/browser `TextScale` from `EVENT_THEME_CHANGED`.
    pub text_scale_override: Option<TextScalePreset>,
    pub density: DensityPreset,
    pub locale: LocalePreset,
    pub pseudo_locale: bool,
    /// The workbench can force reduced motion on top of the host preference.
    pub reduced_motion: bool,
    pub counter: i32,
    pub checkbox_terms: bool,
    pub checkbox_indeterminate: bool,
    pub switch_notifications: bool,
    pub switch_telemetry: bool,
    pub combobox_single: String,
    pub combobox_multi: Vec<String>,
    pub selected_date: Option<CalendarDate>,
    pub selected_range: Option<DateRange>,
    pub notes: String,
    pub spring_preset: SpringPreset,
    pub motion_toggled: bool,
    pub active_tab: String,
    /// Detected native desktop-menu / tray capabilities (runtime host state, not persisted).
    pub desktop_menu_caps: DesktopMenuCapabilities,
    /// Whether the Kitchen Sink demo OS menu bar is currently installed (runtime host state).
    pub desktop_menu_installed: bool,
    /// Whether the Kitchen Sink demo OS tray icon is currently active (runtime host state).
    pub desktop_tray_active: bool,
    /// Human-readable summary of the last received `DesktopMenuEvent` (runtime host state).
    pub desktop_menu_last_event: String,
}

impl Default for KitchenSinkState {
    fn default() -> Self {
        Self {
            active_section: GallerySection::Overview,
            theme_mode: ThemeMode::System,
            chrome_mode: ChromeMode::Full,
            presentation: PresentationPresetKey::Adaptive,
            platform_look: PlatformLook::Auto,
            accent: AccentPreset::Default,
            text_scale_override: None,
            density: DensityPreset::Comfortable,
            locale: LocalePreset::EnUs,
            pseudo_locale: false,
            reduced_motion: false,
            counter: 0,
            checkbox_terms: true,
            checkbox_indeterminate: true,
            switch_notifications: true,
            switch_telemetry: false,
            combobox_single: "rust".to_owned(),
            combobox_multi: vec!["taffy".to_owned(), "skia".to_owned()],
            selected_date: Some(SHOWCASE_DATE),
            selected_range: CalendarDate::new(2026, 11, 20)
                .ok()
                .zip(CalendarDate::new(2026, 11, 28).ok())
                .map(|(start, end)| DateRange::new(start, end)),
            notes: "NV binary CommandBuffer renders identically on Web, Skia, Apple, Android & Win32."
                .to_owned(),
            spring_preset: SpringPreset::Snappy,
            motion_toggled: false,
            active_tab: "architecture".to_owned(),
            desktop_menu_caps: DesktopMenuCapabilities::default(),
            desktop_menu_installed: false,
            desktop_tray_active: false,
            desktop_menu_last_event: "None".to_owned(),
        }
    }
}

impl KitchenSinkState {
    /// Initializes state applying `NV_DEMO`, `NV_THEME`, and `NV_CHROME` environment overrides
    /// when present (on non-wasm targets).
    pub fn from_env() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::from_env_lookup(|key| std::env::var(key).ok())
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::default()
        }
    }

    /// Deterministic bootstrap helper shared by [`Self::from_env`] and unit tests.
    pub fn from_env_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Self {
        let mut st = Self::default();
        if let Some(demo) = lookup("NV_DEMO") {
            let _ = st.apply_bootstrap_option("demo", &demo);
        }
        if let Some(theme) = lookup("NV_THEME") {
            let _ = st.apply_bootstrap_option("theme", &theme);
        }
        if let Some(chrome) = lookup("NV_CHROME") {
            let _ = st.apply_bootstrap_option("chrome", &chrome);
        }
        if let Some(presentation) = lookup("NV_PRESENTATION") {
            let _ = st.apply_bootstrap_option("presentation", &presentation);
        }
        st
    }

    /// Single shared parser for bootstrap options coming from env vars (`NV_DEMO`/`NV_THEME`/
    /// `NV_CHROME`/`NV_PRESENTATION`) or host `set_props` (`demo`/`section`, `theme`, `chrome`,
    /// `presentation`).
    pub fn apply_bootstrap_option(&mut self, key: &str, value: &str) -> bool {
        match key {
            "demo" | "section" => {
                if let Some(sec) = GallerySection::from_id(value) {
                    let changed = self.active_section != sec;
                    self.active_section = sec;
                    return changed;
                }
                false
            }
            "theme" => {
                if let Some(mode) = parse_theme_mode(value) {
                    let changed = self.theme_mode != mode;
                    self.theme_mode = mode;
                    return changed;
                }
                false
            }
            "chrome" => {
                if let Some(mode) = ChromeMode::parse(value) {
                    let changed = self.chrome_mode != mode;
                    self.chrome_mode = mode;
                    return changed;
                }
                false
            }
            "presentation" => {
                if let Some(key) = PresentationPresetKey::parse(value.trim()) {
                    let changed = self.presentation != key;
                    self.presentation = key;
                    return changed;
                }
                false
            }
            _ => false,
        }
    }

    /// Active reading/layout direction derived from [`Self::locale`] (`Rtl` for Arabic, `Ltr`
    /// otherwise).
    #[inline]
    pub const fn layout_direction(&self) -> LayoutDirection {
        self.locale.layout_direction()
    }

    /// Builds the active [`Theme`] for `ThemeProvider`, honoring `theme_mode`, `density`,
    /// `platform_look`, `accent`, and `reduced_motion` (`Theme.motion`).
    pub fn build_theme(&self) -> Theme {
        let mut theme = ThemeConfig {
            mode: self.theme_mode,
            density: self.density,
            accent: self.accent.accent(),
            ..ThemeConfig::new(Skin::Precision)
        }
        .resolve(use_system_appearance());
        if self.platform_look != PlatformLook::Auto {
            theme = theme.with_platform_look(self.platform_look);
            if let Some(accent) = self.accent.accent() {
                theme = theme.with_accent(accent);
            }
        }
        if self.reduced_motion || use_reduced_motion() {
            theme.motion = theme.motion.reduced();
        }
        theme
    }
}

/// The effective preference includes the gallery's local trait override.
pub(crate) fn use_reduced_motion() -> bool {
    nativeview_interop::traits::use_trait::<nativeview_interop::traits::ReducedMotion>()
}

/// Shared synchronized store bridging `KitchenSinkModule` and the `KitchenSinkApp` view tree.
pub type SharedKitchenSinkStore = Arc<Mutex<KitchenSinkState>>;

pub type SharedHostServices = Arc<nativeview_host_services::FfiHostServices>;

thread_local! {
    static PENDING_STORE: RefCell<Option<SharedKitchenSinkStore>> = const { RefCell::new(None) };
    static PENDING_HOST_SERVICES: RefCell<Option<SharedHostServices>> = const { RefCell::new(None) };
}

pub(crate) fn set_pending_store(store: Option<SharedKitchenSinkStore>) {
    PENDING_STORE.with(|slot| *slot.borrow_mut() = store);
}

pub(crate) fn take_or_default_store() -> SharedKitchenSinkStore {
    PENDING_STORE
        .with(|slot| slot.borrow_mut().take())
        .unwrap_or_else(|| Arc::new(Mutex::new(KitchenSinkState::from_env())))
}

pub(crate) fn set_pending_host_services(host: Option<SharedHostServices>) {
    PENDING_HOST_SERVICES.with(|slot| *slot.borrow_mut() = host);
}

pub(crate) fn take_or_default_host_services() -> SharedHostServices {
    PENDING_HOST_SERVICES
        .with(|slot| slot.borrow_mut().take())
        .unwrap_or_else(|| Arc::new(nativeview_host_services::FfiHostServices::new()))
}
