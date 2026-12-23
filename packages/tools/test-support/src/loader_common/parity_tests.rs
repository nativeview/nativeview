//! Mechanical compile-time and standalone-`cdylib` parity tests locking `SHARED_ABI_DEFS`
//! (`abi_defs.rs`) against the authoritative `nativeview-abi` types and constants.

use core::mem::{align_of, offset_of, size_of};
use std::process::Command as ProcessCommand;

use nativeview_abi as abi;

use super::{TempDirGuard, SHARED_ABI_DEFS, dylib_ext};

#[allow(dead_code, unused_imports, missing_docs)]
mod probe_abi {
    include!("abi_defs.rs");
}

macro_rules! assert_layout_parity {
    ($probe_ty:ty, $abi_ty:ty $(, $field:ident)* $(,)?) => {
        assert!(size_of::<$probe_ty>() == size_of::<$abi_ty>());
        assert!(align_of::<$probe_ty>() == align_of::<$abi_ty>());
        $(
            assert!(offset_of!($probe_ty, $field) == offset_of!($abi_ty, $field));
        )*
    };
}

const _: () = {
    // ---- Interface IDs & core constants ----
    assert!(probe_abi::NV_IFACE_SURFACE == abi::NV_IFACE_SURFACE.raw());
    assert!(probe_abi::NV_IFACE_LAYOUT == abi::NV_IFACE_LAYOUT.raw());
    assert!(probe_abi::NV_IFACE_COMPONENT == abi::NV_IFACE_COMPONENT.raw());
    assert!(probe_abi::NV_IFACE_DEV == abi::NV_IFACE_DEV.raw());
    assert!(probe_abi::NV_IFACE_HOST == abi::NV_IFACE_HOST.raw());
    assert!(probe_abi::NV_IFACE_DIRECT_HOST == abi::NV_IFACE_DIRECT_HOST.raw());
    assert!(probe_abi::NV_IFACE_POINTER == abi::NV_IFACE_POINTER.raw());
    assert!(probe_abi::NV_IFACE_FRAME == abi::NV_IFACE_FRAME.raw());
    assert!(probe_abi::NV_IFACE_TICK_HOOKS == abi::NV_IFACE_TICK_HOOKS.raw());

    assert!(probe_abi::NV_DIRECT_ABI_VERSION == abi::NV_DIRECT_ABI_VERSION);

    assert!(probe_abi::NV_TICK_DEMAND_IDLE == abi::NV_TICK_DEMAND_IDLE);
    assert!(probe_abi::NV_TICK_DEMAND_NEXT_FRAME == abi::NV_TICK_DEMAND_NEXT_FRAME);
    assert!(probe_abi::NV_TICK_DEMAND_AFTER_MS == abi::NV_TICK_DEMAND_AFTER_MS);

    assert!(probe_abi::NV_OVERRIDE_BACKGROUND == abi::NV_OVERRIDE_BACKGROUND);
    assert!(probe_abi::NV_OVERRIDE_BORDER_COLOR == abi::NV_OVERRIDE_BORDER_COLOR);
    assert!(probe_abi::NV_OVERRIDE_BORDER_RADIUS == abi::NV_OVERRIDE_BORDER_RADIUS);
    assert!(probe_abi::NV_OVERRIDE_OPACITY == abi::NV_OVERRIDE_OPACITY);
    assert!(probe_abi::NV_OVERRIDE_TEXT_COLOR == abi::NV_OVERRIDE_TEXT_COLOR);
    assert!(probe_abi::NV_OVERRIDE_TRANSFORM == abi::NV_OVERRIDE_TRANSFORM);
    assert!(probe_abi::NV_OVERRIDE_RECT == abi::NV_OVERRIDE_RECT);
    assert!(probe_abi::NV_OVERRIDE_TRANSLATE_X == abi::NV_OVERRIDE_TRANSLATE_X);
    assert!(probe_abi::NV_OVERRIDE_TRANSLATE_Y == abi::NV_OVERRIDE_TRANSLATE_Y);
    assert!(probe_abi::NV_OVERRIDE_SCALE_X == abi::NV_OVERRIDE_SCALE_X);
    assert!(probe_abi::NV_OVERRIDE_SCALE_Y == abi::NV_OVERRIDE_SCALE_Y);
    assert!(probe_abi::NV_OVERRIDE_ROTATE_DEG == abi::NV_OVERRIDE_ROTATE_DEG);
    assert!(probe_abi::NV_OVERRIDE_TOP_LAYER_PROMOTE == abi::NV_OVERRIDE_TOP_LAYER_PROMOTE);
    assert!(probe_abi::NV_OVERRIDE_CLIP_RECT == abi::NV_OVERRIDE_CLIP_RECT);
    assert!(probe_abi::NV_OVERRIDE_RESOURCES == abi::NV_OVERRIDE_RESOURCES);
    assert!(probe_abi::NV_OVERRIDE_ROTATE_X == abi::NV_OVERRIDE_ROTATE_X);
    assert!(probe_abi::NV_OVERRIDE_ROTATE_Y == abi::NV_OVERRIDE_ROTATE_Y);
    assert!(probe_abi::NV_OVERRIDE_TRANSLATE_Z == abi::NV_OVERRIDE_TRANSLATE_Z);
    assert!(probe_abi::NV_OVERRIDE_PERSPECTIVE == abi::NV_OVERRIDE_PERSPECTIVE);
    assert!(probe_abi::NV_OVERRIDE_SKEW_X == abi::NV_OVERRIDE_SKEW_X);
    assert!(probe_abi::NV_OVERRIDE_SKEW_Y == abi::NV_OVERRIDE_SKEW_Y);
    assert!(probe_abi::NV_OVERRIDE_MIX_BLEND_MODE == abi::NV_OVERRIDE_MIX_BLEND_MODE);

    // ---- Core POD structs ----
    assert_layout_parity!(probe_abi::NvBufferSlice, abi::NvBufferSlice, ptr, len);
    assert_layout_parity!(probe_abi::NvStrSlice, abi::value::NvStrSlice, ptr, len);
    assert_layout_parity!(probe_abi::NvValue, abi::value::NvValue, tag);
    assert!(offset_of!(probe_abi::NvValue, payload) == offset_of!(abi::value::NvValue, data));
    assert_layout_parity!(probe_abi::NvMapEntry, abi::value::NvMapEntry, key, value);

    assert_layout_parity!(
        probe_abi::NvEvent,
        abi::NvEvent,
        table,
        surface,
        node,
        event,
        flags,
        payload,
    );
    assert!(offset_of!(probe_abi::NvEvent, timestamp_us) == offset_of!(abi::NvEvent, timestamp));
    assert!(offset_of!(probe_abi::NvEvent, bytes_offset) == offset_of!(abi::NvEvent, bytes));
    assert!(offset_of!(probe_abi::NvEvent, bytes_len) == offset_of!(abi::NvEvent, bytes) + 4);

    assert_layout_parity!(
        probe_abi::NvEventBatch,
        abi::NvEventBatch,
        events,
        bytes,
        event_count,
        bytes_len,
    );
    assert_layout_parity!(
        probe_abi::NvSizeConstraints,
        abi::NvSizeConstraints,
        min_w,
        min_h,
        max_w,
        max_h,
    );
    assert_layout_parity!(
        probe_abi::NvIntrinsicSize,
        abi::NvIntrinsicSize,
        width,
        height,
    );
    assert_layout_parity!(
        probe_abi::NvPointerCaptureRequest,
        abi::NvPointerCaptureRequest,
        node,
        id,
        kind,
        capture,
        _pad,
    );

    // ---- Core interface vtables ----
    assert_layout_parity!(
        probe_abi::NvSurfaceApi,
        abi::NvSurfaceApi,
        create,
        destroy,
        render,
        dispatch_events,
        poll_work,
        set_wake_callback,
    );
    assert_layout_parity!(probe_abi::NvLayoutApi, abi::NvLayoutApi, measure, hit_test);
    assert_layout_parity!(
        probe_abi::NvComponentApi,
        abi::NvComponentApi,
        set_props,
        drain_emitted_events,
    );
    assert_layout_parity!(
        probe_abi::NvDevApi,
        abi::NvDevApi,
        apply_hot_patch,
        snapshot_state,
        restore_state,
    );
    assert_layout_parity!(
        probe_abi::NvHostCallbacks,
        abi::NvHostCallbacks,
        host_ctx,
        invoke,
        channel_publish,
    );
    assert_layout_parity!(
        probe_abi::NvHostApi,
        abi::NvHostApi,
        bind_host,
        dispatch_host_events,
    );
    assert_layout_parity!(
        probe_abi::NvPointerApi,
        abi::NvPointerApi,
        drain_capture_requests,
    );
    assert_layout_parity!(probe_abi::NvFrameApi, abi::NvFrameApi, tick, demand);

    // ---- Direct-First Hybrid FFI structs & vtables ----
    assert_layout_parity!(
        probe_abi::NvSurfaceToken,
        abi::SurfaceToken,
        surface_id,
        reload_gen,
    );
    assert_layout_parity!(
        probe_abi::NvDirectOpsHeader,
        abi::DirectOpsHeader,
        abi_version,
        struct_size,
        interface_id,
        reserved,
        schema_hash,
    );
    assert_layout_parity!(
        probe_abi::NvDirectHostEnv,
        abi::NvDirectHostEnv,
        abi_version,
        struct_size,
        surface,
        env_ctx,
        get_host_ops,
        alloc_async_slot,
        cancel_async_slot,
        async_done,
        wake,
    );
    assert_layout_parity!(
        probe_abi::NvDirectHostApi,
        abi::NvDirectHostApi,
        bind_direct_host,
        dispatch_direct_completion,
        dispatch_direct_event,
    );

    // ---- Tick-hook & publish-override structs & vtables ----
    assert_layout_parity!(
        probe_abi::NvPublishOverride,
        abi::NvPublishOverride,
        node_id,
        mask,
        background,
        border_color,
        border_radius,
        opacity,
        text_color,
        translate_x,
        translate_y,
        scale_x,
        scale_y,
        rotate_deg,
        origin_x,
        origin_y,
        rect_x,
        rect_y,
        rect_width,
        rect_height,
        clip_x,
        clip_y,
        clip_width,
        clip_height,
        clip_radius,
        rotate_x,
        rotate_y,
        translate_z,
        perspective,
        perspective_origin_x,
        perspective_origin_y,
        transform_flags,
        skew_x,
        skew_y,
    );
    assert_layout_parity!(
        probe_abi::NvTickHookVtable,
        abi::NvTickHookVtable,
        struct_size,
        priority,
        demand,
        on_commit,
        tick,
        set_reduced_motion,
        has_publish_overrides,
        take_publish_dirty,
        collect_publish_overrides,
        on_scene_reset,
        destroy,
        on_layout,
        on_scroll,
        bind_waker,
        set_compositor_anim_caps,
        collect_compositor_animations,
        on_clock,
    );
    assert!(probe_abi::NvTickHookVtable::EMPTY.struct_size == size_of::<abi::NvTickHookVtable>() as u32);
    assert_layout_parity!(
        probe_abi::NvTickHookRegistrar,
        abi::NvTickHookRegistrar,
        ctx,
        add,
    );
    assert_layout_parity!(
        probe_abi::NvTickHooksApi,
        abi::NvTickHooksApi,
        install,
    );
};

