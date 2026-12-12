//! Integration tests for [`CompanionController`]: state machine transitions, manifest + `.wasm`
//! loading over local loopback HTTP, live Dev Sheet telemetry & logs, trap recovery, binary
//! persistence across restarts, origin permissions / `clear_origin_data`, and QR barcode haptics.

mod common;

use std::fs;

use nativeview_abi::SurfaceId;
use nativeview_companion::{
    handle_scanned_barcode, CompanionCommand, CompanionConfig, CompanionController, CompanionMode,
    CompanionUri,
};
use nativeview_engine::Viewport;
use nativeview_guest_wasm::{
    Capability, GuestLogLevel, GuestTrapKind, OriginId, PermissionDecision, TrustTier,
};
use nativeview_haptics::{MemoryHaptics, NotificationHaptic, RecordedHaptic};
use nv_runtime::SurfaceRuntime;

use common::{build_test_guest_wasm, LocalManifestServer};

fn make_surface(id: u32) -> SurfaceRuntime {
    SurfaceRuntime::new(
        SurfaceId::new(id, 0),
        Viewport {
            width: 420.0,
            height: 840.0,
            scale_factor: 2.0,
        },
    )
}

#[test]
fn lifecycle_launcher_to_wasm_guest_dev_sheet_reload_and_home() {
    let controller = CompanionController::in_memory();
    let mut primary = make_surface(1);
    let mut dev_sheet = make_surface(2);

    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    controller
        .attach_dev_sheet(Some(dev_sheet.weak_ref()))
        .expect("attach dev sheet");

    assert!(!controller.is_guest_active());
    assert!(matches!(controller.mode(), CompanionMode::Launcher));

    let wasm = build_test_guest_wasm("guest booted cleanly", false);
    controller
        .open_wasm_bytes(
            "https://nativeview.org/docs/modules/camera",
            "Native View Docs",
            TrustTier::VerifiedOfficial,
            &wasm,
        )
        .expect("load wasm guest");

    assert!(controller.is_guest_active());
    let g = match controller.mode() {
        CompanionMode::WasmGuest(g) => Some(g),
        _ => None,
    }
    .expect("expected WasmGuest mode");
    assert_eq!(g.canonical_origin, "https://nativeview.org");
    assert_eq!(g.route, "/docs/modules/camera");
    assert_eq!(g.app_name, "Native View Docs");
    assert_eq!(g.trust_tier, TrustTier::VerifiedOfficial);

    // Tick primary so guest renders and updates telemetry.
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("primary tick");
    let _ = dev_sheet.tick_ex(1.0 / 60.0, 16).expect("dev sheet tick");

    let snap = controller.dev_sheet_snapshot();
    assert!(snap.memory_bytes >= 65_536, "expected >= 1 WASM memory page");
    assert!(snap.deep_link.starts_with("nv://open?url=https%3A%2F%2Fnativeview.org"));
    assert_eq!(snap.console_logs.len(), 1);
    assert_eq!(snap.console_logs[0].level, GuestLogLevel::Info);
    assert_eq!(snap.console_logs[0].message, "guest booted cleanly");

    // Reload keeps guest active and boots a fresh VM instance.
    controller.reload().expect("reload guest");
    assert!(controller.is_guest_active());
    let snap_after_reload = controller.dev_sheet_snapshot();
    assert_eq!(snap_after_reload.console_logs.len(), 1);

    // Return home via nv://home canonical URI.
    controller.open_url("nv://home").expect("nv://home");
    assert!(!controller.is_guest_active());
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
}

#[test]
fn guest_trap_transitions_to_host_owned_error_recovery() {
    let controller = CompanionController::in_memory();
    let mut primary = make_surface(1);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");

    let trapping_wasm = build_test_guest_wasm("about to trap", true);
    controller
        .open_wasm_bytes(
            "https://example.org/broken",
            "Trapping Guest",
            TrustTier::ThirdPartyHttps,
            &trapping_wasm,
        )
        .expect("instantiate trapping guest");

    // Tick triggers `nv_guest_render`, which executes `unreachable`.
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("tick trapping guest");

    assert!(controller.sync_trap_state(), "expected trap to be detected");
    assert!(!controller.is_guest_active());
    let info = match controller.mode() {
        CompanionMode::ErrorRecovery(info) => Some(info),
        _ => None,
    }
    .expect("expected ErrorRecovery mode");
    assert!(info.can_reload);
    assert_eq!(info.target_url.as_deref(), Some("https://example.org/broken"));
    let trap = info.trap.expect("trap state");
    assert_eq!(trap.kind, GuestTrapKind::WasmTrap);
    assert_eq!(trap.operation, "nv_guest_render");

    // Host escape hatch cleanly returns to Launcher even after trap.
    controller.go_home().expect("go home after trap");
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
}

