//! Kitchen Sink v2 Slice 1 integration tests:
//! - `NV_DEMO` / `NV_THEME` / `NV_CHROME` / `NV_PRESENTATION` env bootstrap & demo aliases (`camera`, `drag-drop`, `virtualization`)
//! - `set_props` (`demo`, `section`, `theme`, `chrome`) live state updates & `ChromeMode::Minimal`
//! - `reduced_motion` wiring into `Theme.motion`
//! - `locale` (`ar-EG` / `en-US`) wiring into `LayoutDirection::Rtl` / `Ltr` on `kitchen-sink-root`
//! - 44 px topbar, collapsible desktop sidebar (`ks-sidebar-toggle`), mobile drawer (`ks-mobile-drawer`),
//!   Workbench popover (`PlatformLook` & `AccentPreset`), and `DemoStage`.

use std::collections::HashMap;

use nativeview_abi::{
    EventBatchBuf, FrameId, NvHostEventBatchBuilder, NvMapEntry, NvPropsRef, NvValue, SurfaceId,
    TimestampUs, NV_EVENT_WINDOW_SAFE_AREA_INSETS, SERVICE_WINDOW,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{NvApp, StoreBackend, Viewport};
use nativeview_example_kitchen_sink_app::{
    create_surface, AccentPreset, ChromeMode, DemoStage, GallerySection, KitchenSinkModule,
    KitchenSinkState, LocalePreset, SectionHeader, ThemeMode,
};
use nativeview_tables::tables::{Direction, Layout, Overflow, Scroll, Visual};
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

fn set_viewport_and_safe_area(
    module: &mut KitchenSinkModule,
    headless: &mut HeadlessBackend,
    width: f32,
    height: f32,
    scale_factor: f32,
    safe: (f32, f32, f32, f32),
) {
    headless.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor });
    let mut vp_batch = EventBatchBuf::new();
    vp_batch.push_viewport(SurfaceId::ROOT, TimestampUs(0), width, height);
    let _ = module.dispatch_events(vp_batch.as_validated());
    let (top, right, bottom, left) = safe;
    let mut payload = [0u8; 16];
    payload[0..4].copy_from_slice(&top.to_le_bytes());
    payload[4..8].copy_from_slice(&right.to_le_bytes());
    payload[8..12].copy_from_slice(&bottom.to_le_bytes());
    payload[12..16].copy_from_slice(&left.to_le_bytes());
    let mut batch = NvHostEventBatchBuilder::new();
    batch
        .push_push(SERVICE_WINDOW, NV_EVENT_WINDOW_SAFE_AREA_INSETS, &payload)
        .expect("push safe area");
    assert!(module.dispatch_host_events(batch.as_bytes()));
}

