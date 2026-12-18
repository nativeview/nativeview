//! Integration tests covering `SplashRules`, `SplashExit` constructors/validation,
//! `SplashMetrics` validation, `SplashError` conversions, `MemorySplash` state machine,
//! `ServiceSlots` (`SLOT_SPLASH`), `SplashHandle`, and `DirectSplashClient` round-trips.

use std::sync::Arc;

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_host_services::{ServiceSlotsBuilder, SLOT_SPLASH};
use nativeview_splash::{
    box_splash_host_ops, validate_image_width_dp, validate_splash_exit, validate_splash_metrics,
    DirectSplashClient, MemorySplash, SplashBackend, SplashError, SplashExit, SplashExitKind,
    SplashHandle, SplashMetrics, SplashService, SplashState, DEFAULT_EXIT_DURATION_MS,
    DEFAULT_EXIT_SCALE_X1000, DEFAULT_IMAGE_WIDTH_DP, MAX_EXIT_DURATION_MS, MAX_EXIT_SCALE_X1000,
    MAX_IMAGE_WIDTH_DP, MIN_EXIT_SCALE_X1000, MIN_IMAGE_WIDTH_DP, NV_MOD_SPLASH_SERVICE_ID,
    WEB_OVERLAY_ELEMENT_ID,
};

#[test]
fn service_id_slot_and_policy_constants() {
    assert_eq!(
        NV_MOD_SPLASH_SERVICE_ID.raw(),
        nativeview_abi::hybrid_module_interface_id("Splash").raw()
    );
    assert!(NV_MOD_SPLASH_SERVICE_ID.raw() >= nativeview_abi::NV_HYBRID_INTERFACE_ID_BASE);
    assert_eq!(SLOT_SPLASH.raw(), 14);
    assert_eq!(DEFAULT_IMAGE_WIDTH_DP, 120);
    assert_eq!(MIN_IMAGE_WIDTH_DP, 24);
    assert_eq!(MAX_IMAGE_WIDTH_DP, 512);
    assert_eq!(DEFAULT_EXIT_DURATION_MS, 240);
    assert_eq!(MAX_EXIT_DURATION_MS, 5_000);
    assert_eq!(DEFAULT_EXIT_SCALE_X1000, 1_080);
    assert_eq!(MIN_EXIT_SCALE_X1000, 500);
    assert_eq!(MAX_EXIT_SCALE_X1000, 3_000);
    assert_eq!(WEB_OVERLAY_ELEMENT_ID, "nv-splash");
}

