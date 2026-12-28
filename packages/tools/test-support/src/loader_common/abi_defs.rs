use std::ffi::c_void;

pub const NV_IFACE_SURFACE: u32 = 8;
pub const NV_IFACE_LAYOUT: u32 = 2;
pub const NV_IFACE_COMPONENT: u32 = 3;
pub const NV_IFACE_DEV: u32 = 4;
pub const NV_IFACE_HOST: u32 = 5;
pub const NV_IFACE_DIRECT_HOST: u32 = 6;
pub const NV_IFACE_POINTER: u32 = 7;
pub const NV_IFACE_FRAME: u32 = 9;
pub const NV_IFACE_TICK_HOOKS: u32 = 10;

pub const NV_DIRECT_ABI_VERSION: u32 = 1;

pub const NV_TICK_DEMAND_IDLE: u32 = 0;
pub const NV_TICK_DEMAND_NEXT_FRAME: u32 = 1;
pub const NV_TICK_DEMAND_AFTER_MS: u32 = 2;

pub const NV_OVERRIDE_BACKGROUND: u32 = 1 << 0;
pub const NV_OVERRIDE_BORDER_COLOR: u32 = 1 << 1;
pub const NV_OVERRIDE_BORDER_RADIUS: u32 = 1 << 2;
pub const NV_OVERRIDE_OPACITY: u32 = 1 << 3;
pub const NV_OVERRIDE_TEXT_COLOR: u32 = 1 << 4;
pub const NV_OVERRIDE_TRANSFORM: u32 = 1 << 5;
pub const NV_OVERRIDE_RECT: u32 = 1 << 6;
pub const NV_OVERRIDE_TRANSLATE_X: u32 = 1 << 7;
pub const NV_OVERRIDE_TRANSLATE_Y: u32 = 1 << 8;
pub const NV_OVERRIDE_SCALE_X: u32 = 1 << 9;
pub const NV_OVERRIDE_SCALE_Y: u32 = 1 << 10;
pub const NV_OVERRIDE_ROTATE_DEG: u32 = 1 << 11;
pub const NV_OVERRIDE_TOP_LAYER_PROMOTE: u32 = 1 << 12;
pub const NV_OVERRIDE_CLIP_RECT: u32 = 1 << 13;
pub const NV_OVERRIDE_RESOURCES: u32 = 1 << 14;
pub const NV_OVERRIDE_ROTATE_X: u32 = 1 << 15;
pub const NV_OVERRIDE_ROTATE_Y: u32 = 1 << 16;
pub const NV_OVERRIDE_TRANSLATE_Z: u32 = 1 << 17;
pub const NV_OVERRIDE_PERSPECTIVE: u32 = 1 << 18;
pub const NV_OVERRIDE_SKEW_X: u32 = 1 << 19;
pub const NV_OVERRIDE_SKEW_Y: u32 = 1 << 20;
pub const NV_OVERRIDE_MIX_BLEND_MODE: u32 = 1 << 21;

pub const NV_PARAM_OVERRIDE_F32: u32 = 0;
pub const NV_PARAM_OVERRIDE_VEC2: u32 = 1;
pub const NV_PARAM_OVERRIDE_VEC3: u32 = 2;
pub const NV_PARAM_OVERRIDE_VEC4: u32 = 3;
pub const NV_PARAM_OVERRIDE_COLOR_RGBA: u32 = 4;
pub const NV_PARAM_OVERRIDE_I32: u32 = 5;
pub const NV_PARAM_OVERRIDE_KIND_MAX: u32 = 5;
pub const NV_SETTLED_PARAMS: u32 = 1 << 4;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvBufferSlice {
    pub ptr: *const u8,
    pub len: usize,
}

