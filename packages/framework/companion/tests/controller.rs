//! Integration tests for [`CompanionController`]: state machine transitions, manifest + `.wasm`
//! loading over local loopback HTTP, live Dev Sheet telemetry & logs, trap recovery, binary
//! persistence across restarts, origin permissions / `clear_origin_data`, and QR barcode haptics.

mod common;

use std::{fs, thread};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nativeview_abi::SurfaceId;
use nativeview_companion::{
    handle_scanned_barcode, CompanionCommand, CompanionConfig, CompanionController, CompanionError,
    CompanionMode, CompanionUri,
};
use nativeview_engine::Viewport;
use nativeview_guest_wasm::{
    Capability, GuestLogLevel, GuestTrapKind, OriginId, PermissionDecision, TrustTier,
};
use nativeview_haptics::{MemoryHaptics, NotificationHaptic, RecordedHaptic};
use nativeview_secure_store::{
    box_secure_store_host_ops, MemorySecureStore, SecureStoreBackend as _,
};
use nv_runtime::{RuntimeError, SurfaceRuntime};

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

fn wait_for_guest(controller: &Arc<CompanionController>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !controller.is_guest_active() && Instant::now() < deadline {
        controller.poll_commands().expect("poll guest load");
        if !controller.is_guest_active() {
            thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(controller.is_guest_active(), "guest did not attach");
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

    let expected_origin = OriginId::from_canonical_origin("https://example.org");
    assert!(controller.sync_trap_state(), "expected trap to be detected");
    // Second call must NOT re-enter error recovery or wipe target_url/origin_id.
    assert!(
        !controller.sync_trap_state(),
        "second sync_trap_state must return false without looping"
    );
    assert!(!controller.is_guest_active());
    let info = match controller.mode() {
        CompanionMode::ErrorRecovery(info) => Some(info),
        _ => None,
    }
    .expect("expected ErrorRecovery mode");
    assert!(info.can_reload);
    assert_eq!(info.target_url.as_deref(), Some("https://example.org/broken"));
    assert_eq!(info.origin_id.as_ref(), Some(&expected_origin));
    let trap = info.trap.expect("trap state");
    assert_eq!(trap.kind, GuestTrapKind::WasmTrap);
    assert_eq!(trap.operation, "nv_guest_render");
    let snap = controller.dev_sheet_snapshot();
    assert!(snap.fuel_used > 0, "record_trap must record fuel_used_last_call");
    assert!(snap.fuel_remaining <= snap.fuel_budget);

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
    assert!(matches!(controller.mode(), CompanionMode::Loading(_)));
    wait_for_guest(&controller);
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
    wait_for_guest(&controller);
    let g2 = match controller.mode() {
        CompanionMode::WasmGuest(g) => Some(g),
        _ => None,
    }
    .expect("expected WasmGuest after reload");
    assert!(g2.cache_hit, "expected reload to hit content-addressed cache");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("tick");

    // Clear origin data must evict cached `.wasm` + manifest so the next load is a cache miss.
    let origin = g2.origin_id.clone();
    controller
        .clear_origin_data(&origin)
        .expect("clear active origin data");
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
    controller
        .open_url(&target)
        .expect("reopen after cache eviction");
    wait_for_guest(&controller);
    let g3 = match controller.mode() {
        CompanionMode::WasmGuest(g) => Some(g),
        _ => None,
    }
    .expect("expected WasmGuest after reopen");
    assert!(
        !g3.cache_hit,
        "clear_origin_data must evict origin's cached .wasm"
    );
}

#[test]
fn slow_network_load_draws_progress_and_cannot_replace_a_newer_navigation() {
    let gate = Arc::new(AtomicBool::new(false));
    let slow = LocalManifestServer::spawn_with_manifest_gate(
        "Obsolete guest", build_test_guest_wasm("obsolete", false), Arc::clone(&gate),
    );
    let fast = LocalManifestServer::spawn("Current guest", build_test_guest_wasm("current", false));
    let controller = CompanionController::new(CompanionConfig {
        allow_local_dev: true,
        ..CompanionConfig::default()
    });
    let mut surface = make_surface(1);
    controller.attach_primary(surface.weak_ref()).unwrap();

    let old = format!("{}/old", slow.base_url);
    controller.open_url(&old).unwrap();
    assert_eq!(controller.mode(), CompanionMode::Loading(old));
    slow.wait_for_manifest_request();
    let loading_frame = surface.tick_ex(1.0 / 60.0, 16).unwrap();
    assert!(loading_frame.changed, "Render progress while the manifest is stalled");

    controller.enqueue_command(CompanionCommand::GoHome);
    controller.poll_commands().unwrap();
    assert_eq!(controller.mode(), CompanionMode::Launcher);

    let new = format!("{}/new", fast.base_url);
    controller.open_url(&new).unwrap();
    wait_for_guest(&controller);
    // The abandoned server was still waiting for permission to respond while the new guest loaded.
    gate.store(true, Ordering::Release);
    controller.poll_commands().unwrap();
    let CompanionMode::WasmGuest(guest) = controller.mode() else {
        panic!("current guest should remain attached");
    };
    assert_eq!(guest.url, new);
    assert_eq!(guest.app_name, "Current guest");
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

    // Seed a tracked secure-store secret in a host-registered MemorySecureStore.
    let mem_secrets = std::sync::Arc::new(MemorySecureStore::new());
    let prefixed_svc = format!("nv-guest:{}:auth", origin.as_hex());
    mem_secrets
        .set(&prefixed_svc, "token", b"secret-val")
        .expect("seed host secret");
    reopened
        .permission_store()
        .record_secure_key(&origin, &prefixed_svc, "token");
    let owned_ops = box_secure_store_host_ops(std::sync::Arc::clone(&mem_secrets));
    owned_ops.register_global();

    // Clear origin data removes permissions, host secure secret, storage dir, recent app, and origin listing.
    let report = reopened
        .clear_origin_data(&origin)
        .expect("clear origin data");
    owned_ops.unregister_global();
    assert_eq!(report.permissions_cleared, 2);
    assert_eq!(report.secure_keys_deleted, 1);
    assert!(report.storage_dir_removed);
    assert_eq!(
        mem_secrets.get(&prefixed_svc, "token").expect("get secret"),
        None,
        "clear_origin_data must delete secrets from registered host secure store"
    );
    assert!(reopened.list_origins().is_empty());
    assert!(reopened.recent_apps().is_empty());
}

#[test]
fn clear_origin_data_propagates_go_home_error_when_active_origin_cannot_detach() {
    let dir = tempfile::tempdir().expect("tempdir");
    let controller = CompanionController::new(CompanionConfig {
        data_root: Some(dir.path().to_path_buf()),
        ..CompanionConfig::default()
    });
    let primary = make_surface(1);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    let wasm = build_test_guest_wasm("active guest", false);
    controller
        .open_wasm_bytes(
            "https://active.example/app",
            "Active App",
            TrustTier::ThirdPartyHttps,
            &wasm,
        )
        .expect("open guest");
    let origin = OriginId::from_canonical_origin("https://active.example");
    controller.set_permission(&origin, Capability::Camera, PermissionDecision::Granted);

    // Drop the primary runtime so `go_home()` fails with `PrimaryNotAttached`.
    drop(primary);
    let err = controller
        .clear_origin_data(&origin)
        .expect_err("clear_origin_data must propagate go_home error");
    assert_eq!(err, CompanionError::PrimaryNotAttached);
    // Permissions and known origin must remain untouched when teardown fails.
    assert_eq!(
        controller
            .permission_store()
            .decision(&origin, Capability::Camera),
        PermissionDecision::Granted
    );
    assert!(!controller.list_origins().is_empty());
}

#[test]
fn dev_sheet_rejects_primary_surface_and_detaches_replaced_sheet() {
    let controller = CompanionController::in_memory();
    let primary = make_surface(1);
    let mut sheet_a = make_surface(2);
    let mut sheet_b = make_surface(3);

    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    let err = controller
        .attach_dev_sheet(Some(primary.weak_ref()))
        .expect_err("same surface as primary must be rejected");
    assert!(matches!(
        err,
        CompanionError::Runtime(RuntimeError::InvalidArg(_))
    ));

    controller
        .attach_dev_sheet(Some(sheet_a.weak_ref()))
        .expect("attach sheet A");
    let _ = sheet_a.tick_ex(1.0 / 60.0, 16).expect("tick sheet A");
    assert!(sheet_a.metrics().expect("metrics").live_nodes > 0);

    // Replacing sheet A with sheet B detaches sheet A's app.
    controller
        .attach_dev_sheet(Some(sheet_b.weak_ref()))
        .expect("replace with sheet B");
    let _ = sheet_a.tick_ex(1.0 / 60.0, 32).expect("tick detached sheet A");
    assert_eq!(sheet_a.metrics().expect("metrics").live_nodes, 0);
    let _ = sheet_b.tick_ex(1.0 / 60.0, 16).expect("tick sheet B");
    assert!(sheet_b.metrics().expect("metrics").live_nodes > 0);

    // Passing `None` detaches sheet B.
    controller.attach_dev_sheet(None).expect("detach sheet B");
    let _ = sheet_b.tick_ex(1.0 / 60.0, 32).expect("tick detached sheet B");
    assert_eq!(sheet_b.metrics().expect("metrics").live_nodes, 0);
}

#[test]
fn open_url_checks_primary_attached_before_network_load() {
    let controller = CompanionController::new(CompanionConfig {
        allow_local_dev: true,
        ..CompanionConfig::default()
    });
    let err = controller
        .open_url("http://127.0.0.1:1/never-fetched")
        .expect_err("must reject when primary not attached");
    assert_eq!(err, CompanionError::PrimaryNotAttached);
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
}

#[test]
fn non_trap_error_recovery_clears_stale_guest_telemetry() {
    let controller = CompanionController::new(CompanionConfig {
        allow_local_dev: true,
        ..CompanionConfig::default()
    });
    let mut primary = make_surface(1);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");

    // Boot a valid guest so active_telemetry has non-zero memory and a console log.
    let wasm = build_test_guest_wasm("prior guest log", false);
    controller
        .open_wasm_bytes(
            "https://prior.example/app",
            "Prior App",
            TrustTier::ThirdPartyHttps,
            &wasm,
        )
        .expect("open prior guest");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("tick prior");
    let before = controller.dev_sheet_snapshot();
    assert_eq!(before.console_logs.len(), 1);
    assert!(before.memory_bytes >= 65_536);

    // Attempt to open invalid WASM bytes -> non-trap ErrorRecovery must clear stale telemetry.
    let err = controller.open_wasm_bytes(
        "https://broken.example/app",
        "Broken App",
        TrustTier::ThirdPartyHttps,
        b"not-valid-wasm",
    );
    assert!(err.is_err());
    assert!(matches!(controller.mode(), CompanionMode::ErrorRecovery(_)));
    let after = controller.dev_sheet_snapshot();
    assert!(
        after.console_logs.is_empty(),
        "stale console logs must be cleared on non-trap ErrorRecovery"
    );
    assert_eq!(
        after.memory_bytes, 0,
        "stale memory_bytes must be cleared on non-trap ErrorRecovery"
    );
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
