//! Declarative `nativeview-view` (`view!`) + `nativeview-ui` apps for the Companion Launcher,
//! QR Scanner, Permissions & Storage Inspector, host-isolated Dev Sheet, and Error Recovery UI.

mod clipboard;
mod dev_sheet;
mod error_recovery;
mod launcher;
mod loading;
mod permissions;
mod qr_scanner;

use std::sync::Arc;

use nativeview_abi::{ColorScheme, SurfaceId};
use nativeview_app::{ReactiveRuntimeApp, use_direct_event, use_direct_host};
use nativeview_interop::traits::use_trait;
use nativeview_reactive::{LocalSignal, SharedSignal, create_effect};
use nativeview_style::TypedStyle;
use nativeview_system_env::SystemEnvBackend;
use nativeview_system_env::{
    DirectSystemEnvClient, EVENT_THEME_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID, ThemeSnapshot,
    decode_system_env_theme_changed,
};
use nativeview_ui::{Theme, ThemeProvider};
use nativeview_view::{AnyView, View, component, view};

use crate::controller::{CompanionController, RecoveryErrorInfo};
use loading::LoadingView;

pub use dev_sheet::DevSheetApp;
pub use error_recovery::ErrorRecoveryView;
pub use launcher::CompanionLauncherApp;
pub use qr_scanner::handle_scanned_barcode;

/// One curated showcase destination displayed on the Companion Launcher home screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeaturedItem {
    /// Stable identifier (used for `test_id`).
    pub id: &'static str,
    /// Card heading.
    pub title: &'static str,
    /// Short factual description.
    pub subtitle: &'static str,
    /// Category label rendered in a quiet badge.
    pub category: &'static str,
    /// Target HTTPS URL opened when tapped.
    pub url: &'static str,
}

/// Curated showcase destinations linking directly to `nativeview.org` guest bundles.
pub const FEATURED_SHOWCASE: &[FeaturedItem] = &[
    FeaturedItem {
        id: "docs",
        title: "nativeview.org Docs",
        subtitle: "Interactive documentation, API references, and live guides.",
        category: "Docs",
        url: "https://nativeview.org/docs",
    },
    FeaturedItem {
        id: "camera-motion",
        title: "Camera & Motion Playgrounds",
        subtitle: "Live native camera capture, QR scanning, and spring physics.",
        category: "Playground",
        url: "https://nativeview.org/docs/modules/camera",
    },
    FeaturedItem {
        id: "kitchen-sink",
        title: "Kitchen Sink",
        subtitle: "Component gallery covering inputs, overlays, charts, and themes.",
        category: "Showcase",
        url: "https://nativeview.org/examples/kitchen-sink",
    },
    FeaturedItem {
        id: "studio",
        title: "Studio Workspace",
        subtitle: "Multi-pane workspace layout, inspector, and canvas viewport.",
        category: "Workspace",
        url: "https://nativeview.org/examples/studio",
    },
];

/// Keeps the Companion surface and its system controls in the same appearance.
#[component]
fn CompanionTheme(children: AnyView) -> impl View {
    let host = use_direct_host();
    let snapshot = LocalSignal::new(None::<ThemeSnapshot>);

    create_effect(move || {
        let _ = host.binding_revision();
        let theme = host
            .client::<DirectSystemEnvClient>()
            .and_then(|client| client.get_theme().ok())
            .map(ThemeSnapshot::from);
        snapshot.set_if_changed(theme);
    });
    use_direct_event(NV_MOD_SYSTEM_ENV_SERVICE_ID, EVENT_THEME_CHANGED, move |payload| {
        if let Ok(event) = decode_system_env_theme_changed(payload) {
            snapshot.set_if_changed(Some(ThemeSnapshot::from(event.snapshot)));
        }
    });

    view! {
        ThemeProvider(theme: move || {
            let system = snapshot.get();
            let scheme = system
                .and_then(|theme| theme.color_scheme)
                .unwrap_or_else(use_trait::<ColorScheme>);
            let theme = match scheme {
                ColorScheme::Dark => Theme::DARK,
                ColorScheme::Light => Theme::LIGHT,
            };
            system.map_or(theme, |system| theme.with_text_scale(system.font_scale()))
        }) {
            {children}
        }
    }
}

/// Shared section heading typography style derived from `theme`.
pub(crate) fn section_heading_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .font_size(14.0)
        .font_weight(600)
        .color(theme.text.primary)
}

/// Shared muted metadata typography style derived from `theme`.
pub(crate) fn muted_text_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .font_size(12.0)
        .color(theme.text.secondary)
}

/// Shared monospace diagnostic style derived from `theme`.
pub(crate) fn mono_text_style(theme: &Theme) -> TypedStyle {
    TypedStyle::new()
        .font_size(12.0)
        .color(theme.text.primary)
}

/// Builds a [`ReactiveRuntimeApp`] hosting [`CompanionLauncherApp`] for `surface_id`.
#[must_use]
pub fn create_launcher_app(
    surface_id: SurfaceId,
    controller: Arc<CompanionController>,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        let ctrl = Arc::clone(&controller);
        view! {
            CompanionTheme {
                CompanionLauncherApp(controller: ctrl)
            }
        }
    })
}

/// Builds a [`ReactiveRuntimeApp`] hosting the isolated [`DevSheetApp`] for a secondary surface.
#[must_use]
pub fn create_dev_sheet_app(
    surface_id: SurfaceId,
    controller: Arc<CompanionController>,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        let ctrl = Arc::clone(&controller);
        view! {
            CompanionTheme {
                DevSheetApp(controller: ctrl)
            }
        }
    })
}

/// Builds the host-owned loading surface for a pending network navigation.
pub(crate) fn create_loading_app(
    surface_id: SurfaceId,
    controller: Arc<CompanionController>,
    ready: SharedSignal<bool>,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        view! {
            CompanionTheme {
                LoadingView(controller: Arc::clone(&controller), ready: ready.clone())
            }
        }
    })
}

/// Builds a [`ReactiveRuntimeApp`] hosting [`ErrorRecoveryView`] on the primary surface when a
/// guest fails to load or traps.
#[must_use]
pub fn create_error_recovery_app(
    surface_id: SurfaceId,
    controller: Arc<CompanionController>,
    error: RecoveryErrorInfo,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        let ctrl = Arc::clone(&controller);
        let err = error.clone();
        view! {
            CompanionTheme {
                ErrorRecoveryView(controller: ctrl, error: err)
            }
        }
    })
}