#[test]
fn shared_abi_defs_empty_defaults_match_nativeview_abi() {
    assert_eq!(
        probe_abi::NvTickHookVtable::EMPTY.struct_size as usize,
        size_of::<abi::NvTickHookVtable>(),
    );
    assert_eq!(probe_abi::NvBufferSlice::EMPTY.len, abi::NvBufferSlice::EMPTY.len);
    assert!(probe_abi::NvBufferSlice::EMPTY.ptr.is_null());

    // SAFETY: Both `NvPublishOverride` structs are 128-byte POD `#[repr(C)]` types with zero
    // padding bytes (verified above by `assert_layout_parity!`).
    let probe_bytes: [u8; size_of::<abi::NvPublishOverride>()] =
        unsafe { core::mem::transmute(probe_abi::NvPublishOverride::EMPTY) };
    // SAFETY: Same POD guarantee for `nativeview_abi::NvPublishOverride::default()`.
    let abi_bytes: [u8; size_of::<abi::NvPublishOverride>()] =
        unsafe { core::mem::transmute(abi::NvPublishOverride::default()) };
    assert_eq!(probe_bytes, abi_bytes);
}

#[test]
fn shared_abi_defs_compiles_standalone_cdylib_with_deny_warnings() {
    let dir = TempDirGuard::new("shared-abi-defs-standalone");
    let src_path = dir.path().join("abi_defs_probe.rs");
    let out_path = dir.path().join(format!("libabi_defs_probe.{}", dylib_ext()));
    let src = format!(
        "{SHARED_ABI_DEFS}\n\
        #[unsafe(no_mangle)]\n\
        pub unsafe extern \"C\" fn nv_probe_sizes() -> usize {{\n\
            std::mem::size_of::<NvSurfaceApi>()\n\
                + std::mem::size_of::<NvDirectHostEnv>()\n\
                + std::mem::size_of::<NvDirectHostApi>()\n\
                + std::mem::size_of::<NvTickHookVtable>()\n\
                + std::mem::size_of::<NvTickHookRegistrar>()\n\
                + std::mem::size_of::<NvTickHooksApi>()\n\
                + std::mem::size_of::<NvPublishOverride>()\n\
        }}\n"
    );
    std::fs::write(&src_path, src).expect("write standalone probe");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let output = ProcessCommand::new(rustc)
        .args([
            "--crate-type=cdylib",
            "--edition=2024",
            "-D",
            "warnings",
            "-C",
            "opt-level=0",
            "-o",
        ])
        .arg(&out_path)
        .arg(&src_path)
        .output()
        .expect("invoke rustc for standalone SHARED_ABI_DEFS check");
    assert!(
        output.status.success(),
        "SHARED_ABI_DEFS failed standalone cdylib compile with -D warnings:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}
