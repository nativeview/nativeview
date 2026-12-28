//! Mechanical compile-time and standalone-`cdylib` parity tests locking `SHARED_ABI_DEFS`
//! (`abi_defs.rs`) against the authoritative `nativeview-abi` types and constants.

use core::ffi::c_void;
use core::mem::{align_of, offset_of, size_of};
#[cfg(not(target_arch = "wasm32"))]
use std::process::Command as ProcessCommand;

use nativeview_abi as abi;

#[cfg(not(target_arch = "wasm32"))]
use super::{TempDirGuard, SHARED_ABI_DEFS, dylib_ext};

#[allow(dead_code, unused_imports, missing_docs)]
#[path = "abi_defs.rs"]
mod probe_abi;

/// Compile-time C-ABI type compatibility relation (`ProbeType: AbiCompat<AuthoritativeAbiType>`).
///
/// Uses concrete primitive leaf impls (instead of a reflexive blanket `impl<T> AbiCompat<T> for T`)
/// so pointer, `Option`, array, and `unsafe extern "C" fn` lifting blankets remain coherent while
/// still rejecting any parameter, return-type, arity, or mutability drift.
trait AbiCompat<U> {}

macro_rules! impl_abi_compat_self {
    ($($ty:ty),+ $(,)?) => {
        $(impl AbiCompat<$ty> for $ty {})+
    };
}

impl_abi_compat_self!(
    (),
    c_void,
    bool,
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize,
    f32,
    f64,
);

// Approved `#[repr(transparent)]` handle/newtype bridges.
impl AbiCompat<abi::id::SurfaceId> for u32 {}
impl AbiCompat<abi::id::NodeId> for u32 {}
impl AbiCompat<abi::id::InterfaceId> for u32 {}
impl AbiCompat<abi::host::HostServiceId> for u32 {}
impl AbiCompat<abi::id::ByteLen> for u32 {}
impl AbiCompat<abi::id::EventId> for u32 {}
impl AbiCompat<abi::id::EventFlags> for u32 {}
impl AbiCompat<abi::id::ArenaOffset> for u32 {}
impl AbiCompat<abi::id::FrameId> for u64 {}
impl AbiCompat<abi::id::TimestampUs> for u64 {}
impl AbiCompat<abi::table::TableKey> for u64 {}

// Explicitly erased opaque pointees used behind `*const c_void` in `NvTickHookVtable`.
impl AbiCompat<abi::runtime::NvCommitView> for c_void {}
impl AbiCompat<abi::runtime::NvLayoutRect> for c_void {}
impl AbiCompat<abi::runtime::NvScrollOffset> for c_void {}
impl AbiCompat<abi::runtime::NvScrollContainer> for c_void {}
impl AbiCompat<abi::runtime::NvCompositorAnimation> for c_void {}
impl AbiCompat<abi::runtime::NvAnimKeyframe> for c_void {}

// Mirror structs & unions whose layouts and fields are independently locked below.
impl AbiCompat<abi::NvBufferSlice> for probe_abi::NvBufferSlice {}
impl AbiCompat<abi::value::NvStrSlice> for probe_abi::NvStrSlice {}
impl AbiCompat<abi::value::NvValueArray> for probe_abi::NvValueArray {}
impl AbiCompat<abi::value::NvValueMap> for probe_abi::NvValueMap {}
impl AbiCompat<abi::value::NvValueData> for probe_abi::NvValueData {}
impl AbiCompat<abi::value::NvValue> for probe_abi::NvValue {}
impl AbiCompat<abi::value::NvMapEntry> for probe_abi::NvMapEntry {}
impl AbiCompat<abi::NvEvent> for probe_abi::NvEvent {}
impl AbiCompat<abi::NvEventBatch> for probe_abi::NvEventBatch {}
impl AbiCompat<abi::NvSizeConstraints> for probe_abi::NvSizeConstraints {}
impl AbiCompat<abi::NvIntrinsicSize> for probe_abi::NvIntrinsicSize {}
impl AbiCompat<abi::NvPointerCaptureRequest> for probe_abi::NvPointerCaptureRequest {}
impl AbiCompat<abi::NvHostCallbacks> for probe_abi::NvHostCallbacks {}
impl AbiCompat<abi::SurfaceToken> for probe_abi::NvSurfaceToken {}
impl AbiCompat<abi::DirectOpsHeader> for probe_abi::NvDirectOpsHeader {}
impl AbiCompat<abi::NvDirectHostEnv> for probe_abi::NvDirectHostEnv {}
impl AbiCompat<abi::NvPublishOverride> for probe_abi::NvPublishOverride {}
impl AbiCompat<abi::NvParamOverride> for probe_abi::NvParamOverride {}
impl AbiCompat<abi::NvTickHookVtable> for probe_abi::NvTickHookVtable {}
impl AbiCompat<abi::NvTickHookRegistrar> for probe_abi::NvTickHookRegistrar {}