#[test]
fn ios_safe_area_pins_chrome_and_avoids_cutouts_across_orientations_and_desktop() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();

    // 1. iPhone 18 Pro Portrait (402x874, safe=(62, 0, 34, 0)):
    //    Top bar clears Dynamic Island/status bar; root never scrolls; ks-main-scroll pins below nav.
    set_viewport_and_safe_area(&mut module, &mut headless, 402.0, 874.0, 3.0, (62.0, 0.0, 34.0, 0.0));
    module.commit_to(FrameId(1), &mut headless).unwrap();

    let store = module.surface().store();
    let root_id = store.get_by_test_id("kitchen-sink-root").unwrap();
    let bar_id = store.get_by_test_id("ks-toolbar").unwrap();
    let title_id = store.get_by_test_id("ks-brand-title").unwrap();
    let nav_id = store.get_by_test_id("ks-mobile-nav").unwrap();
    let scroll_id = store.get_by_test_id("ks-main-scroll").unwrap();

    assert!(
        store.try_row::<Scroll>(root_id).is_none(),
        "kitchen-sink-root must not be a Scroll container so topbar never scrolls into status bar"
    );
    assert_eq!(store.row::<Visual>(root_id).overflow_y(), Overflow::Hidden);
    assert_eq!(store.row::<Visual>(scroll_id).overflow_y(), Overflow::Auto);

    let bar_r = headless.layout_of(bar_id).unwrap();
    let title_r = headless.layout_of(title_id).unwrap();
    let nav_r = headless.layout_of(nav_id).unwrap();
    let scroll_r = headless.layout_of(scroll_id).unwrap();
    assert!((bar_r.y - 0.0).abs() <= 0.5, "toolbar paints edge-to-edge from y=0, got {bar_r:?}");
    assert!(bar_r.height >= 106.0 - 0.5, "toolbar height must include 44pt + 62pt top safe area, got {bar_r:?}");
    assert!(title_r.y >= 62.0, "brand title must sit strictly below 62pt top safe area, got {title_r:?}");
    assert!(nav_r.y >= bar_r.y + bar_r.height - 0.5, "mobile nav must sit below toolbar (bar={bar_r:?}, nav={nav_r:?})");
    assert!(scroll_r.y >= nav_r.y + nav_r.height - 0.5, "main scroll must start below pinned mobile nav (nav={nav_r:?}, scroll={scroll_r:?})");
    assert!((scroll_r.y + scroll_r.height - 874.0).abs() <= 1.5, "main scroll must extend edge-to-edge to bottom of viewport (scroll={scroll_r:?})");

    // 2. iPhone 18 Pro Landscape (874x402, safe=(0, 62, 21, 62)):
    //    Toolbar collapses back to 44pt height; mobile nav stays single-row; leading & trailing clear 62pt.
    set_viewport_and_safe_area(&mut module, &mut headless, 874.0, 402.0, 3.0, (0.0, 62.0, 21.0, 62.0));
    module.commit_to(FrameId(2), &mut headless).unwrap();

    let store = module.surface().store();
    let bar_r = headless.layout_of(bar_id).unwrap();
    let menu_btn_r = headless.layout_of(store.get_by_test_id("ks-mobile-menu-toggle").unwrap()).unwrap();
    let wb_btn_r = headless.layout_of(store.get_by_test_id("ks-workbench-toggle").unwrap()).unwrap();
    let nav_r = headless.layout_of(nav_id).unwrap();
    let overview_tab_r = headless.layout_of(store.get_by_test_id("ks-mobile-tab-overview").unwrap()).unwrap();
    assert!((bar_r.height - 44.0).abs() <= 2.0, "landscape toolbar must have zero wasted top gap, got {bar_r:?}");
    assert!(menu_btn_r.x >= 62.0, "landscape toolbar leading button must clear 62pt left cutout, got {menu_btn_r:?}");
    assert!(wb_btn_r.x + wb_btn_r.width <= 874.0 - 62.0 + 0.5, "landscape toolbar trailing Workbench trigger must clear 62pt right cutout, got {wb_btn_r:?}");
    assert!(overview_tab_r.x >= 62.0, "landscape mobile nav Overview tab must clear 62pt left cutout, got {overview_tab_r:?}");
    assert!(nav_r.height <= 44.0, "landscape mobile nav must stay a single compact horizontal row, got {nav_r:?}");
    assert!(store.try_row::<Scroll>(nav_id).is_some(), "ks-mobile-nav must be a horizontal Scroll container");

    // 3. Minimal chrome in portrait protects the top 62pt safe area above the scroll container.
    set_viewport_and_safe_area(&mut module, &mut headless, 402.0, 874.0, 3.0, (62.0, 0.0, 34.0, 0.0));
    let min_props = [NvMapEntry::new("chrome", NvValue::from_str("minimal"))];
    // SAFETY: `min_props` stays alive for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&min_props) }));
    module.commit_to(FrameId(3), &mut headless).unwrap();
    let min_scroll_r = headless.layout_of(scroll_id).unwrap();
    assert!(min_scroll_r.y >= 62.0 - 0.5, "minimal chrome scroll area must start below 62pt top safe area, got {min_scroll_r:?}");

    // 4. Desktop / Web (1280x840, safe=ZERO): zero extra top gap, 44pt toolbar, 248pt sidebar.
    let full_props = [NvMapEntry::new("chrome", NvValue::from_str("full"))];
    // SAFETY: `full_props` stays alive for the synchronous `set_props` call.
    assert!(module.set_props(unsafe { NvPropsRef::from_slice(&full_props) }));
    set_viewport_and_safe_area(&mut module, &mut headless, 1280.0, 840.0, 1.0, (0.0, 0.0, 0.0, 0.0));
    module.commit_to(FrameId(4), &mut headless).unwrap();

    let store = module.surface().store();
    let bar_r = headless.layout_of(store.get_by_test_id("ks-toolbar").unwrap()).unwrap();
    let sidebar_r = headless.layout_of(store.get_by_test_id("ks-desktop-sidebar").unwrap()).unwrap();
    assert!((bar_r.height - 44.0).abs() <= 2.0, "desktop toolbar must stay 44px with zero extra top gap, got {bar_r:?}");
    assert!((sidebar_r.width - 248.0).abs() <= 2.0, "desktop sidebar must stay 248px with zero safe-area insets, got {sidebar_r:?}");
}

