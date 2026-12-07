//! Desktop Skia runner and headless CPU-Skia + live `AccessKitTreeBridge` smoke verifier for
//! `packages/modules/accessibility/example`.

use std::path::Path;

use nativeview_abi::FrameId;
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app, DesktopHostError,
    DesktopPreviewOptions, MinimalDesktopHostBridge,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

use crate::app::AccessibilityShowcaseApp;
use crate::create_accessibility_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 600;

/// Summary produced by [`run_accessibility_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessibilitySmokeReport {
    pub rendered_non_blank: bool,
    pub sort_pixels_distinct: bool,
    pub audit_pixels_distinct: bool,
    pub live_tree_node_count: usize,
    pub live_tree_has_button_role: bool,
}

struct SkiaGeo<'a> {
    store: &'a NodeStore,
    skia: &'a SkiaBackend,
}

impl A11yGeometryProvider for SkiaGeo<'_> {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.skia.visual_rect_of(self.store, id)
    }
}

/// Default [`DesktopPreviewOptions`] for the interactive Accessibility showcase window.
#[must_use]
pub fn accessibility_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Accessibility Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs a headless CPU-Skia + live [`AccessKitTreeBridge`] verification pass driving
/// `AccessibilityShowcaseApp` through sort toggle and live AccessKit audit.
pub fn run_accessibility_smoke(
    screenshot_path: Option<&Path>,
) -> Result<AccessibilitySmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;
    let mut app = ReactiveRuntimeApp::new(create_accessibility_surface());
    let mut skia = SkiaBackend::new();

    let initial_root = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "a11y-showcase-root",
        0,
    )?;
    let initial_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "a11y-inspector",
        0,
    )?;

    press_test_id(app.surface_mut(), "action-toggle-sort")?;
    let sorted_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "a11y-inspector",
        0,
    )?;

    press_test_id(app.surface_mut(), "action-run-audit")?;
    let audited_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "a11y-inspector",
        0,
    )?;

    // Project the LIVE laid-out NodeStore into an AccessKit TreeUpdate via real Skia geometry.
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = SkiaGeo {
        store: app.surface().store(),
        skia: &skia,
    };
    let live_update =
        bridge.build_full_tree_update(app.surface().store(), &geo, "Accessibility Showcase");
    let live_tree_has_button_role = live_update
        .nodes
        .iter()
        .any(|(_, node)| node.role() == accesskit::Role::Button);

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            accessibility_window_options(),
            path.to_path_buf(),
            MinimalDesktopHostBridge::new(),
            AccessibilityShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(AccessibilitySmokeReport {
        rendered_non_blank: has_non_uniform_pixels(&initial_root.rgba),
        sort_pixels_distinct: sorted_card.rgba != initial_card.rgba,
        audit_pixels_distinct: audited_card.rgba != sorted_card.rgba,
        live_tree_node_count: live_update.nodes.len(),
        live_tree_has_button_role,
    })
}

/// Launches the interactive Desktop Skia window hosting `AccessibilityShowcaseApp`.
pub fn run_accessibility_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app(accessibility_window_options(), AccessibilityShowcaseApp::new)
}
