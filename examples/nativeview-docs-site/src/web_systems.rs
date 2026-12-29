//! Minimal Frame-0 shell `WebTableRegistry` registration (browser `wasm32`) vs full SSR
//! registration (native SSG), plus the realized-table key table keeping lazy split chunks
//! hydration-identical to SSR on Frame 0.

#[cfg(target_arch = "wasm32")]
use nativeview_abi::Key64;
use nativeview_backend_web::WebTableRegistry;

/// `TableKey`s of web table systems that are registered lazily inside split chunk `setup: |cx|`
/// hooks on `wasm32`. Declaring them in the initial `NV_EVENT_WINDOW_HOST_ENVIRONMENT` batch lets
/// adaptive controls mount their native DOM leaves on Frame 0 (matching SSR with 0 mismatches)
/// while linking zero `*-web` crate code into the Primary WASM binary.
#[cfg(target_arch = "wasm32")]
pub const LAZY_REALIZED_TABLE_KEYS: &[u64] = &[
    Key64::of("nv.checkbox").0,
    Key64::of("nv.slider").0,
    Key64::of("nv.progress").0,
    Key64::of("nv.gauge").0,
    Key64::of("nv.date_picker").0,
    Key64::of("nv.time_picker").0,
    Key64::of("nv.stepper").0,
    Key64::of("nv.color_picker").0,
    Key64::of("nv.context_menu").0,
    Key64::of("nv.chart").0,
    Key64::of("nv.canvas").0,
    Key64::of("nv.camera.preview").0,
    Key64::of("nv.gesture").0,
    Key64::of("nv.date_text").0,
    Key64::of("nv.web_view").0,
    Key64::of("nv.web_element").0,
    Key64::of("nv.native_component").0,
    Key64::of("nv.widget.style").0,
    Key64::of("nv.widget.action").0,
    Key64::of("nv.haptic").0,
];

/// Minimal Frame-0 `WebTableRegistry` plugins needed by `DocsShell`, articles, and API pages.
///
/// Capability-specific web systems (`charts`, `gauge`, `progress`, `slider`, `checkbox`,
/// `date-picker`, `time-picker`, `stepper`, `color-picker`, `context-menu`, `canvas`, `camera`,
/// `gestures`, `date-text`, `webview`, `web-element`, `haptics`) register lazily inside their
/// split chunks' `setup: |cx|` hooks.
pub fn register_shell_web_systems(registry: &mut WebTableRegistry) {
    register_shell_web_systems_with_island(registry, nativeview_island_web::IslandWebSystem::new());
}

pub fn register_shell_web_systems_with_island(
    registry: &mut WebTableRegistry,
    island: nativeview_island_web::IslandWebSystem,
) {
    nativeview_adaptive_paint_web::register(registry);
    nativeview_paint_effects_web::register_paint_effects_web(registry);
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    nativeview_button_web::register(registry);
    nativeview_toggle_web::register(registry);
    nativeview_select_web::register(registry);
    nativeview_segmented_control_web::register(registry);
    registry
        .register(nativeview_image_web::ImageWebSystem::new())
        .register(nativeview_motion_web::MotionWebSystem::new())
        .register(nativeview_svg_web::SvgWebSystem)
        .register(nativeview_text_input_web::TextInputWebSystem::new());
    nativeview_island_web::register_island_systems(registry, island);
}

/// Full docs-site `WebTableRegistry` registration used by native SSR/SSG builders and tests.
#[cfg(not(target_arch = "wasm32"))]
pub fn register_web_systems(registry: &mut WebTableRegistry) {
    register_web_systems_with_island(registry, nativeview_island_web::IslandWebSystem::new());
}

/// Same as [`register_web_systems`], with a custom [`nativeview_island_web::IslandWebSystem`] (e.g.
/// `with_frame0(...)` during static SSG builds).
#[cfg(not(target_arch = "wasm32"))]
pub fn register_web_systems_with_island(
    registry: &mut WebTableRegistry,
    island: nativeview_island_web::IslandWebSystem,
) {
    register_shell_web_systems_with_island(registry, island);
    nativeview_checkbox_web::register(registry);
    nativeview_slider_web::register(registry);
    nativeview_progress_web::register(registry);
    nativeview_date_picker_web::register(registry);
    nativeview_time_picker_web::register(registry);
    nativeview_stepper_web::register(registry);
    nativeview_color_picker_web::register(registry);
    nativeview_context_menu_web::register(registry);
    nativeview_video_web::register_video_web_tables(registry);
    nativeview_native_component_web::register(
        registry,
        nativeview_native_component_web::NativeComponentWebSystem::new().with_element(
            crate::playgrounds::modules::platform::RATING_CARD_NAME,
            crate::playgrounds::modules::platform::RATING_CARD_TAG,
        ),
    );
    nativeview_widgets_web::WidgetWebSystem::register_in(registry);
    registry
        .register(nativeview_camera_web::CameraWebSystem::new())
        .register(nativeview_canvas_web::CanvasWebSystem::new())
        .register(nativeview_charts_web::ChartWebSystem)
        .register(nativeview_date_text_web::DateTextWebSystem::new())
        .register(nativeview_webview_web::WebViewWebSystem::new())
        .register(nativeview_web_element_web::WebElementWebSystem)
        .register(nativeview_gauge_web::GaugeWebSystem)
        .register(nativeview_glass_web::GlassWebSystem::new())
        .register(nativeview_haptics_web::HapticWebSystem::new())
        .register(nativeview_lottie_web::LottieWebSystem::new())
        .register(nativeview_particles_web::ParticlesWebSystem::new())
        .register(nativeview_shader_web::ShaderWebSystem::new())
        .register(nativeview_gestures_web::WebGestureSystem::new());
}

/// Builds the browser `NV_EVENT_WINDOW_HOST_ENVIRONMENT` batch combining eagerly registered shell
/// tables with [`LAZY_REALIZED_TABLE_KEYS`].
#[cfg(target_arch = "wasm32")]
pub fn docs_host_environment_batch(backend: &nativeview_backend_web::WebBackend) -> Vec<u8> {
    let mut keys: Vec<u64> = backend
        .table_registry()
        .order_slots()
        .iter()
        .filter_map(|&slot| nativeview_store::try_desc(slot))
        .map(|d| d.key.0)
        .collect();
    for &key in LAZY_REALIZED_TABLE_KEYS {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    nativeview_abi::host_environment_batch(nativeview_abi::NV_HOST_TOOLKIT_WEB_DOM, &keys)
}