// Structural lifting for pointers, nullable fn pointers, fixed arrays, and C fn pointers (0..=8).
impl<T: AbiCompat<U>, U> AbiCompat<*const U> for *const T {}
impl<T: AbiCompat<U>, U> AbiCompat<*mut U> for *mut T {}
impl<T: AbiCompat<U>, U> AbiCompat<Option<U>> for Option<T> {}
impl<T: AbiCompat<U>, U, const N: usize> AbiCompat<[U; N]> for [T; N] {}

macro_rules! impl_abi_compat_fn {
    ($(($($p:ident : $a:ident),*)),+ $(,)?) => {
        $(
            impl<$($p: AbiCompat<$a>, $a,)* R1: AbiCompat<R2>, R2>
                AbiCompat<unsafe extern "C" fn($($a),*) -> R2>
                for unsafe extern "C" fn($($p),*) -> R1
            {}
        )+
    };
}

impl_abi_compat_fn!(
    (),
    (P1: A1),
    (P1: A1, P2: A2),
    (P1: A1, P2: A2, P3: A3),
    (P1: A1, P2: A2, P3: A3, P4: A4),
    (P1: A1, P2: A2, P3: A3, P4: A4, P5: A5),
    (P1: A1, P2: A2, P3: A3, P4: A4, P5: A5, P6: A6),
    (P1: A1, P2: A2, P3: A3, P4: A4, P5: A5, P6: A6, P7: A7),
    (P1: A1, P2: A2, P3: A3, P4: A4, P5: A5, P6: A6, P7: A7, P8: A8),
);

const fn assert_abi_compat<P: AbiCompat<A>, A>() {}

const fn assert_field_compat<S1, S2, P: AbiCompat<A>, A>(_: fn(&S1) -> &P, _: fn(&S2) -> &A) {}

const fn assert_union_field_compat<U1, U2, P: AbiCompat<A>, A>(
    _: unsafe fn(&U1) -> &P,
    _: unsafe fn(&U2) -> &A,
) {
}

macro_rules! assert_layout_parity {
    ($probe_ty:ty, $abi_ty:ty $(, $field:ident)* $(,)?) => {
        assert!(size_of::<$probe_ty>() == size_of::<$abi_ty>());
        assert!(align_of::<$probe_ty>() == align_of::<$abi_ty>());
        $(
            assert!(offset_of!($probe_ty, $field) == offset_of!($abi_ty, $field));
            assert_field_compat::<$probe_ty, $abi_ty, _, _>(|s| &s.$field, |s| &s.$field);
        )*
    };
}