impl NvBufferSlice {
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvStrSlice {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvValueArray {
    pub ptr: *const NvValue,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvValueMap {
    pub ptr: *const NvMapEntry,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union NvValueData {
    pub bool_val: u8,
    pub i64_val: i64,
    pub f64_val: f64,
    pub str_val: NvStrSlice,
    pub bytes_val: NvBufferSlice,
    pub array_val: NvValueArray,
    pub map_val: NvValueMap,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvValue {
    pub tag: u32,
    pub data: NvValueData,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvMapEntry {
    pub key: NvStrSlice,
    pub value: NvValue,
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct NvEvent {
    pub timestamp_us: u64,
    pub table: u64,
    pub surface: u32,
    pub node: u32,
    pub event: u32,
    pub flags: u32,
    pub payload: [u32; 6],
    pub bytes_offset: u32,
    pub bytes_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvEventBatch {
    pub events: *const NvEvent,
    pub bytes: *const u8,
    pub event_count: u32,
    pub bytes_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvSizeConstraints {
    pub min_w: f32,
    pub min_h: f32,
    pub max_w: f32,
    pub max_h: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvIntrinsicSize {
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvPointerCaptureRequest {
    pub node: u32,
    pub id: u32,
    pub kind: u8,
    pub capture: u8,
    pub _pad: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvSurfaceApi {
    pub create: unsafe extern "C" fn(u32) -> *mut c_void,
    pub destroy: unsafe extern "C" fn(*mut c_void),
    pub render: unsafe extern "C" fn(*mut c_void, u64) -> NvBufferSlice,
    pub dispatch_events: unsafe extern "C" fn(*mut c_void, NvEventBatch) -> u32,
    pub poll_work: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub set_wake_callback: Option<
        unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    >,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvLayoutApi {
    pub measure: unsafe extern "C" fn(*mut c_void, NvSizeConstraints) -> NvIntrinsicSize,
    pub hit_test: unsafe extern "C" fn(*mut c_void, f32, f32, u8) -> u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvComponentApi {
    pub set_props: unsafe extern "C" fn(*mut c_void, *const NvMapEntry, u32) -> u32,
    pub drain_emitted_events: unsafe extern "C" fn(*mut c_void) -> NvEventBatch,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvDevApi {
    pub apply_hot_patch: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
    pub snapshot_state: unsafe extern "C" fn(*mut c_void) -> NvBufferSlice,
    pub restore_state: unsafe extern "C" fn(*mut c_void, NvBufferSlice),
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvHostCallbacks {
    pub host_ctx: *mut c_void,
    pub invoke: Option<
        unsafe extern "C" fn(
            *mut c_void,
            u32,
            u32,
            u64,
            NvBufferSlice,
            *mut u8,
            usize,
            *mut usize,
        ) -> i32,
    >,
    pub channel_publish: Option<unsafe extern "C" fn(*mut c_void, u32, u32, NvBufferSlice) -> i32>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvHostApi {
    pub bind_host: unsafe extern "C" fn(*mut c_void, *const NvHostCallbacks),
    pub dispatch_host_events: unsafe extern "C" fn(*mut c_void, NvBufferSlice) -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvPointerApi {
    pub drain_capture_requests:
        unsafe extern "C" fn(*mut c_void, *mut NvPointerCaptureRequest, u32) -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvFrameApi {
    pub tick: unsafe extern "C" fn(*mut c_void, u64) -> u32,
    pub demand: unsafe extern "C" fn(*mut c_void, u64, *mut u32) -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvSurfaceToken {
    pub surface_id: u32,
    pub reload_gen: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvDirectOpsHeader {
    pub abi_version: u32,
    pub struct_size: u32,
    pub interface_id: u32,
    pub reserved: u32,
    pub schema_hash: u64,
}

pub type NvBytesSink = unsafe extern "C" fn(*mut c_void, *const u8, usize);
pub type NvAsyncBytesDone = unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize);
pub type NvDirectCancelFn = unsafe extern "C" fn(*mut c_void, NvSurfaceToken, u64);
pub type NvDirectGetHostOpsFn = unsafe extern "C" fn(*mut c_void, u32, u64, usize) -> *const c_void;
pub type NvDirectAllocAsyncFn = unsafe extern "C" fn(
    *mut c_void,
    NvSurfaceToken,
    u64,
    Option<NvDirectCancelFn>,
    *mut c_void,
) -> u64;
pub type NvDirectCancelAsyncFn = unsafe extern "C" fn(*mut c_void, u64) -> i32;
pub type NvDirectWakeFn = unsafe extern "C" fn(*mut c_void);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvDirectHostEnv {
    pub abi_version: u32,
    pub struct_size: u32,
    pub surface: NvSurfaceToken,
    pub env_ctx: *mut c_void,
    pub get_host_ops: Option<NvDirectGetHostOpsFn>,
    pub alloc_async_slot: Option<NvDirectAllocAsyncFn>,
    pub cancel_async_slot: Option<NvDirectCancelAsyncFn>,
    pub async_done: Option<NvAsyncBytesDone>,
    pub wake: Option<NvDirectWakeFn>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvDirectHostApi {
    pub bind_direct_host: unsafe extern "C" fn(*mut c_void, *const NvDirectHostEnv),
    pub dispatch_direct_completion:
        unsafe extern "C" fn(*mut c_void, u64, i32, *const u8, usize) -> u32,
    pub dispatch_direct_event:
        unsafe extern "C" fn(*mut c_void, u32, u32, u32, *const u8, usize) -> u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvPublishOverride {
    pub node_id: u32,
    pub mask: u32,
    pub background: u32,
    pub border_color: u32,
    pub border_radius: f32,
    pub opacity: f32,
    pub text_color: u32,
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotate_deg: f32,
    pub origin_x: f32,
    pub origin_y: f32,
    pub rect_x: f32,
    pub rect_y: f32,
    pub rect_width: f32,
    pub rect_height: f32,
    pub clip_x: f32,
    pub clip_y: f32,
    pub clip_width: f32,
    pub clip_height: f32,
    pub clip_radius: f32,
    pub rotate_x: f32,
    pub rotate_y: f32,
    pub translate_z: f32,
    pub perspective: f32,
    pub perspective_origin_x: f32,
    pub perspective_origin_y: f32,
    pub transform_flags: u32,
    pub skew_x: f32,
    pub skew_y: f32,
}

impl NvPublishOverride {
    pub const EMPTY: Self = Self {
        node_id: 0,
        mask: 0,
        background: 0,
        border_color: 0,
        border_radius: 0.0,
        opacity: 0.0,
        text_color: 0,
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 0.0,
        scale_y: 0.0,
        rotate_deg: 0.0,
        origin_x: 0.0,
        origin_y: 0.0,
        rect_x: 0.0,
        rect_y: 0.0,
        rect_width: 0.0,
        rect_height: 0.0,
        clip_x: 0.0,
        clip_y: 0.0,
        clip_width: 0.0,
        clip_height: 0.0,
        clip_radius: 0.0,
        rotate_x: 0.0,
        rotate_y: 0.0,
        translate_z: 0.0,
        perspective: 0.0,
        perspective_origin_x: 0.0,
        perspective_origin_y: 0.0,
        transform_flags: 0,
        skew_x: 0.0,
        skew_y: 0.0,
    };
}

pub type NvEmitPublishOverrideFn = unsafe extern "C" fn(*mut c_void, *const NvPublishOverride);
pub type NvEmitResourceOverrideFn = unsafe extern "C" fn(*mut c_void, u32, u32, u64, *const u32, u32);
pub type NvEmitSettledOverrideFn = unsafe extern "C" fn(*mut c_void, u32, u32);
pub type NvTickHookDemandFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> u32;
pub type NvTickHookCommitFn = unsafe extern "C" fn(*mut c_void, *const c_void, *mut u32) -> u32;
pub type NvTickHookTickFn = unsafe extern "C" fn(*mut c_void, f32, u64, *mut u32) -> u32;
pub type NvTickHookReducedMotionFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
pub type NvTickHookQueryFn = unsafe extern "C" fn(*mut c_void) -> u32;
pub type NvTickHookCollectFn = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    NvEmitPublishOverrideFn,
    NvEmitResourceOverrideFn,
    NvEmitSettledOverrideFn,
);
pub type NvTickHookVoidFn = unsafe extern "C" fn(*mut c_void);
pub type NvTickHookLayoutFn =
    unsafe extern "C" fn(*mut c_void, *const c_void, *const u8, u32, u32, *mut u32) -> u32;
pub type NvTickHookScrollFn =
    unsafe extern "C" fn(*mut c_void, *const c_void, u32, *const c_void, u32, *mut u32) -> u32;
pub type NvTickHookWakeFn = unsafe extern "C" fn(*mut c_void);
pub type NvTickHookBindWakerFn = unsafe extern "C" fn(*mut c_void, NvTickHookWakeFn, *mut c_void);
pub type NvTickHookCompositorAnimCapsFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> u32;
pub type NvEmitCompositorAnimationFn =
    unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void, u32);
pub type NvTickHookCollectCompositorAnimsFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, NvEmitCompositorAnimationFn);
pub type NvTickHookClockFn = unsafe extern "C" fn(*mut c_void, u64);

#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct NvParamOverride {
    pub node_id: u32,
    pub kind: u32,
    pub key: u64,
    pub values: [f32; 4],
}

impl NvParamOverride {
    pub const EMPTY: Self = Self {
        node_id: 0,
        kind: 0,
        key: 0,
        values: [0.0; 4],
    };
}

pub type NvEmitParamOverrideFn = unsafe extern "C" fn(*mut c_void, *const NvParamOverride);
pub type NvTickHookCollectParamOverridesFn =
    unsafe extern "C" fn(*mut c_void, *mut c_void, NvEmitParamOverrideFn);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvTickHookVtable {
    pub struct_size: u32,
    pub priority: i32,
    pub demand: Option<NvTickHookDemandFn>,
    pub on_commit: Option<NvTickHookCommitFn>,
    pub tick: Option<NvTickHookTickFn>,
    pub set_reduced_motion: Option<NvTickHookReducedMotionFn>,
    pub has_publish_overrides: Option<NvTickHookQueryFn>,
    pub take_publish_dirty: Option<NvTickHookQueryFn>,
    pub collect_publish_overrides: Option<NvTickHookCollectFn>,
    pub on_scene_reset: Option<NvTickHookVoidFn>,
    pub destroy: Option<NvTickHookVoidFn>,
    pub on_layout: Option<NvTickHookLayoutFn>,
    pub on_scroll: Option<NvTickHookScrollFn>,
    pub bind_waker: Option<NvTickHookBindWakerFn>,
    pub set_compositor_anim_caps: Option<NvTickHookCompositorAnimCapsFn>,
    pub collect_compositor_animations: Option<NvTickHookCollectCompositorAnimsFn>,
    pub on_clock: Option<NvTickHookClockFn>,
    pub collect_param_overrides: Option<NvTickHookCollectParamOverridesFn>,
}

impl NvTickHookVtable {
    pub const EMPTY: Self = Self {
        struct_size: std::mem::size_of::<Self>() as u32,
        priority: 0,
        demand: None,
        on_commit: None,
        tick: None,
        set_reduced_motion: None,
        has_publish_overrides: None,
        take_publish_dirty: None,
        collect_publish_overrides: None,
        on_scene_reset: None,
        destroy: None,
        on_layout: None,
        on_scroll: None,
        bind_waker: None,
        set_compositor_anim_caps: None,
        collect_compositor_animations: None,
        on_clock: None,
        collect_param_overrides: None,
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvTickHookRegistrar {
    pub ctx: *mut c_void,
    pub add: unsafe extern "C" fn(*mut c_void, *const NvTickHookVtable, *mut c_void) -> i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NvTickHooksApi {
    pub install: unsafe extern "C" fn(*mut c_void, *const NvTickHookRegistrar),
}