fn press_module_test_id(
    module: &mut KitchenSinkModule,
    backend: &mut HeadlessBackend,
    test_id: &str,
    frame_id: u64,
) {
    let id = module
        .surface()
        .store()
        .get_by_test_id(test_id)
        .unwrap_or_else(|e| panic!("missing test_id '{test_id}': {e:?}"));
    let rect = backend.layout_of(id).unwrap_or_default();
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, id, TimestampUs(frame_id * 16_000), rect.x + 2.0, rect.y + 2.0);
    assert!(module.dispatch_events(batch.as_validated()), "expected press on '{test_id}' to be handled");
    module.commit_to(FrameId(frame_id), backend).expect("commit module press frame");
}

#[test]
fn ios_pro_max_landscape_desktop_sidebar_and_main_safe_area_ltr_and_rtl() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();
    set_viewport_and_safe_area(&mut module, &mut headless, 956.0, 440.0, 3.0, (0.0, 62.0, 21.0, 62.0));
    module.commit_to(FrameId(1), &mut headless).unwrap();

    // LTR: sidebar on leading (left) side clears left 62pt cutout; toolbar & main clear right 62pt.
    let store = module.surface().store();
    let sidebar_r = headless.layout_of(store.get_by_test_id("ks-desktop-sidebar").unwrap()).unwrap();
    let nav_overview_r = headless.layout_of(store.get_by_test_id("ks-nav-overview").unwrap()).unwrap();
    let wb_btn_r = headless.layout_of(store.get_by_test_id("ks-workbench-toggle").unwrap()).unwrap();
    let sec_r = headless.layout_of(store.get_by_test_id("section-overview").unwrap()).unwrap();
    assert!(sidebar_r.x <= 0.5 && sidebar_r.width >= 248.0 + 62.0 - 1.0, "LTR Pro Max sidebar: {sidebar_r:?}");
    assert!(nav_overview_r.x >= 62.0, "LTR Pro Max sidebar nav must clear left 62pt: {nav_overview_r:?}");
    assert!(wb_btn_r.x + wb_btn_r.width <= 956.0 - 62.0 + 0.5, "LTR Pro Max toolbar trailing: {wb_btn_r:?}");
    assert!(sec_r.x + sec_r.width <= 956.0 - 62.0 + 1.0, "LTR Pro Max gallery content trailing: {sec_r:?}");

    // Switch to RTL (ar-EG): sidebar flips to right edge and clears right 62pt; content clears left 62pt.
    press_module_test_id(&mut module, &mut headless, "ks-workbench-toggle", 2);
    press_module_test_id(&mut module, &mut headless, "ks-locale-ar-EG", 3);
    press_module_test_id(&mut module, &mut headless, "ks-workbench-dismiss", 4);

    let store = module.surface().store();
    let root_id = store.get_by_test_id("kitchen-sink-root").unwrap();
    assert_eq!(store.row::<Layout>(root_id).direction(), Direction::Rtl);
    let sidebar_r = headless.layout_of(store.get_by_test_id("ks-desktop-sidebar").unwrap()).unwrap();
    let nav_overview_r = headless.layout_of(store.get_by_test_id("ks-nav-overview").unwrap()).unwrap();
    let sec_r = headless.layout_of(store.get_by_test_id("section-overview").unwrap()).unwrap();
    assert!(sidebar_r.x + sidebar_r.width >= 956.0 - 1.0 && sidebar_r.width >= 248.0 + 62.0 - 1.0, "RTL Pro Max sidebar: {sidebar_r:?}");
    assert!(nav_overview_r.x + nav_overview_r.width <= 956.0 - 62.0 + 1.0, "RTL Pro Max sidebar nav trailing: {nav_overview_r:?}");
    assert!(sec_r.x >= 62.0 - 0.5, "RTL Pro Max gallery content leading: {sec_r:?}");
}