#[test]
fn exit_constructors_and_validation() {
    let instant = SplashExit::instant();
    assert_eq!(instant.kind, SplashExitKind::Instant);
    assert_eq!(instant.duration_ms, 0);
    assert!(instant.validate().is_ok());

    // Instant with non-zero duration is rejected.
    let bad_instant = SplashExit {
        kind: SplashExitKind::Instant,
        duration_ms: 1,
        scale_x1000: 1_000,
    };
    assert_eq!(validate_splash_exit(&bad_instant), Err(NvModStatus::InvalidArg));
    assert_eq!(bad_instant.validate(), Err(SplashError::Validation));

    // Fade bounds.
    assert!(SplashExit::fade(0).validate().is_ok());
    assert!(SplashExit::default_fade().validate().is_ok());
    assert!(SplashExit::fade(MAX_EXIT_DURATION_MS).validate().is_ok());
    assert_eq!(
        SplashExit::fade(MAX_EXIT_DURATION_MS + 1).validate(),
        Err(SplashError::Validation)
    );

    // ScaleFade safe f32 -> scale_x1000 conversion and bounds.
    let sf = SplashExit::scale_fade(240, 1.08);
    assert_eq!(sf.kind, SplashExitKind::ScaleFade);
    assert_eq!(sf.duration_ms, 240);
    assert_eq!(sf.scale_x1000, 1_080);
    assert!(sf.validate().is_ok());
    assert!(SplashExit::default_scale_fade().validate().is_ok());
    assert!(SplashExit::scale_fade(0, 0.5).validate().is_ok());
    assert!(SplashExit::scale_fade(MAX_EXIT_DURATION_MS, 3.0).validate().is_ok());

    for bad_scale in [0.49_f32, 3.01_f32, 0.0_f32, -1.0_f32, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e20_f32] {
        let exit = SplashExit::scale_fade(240, bad_scale);
        assert_eq!(
            exit.validate(),
            Err(SplashError::Validation),
            "expected scale {bad_scale} to fail validation (scale_x1000={})",
            exit.scale_x1000
        );
    }

    assert_eq!(
        SplashExit::scale_fade(MAX_EXIT_DURATION_MS + 1, 1.08).validate(),
        Err(SplashError::Validation)
    );

    // Image width dp bounds.
    assert_eq!(validate_image_width_dp(MIN_IMAGE_WIDTH_DP), Ok(MIN_IMAGE_WIDTH_DP));
    assert_eq!(validate_image_width_dp(DEFAULT_IMAGE_WIDTH_DP), Ok(DEFAULT_IMAGE_WIDTH_DP));
    assert_eq!(validate_image_width_dp(MAX_IMAGE_WIDTH_DP), Ok(MAX_IMAGE_WIDTH_DP));
    assert_eq!(validate_image_width_dp(MIN_IMAGE_WIDTH_DP - 1), Err(NvModStatus::InvalidArg));
    assert_eq!(validate_image_width_dp(MAX_IMAGE_WIDTH_DP + 1), Err(NvModStatus::InvalidArg));
}

#[test]
fn metrics_validation_rejects_non_finite_and_negative_dimensions() {
    let valid = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 135.0,
        icon_y: 340.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 390.0,
        viewport_height: 844.0,
    };
    assert!(valid.validate().is_ok());
    assert!(SplashMetrics::empty().validate().is_ok());

    let cases = [
        SplashMetrics { icon_x: f32::NAN, ..valid },
        SplashMetrics { icon_y: f32::INFINITY, ..valid },
        SplashMetrics { icon_width: f32::NEG_INFINITY, ..valid },
        SplashMetrics { icon_height: f32::NAN, ..valid },
        SplashMetrics { viewport_width: f32::INFINITY, ..valid },
        SplashMetrics { viewport_height: f32::NAN, ..valid },
        SplashMetrics { icon_width: -1.0, ..valid },
        SplashMetrics { icon_height: -0.5, ..valid },
        SplashMetrics { viewport_width: -10.0, ..valid },
        SplashMetrics { viewport_height: -1.0, ..valid },
    ];
    for bad in cases {
        assert_eq!(validate_splash_metrics(&bad), Err(NvModStatus::InvalidArg));
        assert_eq!(bad.validate(), Err(SplashError::Validation));
    }
}

