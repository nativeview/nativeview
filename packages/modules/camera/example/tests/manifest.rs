//! Lifetime guard and platform manifest parity tests for `nativeview-example-camera-demo`.

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[test]
fn lifetime_session_guard_rejects_stale_callbacks_after_stop_or_epoch_bump() {
    let life = nativeview_camera_demo::state::CameraLifetime::new();
    life.set_active_session(7);
    let epoch = life.epoch.load(Ordering::Acquire);
    assert!(life.is_session_current(epoch, 7));
    assert!(!life.is_session_current(epoch, 8));

    // Simulating Stop Camera bumping epoch and clearing session_id invalidates stale Switch callbacks.
    life.epoch.fetch_add(1, Ordering::AcqRel);
    life.set_active_session(0);
    assert!(!life.is_session_current(epoch, 7));
}

#[test]
fn nv_toml_and_ios_manifests_declare_camera_and_microphone_usage_descriptions() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    let raw = std::fs::read_to_string(root.join("nativeview.toml"))
        .expect("camera nativeview.toml must be readable");
    let doc: toml::Value = toml::from_str(&raw).expect("camera nativeview.toml must parse as TOML");
    let app = doc
        .get("app")
        .and_then(toml::Value::as_table)
        .expect("camera nativeview.toml must define [app]");
    assert_eq!(
        app.get("id").and_then(toml::Value::as_str),
        Some("io.github.nativeview.camera.demo")
    );
    assert_eq!(
        app.get("executable").and_then(toml::Value::as_str),
        Some("NvCameraDemo")
    );
    assert_eq!(
        app.get("width").and_then(toml::Value::as_integer),
        Some(920)
    );
    assert_eq!(
        app.get("height").and_then(toml::Value::as_integer),
        Some(860)
    );
    assert_eq!(
        app.get("shell")
            .and_then(|s| s.get("linux"))
            .and_then(toml::Value::as_str),
        Some("skia")
    );
    assert_eq!(
        app.get("shell")
            .and_then(|s| s.get("android"))
            .and_then(toml::Value::as_str),
        Some("compose")
    );
    let android_perms = doc
        .get("android")
        .and_then(|a| a.get("permissions"))
        .and_then(toml::Value::as_array)
        .expect("camera nativeview.toml must define [android].permissions");
    assert!(
        android_perms
            .iter()
            .any(|p| p.as_str() == Some("android.permission.CAMERA"))
    );

    let usage = doc
        .get("apple")
        .and_then(|a| a.get("usage_descriptions"))
        .and_then(toml::Value::as_table)
        .expect("camera nativeview.toml must define [apple.usage_descriptions]");
    assert!(usage.contains_key("NSCameraUsageDescription"));
    assert!(usage.contains_key("NSMicrophoneUsageDescription"));

    let entitlements = doc
        .get("apple")
        .and_then(|a| a.get("entitlements"))
        .and_then(toml::Value::as_table)
        .expect("camera nativeview.toml must define [apple.entitlements]");
    assert_eq!(
        entitlements
            .get("com.apple.security.device.camera")
            .and_then(toml::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        entitlements
            .get("com.apple.security.device.audio-input")
            .and_then(toml::Value::as_bool),
        Some(true)
    );
    assert!(root.join("web/index.html").is_file());
}
