//! Shared reactive model (`SharedAtom<MonitorMetrics>`), surface specs, and Direct-FFI client helpers.

use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_app_scene::{
    AppPresence, AppSceneCapabilities, DirectAppSceneClient, DisplayInfo, FlyoutChrome,
    FlyoutSizing, ScreenRect, Size2f, SurfaceMaterial, SurfaceOpenSpec,
};
use nativeview_desktop_menu::{DirectDesktopMenuClient, TrayAnchorRect};
use nativeview_dioxus::{DirectHostHandle, SharedAtom};

pub const TRAY_ID: u32 = 1;
pub const MENU_ITEM_OPEN_FLYOUT: u32 = 100;
pub const MENU_ITEM_SETTINGS: u32 = 101;
pub const MENU_ITEM_CYCLE_PRESENCE: u32 = 102;
pub const MENU_ITEM_SEPARATOR: u32 = 103;
pub const MENU_ITEM_QUIT: u32 = 104;

/// Reactive cross-surface state shared across `"controller"`, `"popover"`, `"settings"`,
/// `"sheet"`, and `"pip"` inside the same `NvAppModule`.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorMetrics {
    pub cpu_pct: u8,
    pub memory_mb: u32,
    pub paused: bool,
    pub show_cpu_in_menubar: bool,
    pub alert_badge: bool,
    pub presence: AppPresence,
    pub flyout_chrome: FlyoutChrome,
    pub veto_settings_close: bool,
    pub vetoed_close_count: u32,
    // Runtime host/surface metadata preserved across `reset_user_settings`.
    pub controller_mounted: bool,
    pub tray_installed: bool,
    pub tray_available: bool,
    pub settings_surface_id: Option<u32>,
    pub settings_surface_mounted: bool,
    pub capabilities: Option<AppSceneCapabilities>,
    pub displays: Vec<DisplayInfo>,
}

impl Default for MonitorMetrics {
    fn default() -> Self {
        Self {
            cpu_pct: 24,
            memory_mb: 512,
            paused: false,
            show_cpu_in_menubar: true,
            alert_badge: false,
            presence: AppPresence::Adaptive,
            flyout_chrome: FlyoutChrome::FloatingPanel,
            veto_settings_close: false,
            vetoed_close_count: 0,
            controller_mounted: false,
            tray_installed: false,
            tray_available: false,
            settings_surface_id: None,
            settings_surface_mounted: false,
            capabilities: None,
            displays: Vec::new(),
        }
    }
}

impl MonitorMetrics {
    /// Resets user-editable preferences and sample metrics while preserving live host/surface
    /// metadata (`settings_surface_id`, `settings_surface_mounted`, `capabilities`, `displays`,
    /// `tray_installed`, `tray_available`, `controller_mounted`).
    pub fn reset_user_settings(&mut self) {
        let defaults = Self::default();
        self.cpu_pct = defaults.cpu_pct;
        self.memory_mb = defaults.memory_mb;
        self.paused = defaults.paused;
        self.show_cpu_in_menubar = defaults.show_cpu_in_menubar;
        self.alert_badge = defaults.alert_badge;
        self.presence = if self
            .capabilities
            .is_some_and(|c| c.supports_accessory_mode)
        {
            defaults.presence
        } else {
            AppPresence::Standard
        };
        self.flyout_chrome = defaults.flyout_chrome;
        self.veto_settings_close = defaults.veto_settings_close;
        self.vetoed_close_count = defaults.vetoed_close_count;
    }

    #[must_use]
    pub fn tray_title(&self) -> String {
        if self.paused {
            "PAUSED".to_owned()
        } else if self.show_cpu_in_menubar {
            format!("{}%", self.cpu_pct)
        } else {
            String::new()
        }
    }

    #[must_use]
    pub fn badge_label(&self) -> Option<String> {
        self.alert_badge.then(|| format!("{}%", self.cpu_pct))
    }

    #[must_use]
    pub const fn presence_label(&self) -> &'static str {
        match self.presence {
            AppPresence::Standard => "Standard",
            AppPresence::Accessory => "Accessory",
            AppPresence::Adaptive => "Adaptive",
        }
    }

    #[must_use]
    pub const fn flyout_chrome_label(&self) -> &'static str {
        match self.flyout_chrome {
            FlyoutChrome::FloatingPanel => "FloatingPanel",
            FlyoutChrome::AttachedPopover => "AttachedPopover",
        }
    }
}

/// Process-wide reactive state shared across all surfaces in the same `NvAppModule`.
pub static MONITOR_STATE: SharedAtom<MonitorMetrics> = SharedAtom::new(MonitorMetrics::default);

/// Cycles `AppPresence` deterministically: `Adaptive` -> `Accessory` -> `Standard` -> `Adaptive`.
#[must_use]
pub const fn next_presence(current: AppPresence) -> AppPresence {
    match current {
        AppPresence::Adaptive => AppPresence::Accessory,
        AppPresence::Accessory => AppPresence::Standard,
        AppPresence::Standard => AppPresence::Adaptive,
    }
}

#[must_use]
pub fn popover_flyout_spec(
    anchor: Option<TrayAnchorRect>,
    chrome: FlyoutChrome,
) -> SurfaceOpenSpec {
    let rect = anchor.map(|a| ScreenRect::new(a.x, a.y, a.width, a.height));
    let mut spec =
        SurfaceOpenSpec::status_flyout("popover", TRAY_ID, rect, Size2f::new(340.0, 280.0));
    spec.chrome = chrome;
    spec.sizing = FlyoutSizing::Intrinsic;
    spec.material = SurfaceMaterial::PopoverVibrancy;
    spec.hibernate_on_dismiss = true;
    spec.min_size = Some(Size2f::new(280.0, 200.0));
    spec.max_size = Some(Size2f::new(460.0, 560.0));
    spec
}

#[must_use]
pub fn popover_primary_fallback_spec() -> SurfaceOpenSpec {
    SurfaceOpenSpec::primary("popover", "NV App Scene Demo", 380.0, 420.0)
}

#[must_use]
pub fn settings_window_spec() -> SurfaceOpenSpec {
    SurfaceOpenSpec::secondary_singleton("settings", "App Scene Demo — Settings", 420.0, 320.0)
}

#[must_use]
pub fn sheet_modal_spec(parent: SurfaceId) -> SurfaceOpenSpec {
    SurfaceOpenSpec::sheet(
        "sheet",
        parent,
        "Native Sheet Preview",
        Size2f::new(360.0, 240.0),
    )
}

#[must_use]
pub fn pip_window_spec() -> SurfaceOpenSpec {
    SurfaceOpenSpec::picture_in_picture("pip", "Live Metrics PiP", 240.0, 140.0)
}

pub(crate) fn direct_clients(
    host: &DirectHostHandle,
) -> (Option<DirectDesktopMenuClient>, Option<DirectAppSceneClient>) {
    let Some(env) = host.env() else {
        return (None, None);
    };
    let async_tbl = Arc::clone(host.local_async());
    // SAFETY: `env` comes directly from the live `DirectHostHandle` owned by this `DioxusSurface`.
    let menu = unsafe { DirectDesktopMenuClient::from_env(env, Arc::clone(&async_tbl)) };
    // SAFETY: Same live `env` and `LocalAsyncTable`.
    let scene = unsafe { DirectAppSceneClient::from_env(env, async_tbl) };
    (menu, scene)
}
