//! Model reset and platform manifest / MV3 CSP parity tests for `nativeview-example-app-scene-demo`.

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use nativeview_app_scene::{AppPresence, AppSceneCapabilities, DisplayInfo, FlyoutChrome};
use nativeview_app_scene_demo::MonitorMetrics;

#[test]
fn reset_user_settings_preserves_runtime_metadata() {
    let caps = AppSceneCapabilities {
        supports_multi_surface: true,
        supports_accessory_mode: true,
        supports_anchored_flyout: true,
        supports_status_item_anchor: true,
        supports_global_positioning: true,
        supports_sheet: true,
        supports_pip: true,
        supports_backdrop_material: true,
        supports_app_badge: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    };
    let display = DisplayInfo {
        display_id: 1,
        bounds_x: 0.0,
        bounds_y: 0.0,
        bounds_width: 1440.0,
        bounds_height: 900.0,
        work_x: 0.0,
        work_y: 25.0,
        work_width: 1440.0,
        work_height: 875.0,
        scale_factor: 2.0,
        is_primary: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    };
    let mut st = MonitorMetrics {
        cpu_pct: 95,
        memory_mb: 2048,
        paused: true,
        show_cpu_in_menubar: false,
        alert_badge: true,
        presence: AppPresence::Accessory,
        flyout_chrome: FlyoutChrome::AttachedPopover,
        veto_settings_close: true,
        vetoed_close_count: 3,
        controller_mounted: true,
        tray_installed: true,
        tray_available: true,
        settings_surface_id: Some(7),
        settings_surface_mounted: true,
        capabilities: Some(caps),
        displays: vec![display],
    };

    st.reset_user_settings();

    // User preferences reset to defaults.
    assert_eq!(st.cpu_pct, 24);
    assert_eq!(st.memory_mb, 512);
    assert!(!st.paused);
    assert!(st.show_cpu_in_menubar);
    assert!(!st.alert_badge);
    assert_eq!(st.presence, AppPresence::Adaptive);
    assert_eq!(st.flyout_chrome, FlyoutChrome::FloatingPanel);
    assert!(!st.veto_settings_close);
    assert_eq!(st.vetoed_close_count, 0);

    // Live runtime metadata is preserved intact.
    assert!(st.controller_mounted);
    assert!(st.tray_installed);
    assert!(st.tray_available);
    assert_eq!(st.settings_surface_id, Some(7));
    assert!(st.settings_surface_mounted);
    assert_eq!(st.capabilities, Some(caps));
    assert_eq!(st.displays, vec![display]);
}

#[test]
fn nv_toml_matches_real_platform_manifests_and_mv3_csp() {
    let example_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let raw = std::fs::read_to_string(example_dir.join("nativeview.toml"))
        .expect("demo nativeview.toml must exist");
    let doc: toml::Value = toml::from_str(&raw).expect("demo nativeview.toml must parse as TOML");
    let app = doc
        .get("app")
        .and_then(toml::Value::as_table)
        .expect("demo nativeview.toml must define [app]");
    assert_eq!(
        app.get("name").and_then(toml::Value::as_str),
        Some("NV App Scene Demo")
    );
    assert_eq!(
        app.get("id").and_then(toml::Value::as_str),
        Some("io.github.nativeview.appscene.demo")
    );
    assert_eq!(
        app.get("executable").and_then(toml::Value::as_str),
        Some("NvAppSceneDemo")
    );
    assert_eq!(
        app.get("presence").and_then(toml::Value::as_str),
        Some("adaptive")
    );
    assert_eq!(
        app.get("multi_scene").and_then(toml::Value::as_bool),
        Some(true)
    );
    assert_eq!(app.get("pip").and_then(toml::Value::as_bool), Some(true));

    let ext = doc
        .get("web")
        .and_then(|v| v.get("extension"))
        .and_then(toml::Value::as_table)
        .expect("demo nativeview.toml must define [web.extension]");
    assert_eq!(
        ext.get("name").and_then(toml::Value::as_str),
        Some("NV App Scene Demo")
    );
    assert_eq!(
        ext.get("popup").and_then(toml::Value::as_str),
        Some("popup.html")
    );
    assert_eq!(
        ext.get("service_worker").and_then(toml::Value::as_str),
        Some("background.js")
    );
    assert_eq!(
        ext.get("assets")
            .and_then(toml::Value::as_array)
            .map(|arr| arr
                .iter()
                .filter_map(toml::Value::as_str)
                .collect::<Vec<_>>()),
        Some(vec!["popup.js"])
    );

    // Android target defaults to Jetpack Compose shell (`nv build -t android` emits
    // resizeableActivity + supportsPictureInPicture from `[app].multi_scene` and `[app].pip`).
    assert_eq!(
        app.get("shell")
            .and_then(|s| s.get("android"))
            .and_then(toml::Value::as_str),
        Some("compose")
    );

    // Web MV3 extension files: popup.html must have zero inline script body (external popup.js).
    let popup_html = std::fs::read_to_string(example_dir.join("web/popup.html"))
        .expect("web/popup.html must exist");
    assert!(popup_html.contains("src=\"./popup.js\""));
    assert!(
        !popup_html.contains("import init"),
        "MV3 popup.html must not contain inline module JS"
    );
    assert!(example_dir.join("web/popup.js").is_file());
    assert!(example_dir.join("web/background.js").is_file());
    assert!(example_dir.join("web/index.html").is_file());
}
