//! Declarative `nativeview-view` (`view!`) + `nativeview-ui` apps for the Companion Launcher,
//! QR Scanner, Permissions & Storage Inspector, host-isolated Dev Sheet, and Error Recovery UI.

mod clipboard;
mod dev_sheet;
mod error_recovery;
mod launcher;
mod permissions;
mod qr_scanner;

use std::sync::Arc;

use nativeview_abi::{ColorScheme, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_interop::traits::use_trait;
use nativeview_style::TypedStyle;
use nativeview_ui::{Theme, ThemeProvider};
use nativeview_view::view;

use crate::controller::{CompanionController, RecoveryErrorInfo};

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

/// Resolves the Companion shell [`Theme`] from ambient OS `ColorScheme` traits.
pub(crate) fn companion_theme() -> Theme {
    match use_trait::<ColorScheme>() {
        ColorScheme::Dark => Theme::DARK,
        ColorScheme::Light => Theme::LIGHT,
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
            ThemeProvider(theme: companion_theme) {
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
            ThemeProvider(theme: companion_theme) {
                DevSheetApp(controller: ctrl)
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
            ThemeProvider(theme: companion_theme) {
                ErrorRecoveryView(controller: ctrl, error: err)
            }
        }
    })
}
