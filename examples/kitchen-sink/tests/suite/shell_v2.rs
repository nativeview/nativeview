//! Kitchen Sink v2 Slice 1 integration tests:
//! - `NV_DEMO` / `NV_THEME` / `NV_CHROME` / `NV_PRESENTATION` env bootstrap & demo aliases (`camera`, `drag-drop`, `virtualization`)
//! - `set_props` (`demo`, `section`, `theme`, `chrome`) live state updates & `ChromeMode::Minimal`
//! - `reduced_motion` wiring into `Theme.motion`
//! - `locale` (`ar-EG` / `en-US`) wiring into `LayoutDirection::Rtl` / `Ltr` on `kitchen-sink-root`
//! - 44 px topbar, collapsible desktop sidebar (`ks-sidebar-toggle`), mobile drawer (`ks-mobile-drawer`),
//!   Workbench popover (`PlatformLook` & `AccentPreset`), and `DemoStage`.

use std::collections::HashMap;

use nativeview_abi::{FrameId, NvMapEntry, NvPropsRef, NvValue, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::{
    create_surface, AccentPreset, ChromeMode, DemoStage, GallerySection, KitchenSinkModule,
    KitchenSinkState, LocalePreset, SectionHeader, ThemeMode,
};
use nativeview_tables::tables::{Direction, Layout};
use nativeview_tables::{LayoutDirection, TestIdExt};
use nativeview_ui::{PlatformLook, Theme, ThemeProvider};
use nativeview_view::{view, ReactiveSurface};

use crate::common::press_test_id;

#[test]
fn env_bootstrap_parses_demo_aliases_theme_and_chrome() {
    let vars: HashMap<&str, &str> = HashMap::from([
        ("NV_DEMO", "camera"),
        ("NV_THEME", "light"),
        ("NV_CHROME", "minimal"),
        ("NV_PRESENTATION", "native"),
    ]);
    let st = KitchenSinkState::from_env_lookup(|k| vars.get(k).map(|v| (*v).to_owned()));
    assert_eq!(st.active_section, GallerySection::Motion);
    assert_eq!(st.theme_mode, ThemeMode::Light);
    assert_eq!(st.chrome_mode, ChromeMode::Minimal);
    assert_eq!(st.presentation, nativeview_ui::PresentationPresetKey::Native);

    let mut st = KitchenSinkState::default();
    assert_eq!(st.presentation, nativeview_ui::PresentationPresetKey::Adaptive);
    assert!(!st.apply_bootstrap_option("presentation", "sideways"), "unknown presets are ignored");
    assert!(st.apply_bootstrap_option("presentation", "custom"));
    assert!(!st.apply_bootstrap_option("presentation", "custom"), "unchanged");
    assert_eq!(st.presentation, nativeview_ui::PresentationPresetKey::Custom);

    for (slug, expected) in [
        ("overview", GallerySection::Overview),
        ("forms", GallerySection::Forms),
        ("selection", GallerySection::Selection),
        ("overlays", GallerySection::Overlays),
        ("layout", GallerySection::Layout),
        ("drag-drop", GallerySection::Layout),
        ("virtualization", GallerySection::Layout),
        ("motion", GallerySection::Motion),
        ("camera", GallerySection::Motion),
        ("vector", GallerySection::Vector),
        ("markdown", GallerySection::Markdown),
        ("style-v2", GallerySection::StyleV2),
        ("styling", GallerySection::StyleV2),
    ] {
        assert_eq!(
            GallerySection::from_id(slug),
            Some(expected),
            "expected slug '{slug}' -> {expected:?}"
        );
    }
}

#[test]
fn reduced_motion_and_rtl_wire_into_theme_and_layout_direction() {
    let mut st = KitchenSinkState::default();
    let normal_theme = st.build_theme();
    assert!(normal_theme.motion.fast_ms > 0);
    assert!(normal_theme.motion.base_ms > 0);
    assert!(normal_theme.motion.slow_ms > 0);
    assert_eq!(st.layout_direction(), LayoutDirection::Ltr);

    st.reduced_motion = true;
    st.locale = LocalePreset::ArEg;
    st.platform_look = PlatformLook::Apple;
    st.accent = AccentPreset::Cyan;
    let updated = st.build_theme();
    assert_eq!(updated.motion.fast_ms, 0);
    assert_eq!(updated.motion.base_ms, 0);
    assert_eq!(updated.motion.slow_ms, 0);
    assert_eq!(updated.look, PlatformLook::Apple);
    assert_eq!(st.layout_direction(), LayoutDirection::Rtl);
}

#[test]
fn set_props_drives_demo_theme_and_minimal_chrome_live() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    module.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(module.surface().store().get_by_test_id("ks-toolbar").is_ok());
    assert!(module.surface().store().get_by_test_id("ks-desktop-sidebar").is_ok());
    let bar_id = module.surface().store().get_by_test_id("ks-toolbar").unwrap();
    let bar_rect = headless.layout_of(bar_id).unwrap_or_default();
    assert!(
        (bar_rect.height - 44.0).abs() <= 2.0,
        "expected ~44px topbar height, got {}",
        bar_rect.height
    );

    let entries = [
        NvMapEntry::new("demo", NvValue::from_str("drag-drop")),
        NvMapEntry::new("theme", NvValue::from_str("light")),
        NvMapEntry::new("chrome", NvValue::from_str("minimal")),
    ];
    // SAFETY: `entries` stays alive for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&entries) }));
    module.commit_to(FrameId(2), &mut headless).unwrap();

    let snap = module.state_snapshot();
    assert_eq!(snap.active_section, GallerySection::Layout);
    assert_eq!(snap.theme_mode, ThemeMode::Light);
    assert_eq!(snap.chrome_mode, ChromeMode::Minimal);
    assert!(
        module.surface().store().get_by_test_id("ks-toolbar").is_err(),
        "minimal chrome must hide ks-toolbar"
    );
    assert!(
        module.surface().store().get_by_test_id("ks-desktop-sidebar").is_err(),
        "minimal chrome must hide ks-desktop-sidebar"
    );
    assert!(
        module.surface().store().get_by_test_id("section-layout").is_ok(),
        "minimal chrome must render active demo section stage"
    );

    // Restoring full chrome brings topbar and sidebar back cleanly.
    let restore = [NvMapEntry::new("chrome", NvValue::from_str("full"))];
    // SAFETY: `restore` stays alive for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&restore) }));
    module.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(module.surface().store().get_by_test_id("ks-toolbar").is_ok());
    assert!(module.surface().store().get_by_test_id("ks-desktop-sidebar").is_ok());
}