#[test]
fn ios_dynamic_type_200_and_workbench_panel_clear_safe_areas_in_portrait_and_landscape() {
    let mut module = KitchenSinkModule::create(SurfaceId::ROOT);
    let mut headless = HeadlessBackend::new();

    // Start in iPhone 18 Pro Landscape (874x402, safe=(0, 62, 21, 62)) at 1.0x.
    set_viewport_and_safe_area(&mut module, &mut headless, 874.0, 402.0, 3.0, (0.0, 62.0, 21.0, 62.0));
    module.commit_to(FrameId(1), &mut headless).unwrap();

    // Open Workbench at 1.0x: verify bottom & horizontal safe-area clearance.
    press_module_test_id(&mut module, &mut headless, "ks-workbench-toggle", 2);
    let panel_1x = headless
        .layout_of(module.surface().store().get_by_test_id("ks-workbench-panel").unwrap())
        .unwrap();
    assert!(
        panel_1x.x >= 62.0 - 0.5 && panel_1x.x + panel_1x.width <= 874.0 - 62.0 + 0.5,
        "landscape 1.0x workbench panel must stay within horizontal safe area, got {panel_1x:?}"
    );
    assert!(
        panel_1x.y + panel_1x.height <= 402.0 - 21.0 + 1.0,
        "landscape 1.0x workbench panel must clear 21pt home indicator, got {panel_1x:?}"
    );

    // Switch to 200% Dynamic Type while Workbench is open: panel still clears cutouts & home indicator.
    press_module_test_id(&mut module, &mut headless, "ks-text-scale-200", 3);
    let panel_2x = headless
        .layout_of(module.surface().store().get_by_test_id("ks-workbench-panel").unwrap())
        .unwrap();
    assert!(
        panel_2x.x >= 62.0 - 0.5 && panel_2x.x + panel_2x.width <= 874.0 - 62.0 + 0.5,
        "landscape 2.0x workbench panel must stay within horizontal safe area, got {panel_2x:?}"
    );
    assert!(
        panel_2x.y + panel_2x.height <= 402.0 - 21.0 + 1.0,
        "landscape 2.0x workbench panel must clear 21pt home indicator, got {panel_2x:?}"
    );

    // Dismiss Workbench and verify 200% Dynamic Type in landscape keeps ks-mobile-nav single-row
    // and leaves generous vertical height for ks-main-scroll.
    press_module_test_id(&mut module, &mut headless, "ks-workbench-dismiss", 4);
    let store = module.surface().store();
    let nav_land_2x = headless.layout_of(store.get_by_test_id("ks-mobile-nav").unwrap()).unwrap();
    let scroll_land_2x = headless.layout_of(store.get_by_test_id("ks-main-scroll").unwrap()).unwrap();
    assert!(nav_land_2x.height <= 64.0, "landscape 200% mobile nav must stay single-row, got {nav_land_2x:?}");
    assert!(scroll_land_2x.height >= 240.0, "landscape 200% ks-main-scroll must not be starved, got {scroll_land_2x:?}");

    // Rotate to Portrait (402x874, safe=(62, 0, 34, 0)) at 200% Dynamic Type.
    set_viewport_and_safe_area(&mut module, &mut headless, 402.0, 874.0, 3.0, (62.0, 0.0, 34.0, 0.0));
    module.commit_to(FrameId(5), &mut headless).unwrap();

    let store = module.surface().store();
    let title_port_2x = headless.layout_of(store.get_by_test_id("ks-brand-title").unwrap()).unwrap();
    let nav_port_2x = headless.layout_of(store.get_by_test_id("ks-mobile-nav").unwrap()).unwrap();
    let scroll_port_2x = headless.layout_of(store.get_by_test_id("ks-main-scroll").unwrap()).unwrap();
    assert!(title_port_2x.y >= 62.0, "portrait 200% brand title must clear 62pt top safe area, got {title_port_2x:?}");
    assert!(nav_port_2x.height <= 64.0, "portrait 200% mobile nav must stay single-row, got {nav_port_2x:?}");
    assert!(scroll_port_2x.height >= 640.0, "portrait 200% ks-main-scroll must retain ample height, got {scroll_port_2x:?}");
}
