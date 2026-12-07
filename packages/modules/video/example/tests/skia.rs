//! Real CPU-Skia verification of `packages/modules/video/example`:
//! - Non-blank paint, cropped inspector-card pixel diff, playback controls, invalid URI & rate
//!   rejections, and clean session close via `run_video_smoke`.
//! - Serialized global Direct-FFI ops registration (`try_new`) and post-drop null unregistration.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Mutex;

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_video::{
    NvModVideoHostOps, NV_MOD_VIDEO_SCHEMA_HASH, NV_MOD_VIDEO_SERVICE_ID,
};
use nativeview_video_showcase::desktop::{run_video_smoke, VideoDesktopBridge};

static VIDEO_BRIDGE_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn skia_headless_smoke_renders_and_diffs_inspector_card() {
    let _guard = VIDEO_BRIDGE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let report = run_video_smoke(None).expect("video Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.inspector_pixels_distinct);
    assert!(report.playback_controls_ok);
    assert!(report.invalid_inputs_rejected);
    assert!(report.session_closed_cleanly);
    assert!(report.push_events_delivered);
}

#[test]
fn video_desktop_bridge_registers_and_unregisters_direct_ffi_ops() {
    let _guard = VIDEO_BRIDGE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let before = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_VIDEO_SERVICE_ID.0),
        NV_MOD_VIDEO_SCHEMA_HASH,
        core::mem::size_of::<NvModVideoHostOps>(),
    );
    assert!(
        before.is_null(),
        "global Direct-FFI table must start unregistered before VideoDesktopBridge::try_new"
    );

    let bridge = VideoDesktopBridge::try_new()
        .expect("VideoDesktopBridge::try_new must register global Direct-FFI ops");
    let during = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_VIDEO_SERVICE_ID.0),
        NV_MOD_VIDEO_SCHEMA_HASH,
        core::mem::size_of::<NvModVideoHostOps>(),
    );
    assert!(
        !during.is_null(),
        "VideoDesktopBridge must register NV_MOD_VIDEO_SERVICE_ID in global Direct-FFI table"
    );

    drop(bridge);
    let after = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_VIDEO_SERVICE_ID.0),
        NV_MOD_VIDEO_SCHEMA_HASH,
        core::mem::size_of::<NvModVideoHostOps>(),
    );
    assert!(
        after.is_null(),
        "dropping VideoDesktopBridge must unregister NV_MOD_VIDEO_SERVICE_ID cleanly"
    );
}