#[test]
fn sidebar_collapse_mobile_drawer_workbench_and_rtl_direction_flip() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 840.0,
            scale_factor: 1.0,
        },
    );
    app.commit_to(FrameId(1), &mut headless).unwrap();

    // Desktop sidebar toggle hides and restores ks-desktop-sidebar.
    assert!(app.surface().store().get_by_test_id("ks-desktop-sidebar").is_ok());
    press_test_id(&mut app, &mut headless, "ks-sidebar-toggle", 2);
    assert!(app.surface().store().get_by_test_id("ks-desktop-sidebar").is_err());
    press_test_id(&mut app, &mut headless, "ks-sidebar-toggle", 3);
    assert!(app.surface().store().get_by_test_id("ks-desktop-sidebar").is_ok());

    // Mobile drawer opens and closes via ks-mobile-menu-toggle.
    assert!(app.surface().store().get_by_test_id("ks-mobile-drawer").is_err());
    press_test_id(&mut app, &mut headless, "ks-mobile-menu-toggle", 4);
    assert!(app.surface().store().get_by_test_id("ks-mobile-drawer").is_ok());
    press_test_id(&mut app, &mut headless, "ks-drawer-nav-forms", 5);
    assert!(app.surface().store().get_by_test_id("ks-mobile-drawer").is_err());
    assert!(app.surface().store().get_by_test_id("section-forms").is_ok());

    // Workbench popover switches locale to ar-EG -> flips kitchen-sink-root Layout::direction to Rtl!
    let root_id = app.surface().store().get_by_test_id("kitchen-sink-root").unwrap();
    assert_eq!(app.surface().store().row::<Layout>(root_id).direction(), Direction::Ltr);

    press_test_id(&mut app, &mut headless, "ks-workbench-toggle", 6);
    assert!(app.surface().store().get_by_test_id("ks-workbench-panel").is_ok());
    press_test_id(&mut app, &mut headless, "ks-locale-ar-EG", 7);
    assert_eq!(app.surface().store().row::<Layout>(root_id).direction(), Direction::Rtl);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("RTL"));

    // Platform look & accent switches work cleanly inside Workbench.
    press_test_id(&mut app, &mut headless, "ks-look-apple", 8);
    press_test_id(&mut app, &mut headless, "ks-accent-violet", 9);
    press_test_id(&mut app, &mut headless, "ks-workbench-dismiss", 10);
    assert!(app.surface().store().get_by_test_id("ks-workbench-panel").is_err());
}