#[test]
fn local_loopback_http_manifest_discovery_loads_verified_guest() {
    let wasm = build_test_guest_wasm("hello from manifest server", false);
    let server = LocalManifestServer::spawn("Local Showcase", wasm);

    let dir = tempfile::tempdir().expect("tempdir");
    let controller = CompanionController::new(CompanionConfig {
        data_root: Some(dir.path().to_path_buf()),
        allow_local_dev: true,
        ..CompanionConfig::default()
    });
    let mut primary = make_surface(1);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");

    let target = format!("{}/examples/studio", server.base_url);
    controller.open_url(&target).expect("open loopback manifest URL");

    assert!(controller.is_guest_active());
    let g = match controller.mode() {
        CompanionMode::WasmGuest(g) => Some(g),
        _ => None,
    }
    .expect("expected WasmGuest");
    assert_eq!(g.app_name, "Local Showcase");
    assert_eq!(g.route, "/examples/studio");
    assert_eq!(g.trust_tier, TrustTier::LocalDev);
    assert!(!g.cache_hit);

    // Second load hits the disk content-addressed `.wasm` cache.
    controller.reload().expect("reload from cache");
    let g2 = match controller.mode() {
        CompanionMode::WasmGuest(g) => Some(g),
        _ => None,
    }
    .expect("expected WasmGuest after reload");
    assert!(g2.cache_hit, "expected reload to hit content-addressed cache");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("tick");
}

#[test]
fn recent_apps_and_permissions_persist_and_clear_origin_data_cleans_all() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wasm = build_test_guest_wasm("persist test", false);
    let origin = OriginId::from_canonical_origin("https://nativeview.org");

    {
        let controller = CompanionController::new(CompanionConfig {
            data_root: Some(dir.path().to_path_buf()),
            ..CompanionConfig::default()
        });
        let primary = make_surface(1);
        controller
            .attach_primary(primary.weak_ref())
            .expect("attach primary");
        controller
            .open_wasm_bytes(
                "https://nativeview.org/docs",
                "Native View Docs",
                TrustTier::VerifiedOfficial,
                &wasm,
            )
            .expect("open wasm");

        controller.set_permission(&origin, Capability::Camera, PermissionDecision::Granted);
        controller.set_permission(&origin, Capability::Notifications, PermissionDecision::Denied);

        // Seed origin storage & tmp files on disk to verify footprint + deletion.
        let storage_dir = controller
            .permission_store()
            .origin_storage_dir(&origin)
            .expect("storage dir");
        fs::create_dir_all(&storage_dir).expect("mkdir storage");
        fs::write(storage_dir.join("data.bin"), vec![42u8; 2048]).expect("write storage");
    }

    // Reopen fresh controller against the same `data_root` and verify binary persistence.
    let reopened = CompanionController::new(CompanionConfig {
        data_root: Some(dir.path().to_path_buf()),
        ..CompanionConfig::default()
    });
    let recents = reopened.recent_apps();
    assert_eq!(recents.len(), 1);
    assert_eq!(recents[0].url, "https://nativeview.org/docs");
    assert_eq!(recents[0].name, "Native View Docs");

    let origins = reopened.list_origins();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].origin_id, origin);
    assert_eq!(origins[0].storage_bytes, 2048);
    assert_eq!(
        origins[0].permissions.get(&Capability::Camera),
        Some(&PermissionDecision::Granted)
    );
    assert_eq!(
        origins[0].permissions.get(&Capability::Notifications),
        Some(&PermissionDecision::Denied)
    );

    // Clear origin data removes permissions, storage dir, recent app, and origin listing.
    let report = reopened.clear_origin_data(&origin);
    assert_eq!(report.permissions_cleared, 2);
    assert!(report.storage_dir_removed);
    assert!(reopened.list_origins().is_empty());
    assert!(reopened.recent_apps().is_empty());
}

#[test]
fn qr_barcode_handler_validates_and_fires_haptics() {
    let haptics = MemoryHaptics::new();

    let ok = handle_scanned_barcode(
        "https://nativeview.org/docs/modules/camera",
        false,
        Some(&haptics),
    )
    .expect("valid https qr");
    assert!(matches!(ok, CompanionUri::OpenUrl { .. }));

    let err = handle_scanned_barcode("not-a-companion-uri", false, Some(&haptics));
    assert!(err.is_err());

    assert_eq!(
        haptics.log(),
        vec![
            RecordedHaptic::Notification(NotificationHaptic::Success),
            RecordedHaptic::Notification(NotificationHaptic::Warning),
        ]
    );
}

#[test]
fn command_queue_drains_cleanly_on_poll() {
    let controller = CompanionController::in_memory();
    let primary = make_surface(1);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");

    controller.enqueue_command(CompanionCommand::GoHome);
    controller.enqueue_command(CompanionCommand::OpenPermissions);
    let executed = controller.poll_commands().expect("poll commands");
    assert_eq!(executed, 2);
    assert!(controller.permissions_focus_nonce().get() >= 1);
}