macro_rules! assert_union_parity {
    ($probe_ty:ty, $abi_ty:ty $(, $field:ident)* $(,)?) => {
        assert!(size_of::<$probe_ty>() == size_of::<$abi_ty>());
        assert!(align_of::<$probe_ty>() == align_of::<$abi_ty>());
        $(
            assert!(offset_of!($probe_ty, $field) == offset_of!($abi_ty, $field));
            assert_union_field_compat::<$probe_ty, $abi_ty, _, _>(
                |u| {
                    // SAFETY: Function pointer is never called; used solely for compile-time type checking.
                    unsafe { &u.$field }
                },
                |u| {
                    // SAFETY: Function pointer is never called; used solely for compile-time type checking.
                    unsafe { &u.$field }
                },
            );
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
    assert!(probe_abi::NV_PARAM_OVERRIDE_F32 == abi::NV_PARAM_OVERRIDE_F32);
    assert!(probe_abi::NV_PARAM_OVERRIDE_VEC2 == abi::NV_PARAM_OVERRIDE_VEC2);
    assert!(probe_abi::NV_PARAM_OVERRIDE_VEC3 == abi::NV_PARAM_OVERRIDE_VEC3);
    assert!(probe_abi::NV_PARAM_OVERRIDE_VEC4 == abi::NV_PARAM_OVERRIDE_VEC4);
    assert!(probe_abi::NV_PARAM_OVERRIDE_COLOR_RGBA == abi::NV_PARAM_OVERRIDE_COLOR_RGBA);
    assert!(probe_abi::NV_PARAM_OVERRIDE_I32 == abi::NV_PARAM_OVERRIDE_I32);
    assert!(probe_abi::NV_PARAM_OVERRIDE_KIND_MAX == abi::NV_PARAM_OVERRIDE_KIND_MAX);
    assert!(probe_abi::NV_SETTLED_PARAMS == abi::NV_SETTLED_PARAMS);

    // ---- Core POD structs & unions ----
    assert_layout_parity!(probe_abi::NvBufferSlice, abi::NvBufferSlice, ptr, len);
    assert_layout_parity!(probe_abi::NvStrSlice, abi::value::NvStrSlice, ptr, len);
    assert_layout_parity!(probe_abi::NvValueArray, abi::value::NvValueArray, ptr, len);
    assert_layout_parity!(probe_abi::NvValueMap, abi::value::NvValueMap, ptr, len);
    assert_union_parity!(
        probe_abi::NvValueData,
        abi::value::NvValueData,
        bool_val,
        i64_val,
        f64_val,
        str_val,
        bytes_val,
        array_val,
        map_val,
    );
    assert_layout_parity!(probe_abi::NvValue, abi::value::NvValue, tag, data);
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
    assert_field_compat::<probe_abi::NvEvent, abi::NvEvent, _, _>(
        |s| &s.timestamp_us,
        |s| &s.timestamp,
    );
    assert!(offset_of!(probe_abi::NvEvent, bytes_offset) == offset_of!(abi::NvEvent, bytes));
    assert!(offset_of!(probe_abi::NvEvent, bytes_len) == offset_of!(abi::NvEvent, bytes) + 4);
    assert_field_compat::<probe_abi::NvEvent, abi::RawEventBytes, _, _>(
        |s| &s.bytes_offset,
        |b| &b.offset,
    );
    assert_field_compat::<probe_abi::NvEvent, abi::RawEventBytes, _, _>(
        |s| &s.bytes_len,
        |b| &b.len,
    );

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

    // ---- Direct-First Hybrid FFI structs, callbacks, & vtables ----
    assert_abi_compat::<probe_abi::NvBytesSink, abi::NvBytesSink>();
    assert_abi_compat::<probe_abi::NvAsyncBytesDone, abi::NvAsyncBytesDone>();
    assert_abi_compat::<probe_abi::NvDirectCancelFn, abi::NvDirectCancelFn>();
    assert_abi_compat::<probe_abi::NvDirectGetHostOpsFn, abi::sink::NvDirectGetHostOpsFn>();
    assert_abi_compat::<probe_abi::NvDirectAllocAsyncFn, abi::sink::NvDirectAllocAsyncFn>();
    assert_abi_compat::<probe_abi::NvDirectCancelAsyncFn, abi::sink::NvDirectCancelAsyncFn>();
    assert_abi_compat::<probe_abi::NvDirectWakeFn, abi::sink::NvDirectWakeFn>();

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

    // ---- Tick-hook & publish-override structs, callbacks, & vtables ----
    assert_abi_compat::<probe_abi::NvEmitPublishOverrideFn, abi::runtime::NvEmitPublishOverrideFn>();
    assert_abi_compat::<probe_abi::NvEmitResourceOverrideFn, abi::runtime::NvEmitResourceOverrideFn>();
    assert_abi_compat::<probe_abi::NvEmitSettledOverrideFn, abi::runtime::NvEmitSettledOverrideFn>();
    assert_abi_compat::<probe_abi::NvTickHookDemandFn, abi::runtime::NvTickHookDemandFn>();
    assert_abi_compat::<probe_abi::NvTickHookCommitFn, abi::runtime::NvTickHookCommitFn>();
    assert_abi_compat::<probe_abi::NvTickHookTickFn, abi::runtime::NvTickHookTickFn>();
    assert_abi_compat::<probe_abi::NvTickHookReducedMotionFn, abi::runtime::NvTickHookReducedMotionFn>();
    assert_abi_compat::<probe_abi::NvTickHookQueryFn, abi::runtime::NvTickHookQueryFn>();
    assert_abi_compat::<probe_abi::NvTickHookCollectFn, abi::runtime::NvTickHookCollectFn>();
    assert_abi_compat::<probe_abi::NvTickHookVoidFn, abi::runtime::NvTickHookVoidFn>();
    assert_abi_compat::<probe_abi::NvTickHookLayoutFn, abi::runtime::NvTickHookLayoutFn>();
    assert_abi_compat::<probe_abi::NvTickHookScrollFn, abi::runtime::NvTickHookScrollFn>();
    assert_abi_compat::<probe_abi::NvTickHookWakeFn, abi::runtime::NvTickHookWakeFn>();
    assert_abi_compat::<probe_abi::NvTickHookBindWakerFn, abi::runtime::NvTickHookBindWakerFn>();
    assert_abi_compat::<
        probe_abi::NvTickHookCompositorAnimCapsFn,
        abi::runtime::NvTickHookCompositorAnimCapsFn,
    >();
    assert_abi_compat::<
        probe_abi::NvEmitCompositorAnimationFn,
        abi::runtime::NvEmitCompositorAnimationFn,
    >();
    assert_abi_compat::<
        probe_abi::NvTickHookCollectCompositorAnimsFn,
        abi::runtime::NvTickHookCollectCompositorAnimsFn,
    >();
    assert_abi_compat::<probe_abi::NvTickHookClockFn, abi::runtime::NvTickHookClockFn>();
    assert_abi_compat::<probe_abi::NvEmitParamOverrideFn, abi::runtime::NvEmitParamOverrideFn>();
    assert_abi_compat::<
        probe_abi::NvTickHookCollectParamOverridesFn,
        abi::runtime::NvTickHookCollectParamOverridesFn,
    >();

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
        probe_abi::NvParamOverride,
        abi::NvParamOverride,
        node_id,
        kind,
        key,
        values,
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
        collect_param_overrides,
    );
    assert!(
        probe_abi::NvTickHookVtable::EMPTY.struct_size
            == size_of::<abi::NvTickHookVtable>() as u32
    );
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

    // SAFETY: Both `NvParamOverride` structs are 32-byte POD `#[repr(C, align(8))]` types with zero padding.
    let probe_param: [u8; size_of::<abi::NvParamOverride>()] =
        unsafe { core::mem::transmute(probe_abi::NvParamOverride::EMPTY) };
    // SAFETY: Same POD guarantee for `nativeview_abi::NvParamOverride::default()`.
    let abi_param: [u8; size_of::<abi::NvParamOverride>()] =
        unsafe { core::mem::transmute(abi::NvParamOverride::default()) };
    assert_eq!(probe_param, abi_param);
}

#[cfg(not(target_arch = "wasm32"))]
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
                + std::mem::size_of::<NvParamOverride>()\n\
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