#[test]
fn memory_splash_state_machine_immediate_and_deferred() {
    let custom_metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 100.0,
        icon_y: 200.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 320.0,
        viewport_height: 568.0,
    };
    let mem = MemorySplash::with_metrics(custom_metrics);

    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert!(!mem.auto_hide_prevented());
    assert_eq!(mem.prevent_auto_hide_calls(), 0);
    assert_eq!(mem.hide_calls(), 0);
    assert_eq!(mem.last_exit(), None);
    assert_eq!(mem.metrics(), Ok(custom_metrics));

    mem.prevent_auto_hide().unwrap();
    assert!(mem.auto_hide_prevented());
    assert_eq!(mem.prevent_auto_hide_calls(), 1);

    // Invalid exit is rejected without changing state or history.
    assert_eq!(
        mem.hide(SplashExit::fade(MAX_EXIT_DURATION_MS + 1)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert_eq!(mem.hide_calls(), 0);

    // Immediate settling mode transitions Visible -> Hidden on fade.
    let fade = SplashExit::fade(240);
    mem.hide(fade).unwrap();
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert_eq!(mem.last_exit(), Some(fade));
    assert_eq!(mem.hide_calls(), 1);
    assert!(!mem.metrics().unwrap().visible);

    // Deferred settling mode tests Visible -> Hiding -> Hidden.
    mem.reset();
    mem.set_deferred_settling(true);
    assert_eq!(mem.state(), Ok(SplashState::Visible));
    assert!(!mem.finish_hide());

    let scale_fade = SplashExit::scale_fade(300, 1.15);
    mem.hide(scale_fade).unwrap();
    assert_eq!(mem.state(), Ok(SplashState::Hiding));
    assert!(mem.metrics().unwrap().visible);
    assert_eq!(mem.last_exit(), Some(scale_fade));

    assert!(mem.finish_hide());
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert!(!mem.metrics().unwrap().visible);
    assert!(!mem.finish_hide());

    // Instant exit settles immediately even when deferred_settling is true.
    mem.reset();
    mem.hide(SplashExit::instant()).unwrap();
    assert_eq!(mem.state(), Ok(SplashState::Hidden));
    assert!(!mem.metrics().unwrap().visible);
}

#[test]
fn service_slots_direct_client_and_handle_roundtrip() {
    let metrics = SplashMetrics {
        visible: true,
        has_icon_rect: true,
        icon_x: 135.0,
        icon_y: 340.0,
        icon_width: 120.0,
        icon_height: 120.0,
        viewport_width: 390.0,
        viewport_height: 844.0,
    };
    let mem = Arc::new(MemorySplash::with_metrics(metrics));

    let slots = ServiceSlotsBuilder::new()
        .set::<SplashService>(Arc::new(SplashService::new(Arc::clone(&mem))))
        .build();
    let svc = slots.get::<SplashService>().expect("SLOT_SPLASH registered");
    assert_eq!(svc.state(), Ok(SplashState::Visible));
    assert_eq!(svc.metrics(), Ok(metrics));

    let handle = SplashHandle::from_slots(&slots).expect("handle from SLOT_SPLASH");
    handle.prevent_auto_hide().unwrap();
    assert!(mem.auto_hide_prevented());

    // Direct C-ABI client round-trip enforces SplashRules on ingress and egress.
    let owned = box_splash_host_ops(Arc::clone(&mem));
    let client =
        DirectSplashClient::from_owned_ops(&owned, SurfaceToken::NULL).expect("valid splash ops");
    assert_eq!(client.state(), Ok(SplashState::Visible));
    assert_eq!(client.metrics(), Ok(metrics));

    // Contract rejects invalid exit before reaching backend.
    assert_eq!(
        client.hide(SplashExit {
            kind: SplashExitKind::Instant,
            duration_ms: 100,
            scale_x1000: 1_000,
        }),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(mem.hide_calls(), 0);

    // Valid hide through Direct-FFI settles cleanly.
    let exit = SplashExit::scale_fade(240, 1.08);
    client.hide(exit).unwrap();
    assert_eq!(client.state(), Ok(SplashState::Hidden));
    assert_eq!(mem.last_exit(), Some(exit));
    assert_eq!(handle.state(), Ok(SplashState::Hidden));

    // Corrupt metrics from backend are rejected by SplashRules on egress.
    mem.set_metrics(SplashMetrics {
        icon_width: -5.0,
        ..metrics
    });
    assert_eq!(client.metrics(), Err(NvModStatus::InvalidArg));
}

#[test]
fn splash_error_roundtrips_with_mod_status() {
    for (err, st) in [
        (SplashError::Validation, NvModStatus::InvalidArg),
        (SplashError::Unsupported, NvModStatus::Unsupported),
        (SplashError::PermissionDenied, NvModStatus::PermissionDenied),
        (SplashError::Cancelled, NvModStatus::Cancelled),
        (SplashError::Io, NvModStatus::IoError),
        (SplashError::Internal, NvModStatus::InternalError),
    ] {
        assert_eq!(SplashError::from(st), err);
        assert_eq!(NvModStatus::from(err), st);
        assert!(!err.to_string().is_empty());
    }
}