#[test]
fn demo_stage_and_section_header_render_cleanly() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        view! {
            ThemeProvider(theme: Theme::DARK) {
                Node {
                    SectionHeader(
                        title: "Buttons",
                        subtitle: "Primary, secondary, and ghost action triggers.",
                    )
                    DemoStage(
                        test_id: "stage-buttons",
                        title: "Interactive Variants",
                        description: "Single hairline container without nested cards.",
                    ) {
                        Text("Stage Content")
                    }
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("stage-buttons").is_ok());
    let tree = headless.render_ascii_tree(surface.store());
    assert!(tree.contains("Buttons"));
    assert!(tree.contains("Interactive Variants"));
    assert!(tree.contains("Stage Content"));
}

#[test]
fn style_v2_showcase_renders_all_five_pillars_and_handles_interactions() {
    let mut app = create_surface(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    headless.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1280.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    app.commit_to(FrameId(1), &mut headless).unwrap();

    // Navigate to Style IR v2 section via sidebar nav item.
    press_test_id(&mut app, &mut headless, "ks-nav-style-v2", 2);
    let store = app.surface().store();
    for tid in [
        "section-style-v2",
        "ks-style-v2-selectors",
        "ks-style-v2-theming",
        "ks-style-v2-layout-grid",
        "ks-style-v2-borders-rings",
        "ks-style-v2-paint-effects",
        "ks-style-v2-subgrid-row",
        "ks-style-v2-conic-wheel",
        "ks-style-v2-blend-multiply",
        "ks-style-v2-mask-luminance",
    ] {
        assert!(store.get_by_test_id(tid).is_ok(), "missing showcase node `{tid}`");
    }

    // Exercise interactive controls across Pillars 1, 3, and 5a.
    press_test_id(&mut app, &mut headless, "ks-style-v2-peer-chk", 3);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("has-[:checked] active"));

    press_test_id(&mut app, &mut headless, "ks-style-v2-data-attr-node", 4);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("data-[state=open]"));

    press_test_id(&mut app, &mut headless, "ks-style-v2-const-toggle", 5);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("ConstPacked: Prominent"));

    press_test_id(&mut app, &mut headless, "ks-style-v2-skin-editorial", 6);
    press_test_id(&mut app, &mut headless, "ks-style-v2-pol-hc-dark", 7);
    press_test_id(&mut app, &mut headless, "ks-style-v2-brand-cyan", 8);
    let theme_tree = headless.render_ascii_tree(app.surface().store());
    assert!(theme_tree.contains("Editorial · HighContrastDark · Cyan"));

    press_test_id(&mut app, &mut headless, "ks-style-v2-divide-toggle", 9);
    assert!(headless.render_ascii_tree(app.surface().store()).contains("Show 1st Item"));
}
