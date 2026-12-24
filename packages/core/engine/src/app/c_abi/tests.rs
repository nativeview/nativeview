use std::cell::RefCell;

use nativeview_abi::{InterfaceId, NvBytesSink, NvDirectHostEnv, NvEventBatch, NvHostCallbacks};

use super::*;

thread_local! {
    static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn log(ev: &'static str) {
    LOG.with(|l| l.borrow_mut().push(ev));
}

fn take_log() -> Vec<&'static str> {
    LOG.with(|l| core::mem::take(&mut *l.borrow_mut()))
}

unsafe extern "C" fn null_get_iface(_id: InterfaceId) -> *const c_void {
    core::ptr::null()
}

unsafe extern "C" fn create_null(_: SurfaceId) -> NvAppHandle {
    core::ptr::null_mut()
}
unsafe extern "C" fn noop_destroy(_: NvAppHandle) {}
unsafe extern "C" fn noop_render(_: NvAppHandle, _: FrameId) -> NvBufferSlice {
    NvBufferSlice::EMPTY
}
unsafe extern "C" fn noop_dispatch(_: NvAppHandle, _: NvEventBatch) -> u32 {
    0
}

static NULL_HANDLE_SURFACE: NvSurfaceApi = NvSurfaceApi {
    create: create_null,
    destroy: noop_destroy,
    render: noop_render,
    dispatch_events: noop_dispatch,
    poll_work: None,
    set_wake_callback: None,
};

unsafe extern "C" fn null_handle_get_iface(id: InterfaceId) -> *const c_void {
    if id == NV_IFACE_SURFACE {
        (&raw const NULL_HANDLE_SURFACE).cast()
    } else {
        core::ptr::null()
    }
}

unsafe extern "C" fn log_create(_: SurfaceId) -> NvAppHandle {
    Box::into_raw(Box::new(1u8)).cast()
}
unsafe extern "C" fn log_destroy(h: NvAppHandle) {
    log("destroy");
    if !h.is_null() {
        // SAFETY: Allocated by `log_create`.
        drop(unsafe { Box::from_raw(h.cast::<u8>()) });
    }
}
unsafe extern "C" fn log_set_wake(
    _: NvAppHandle,
    cb: Option<NvSurfaceWakeFn>,
    _: *mut c_void,
) {
    log(if cb.is_some() { "wake_set" } else { "wake_clear" });
}
unsafe extern "C" fn log_bind_host(_: NvAppHandle, cb: *const NvHostCallbacks) {
    log(if cb.is_null() { "host_unbind" } else { "host_bind" });
}
unsafe extern "C" fn log_dispatch_host(_: NvAppHandle, _: NvBufferSlice) -> u32 {
    log("host_dispatch");
    1
}
unsafe extern "C" fn log_bind_direct(_: NvAppHandle, env: *const NvDirectHostEnv) {
    log(if env.is_null() { "direct_unbind" } else { "direct_bind" });
}
unsafe extern "C" fn log_dispatch_direct_done(
    _: NvAppHandle,
    _: u64,
    _: i32,
    _: *const u8,
    _: usize,
) -> u32 {
    0
}
unsafe extern "C" fn log_dispatch_direct_ev(
    _: NvAppHandle,
    _: HostServiceId,
    _: u32,
    _: u32,
    _: *const u8,
    _: usize,
) -> u32 {
    0
}
unsafe extern "C" fn log_set_props(
    _: NvAppHandle,
    entries: *const NvMapEntry,
    count: u32,
) -> u32 {
    if count == 0 {
        assert!(entries.is_null(), "empty props must pass NULL pointer across FFI");
    }
    1
}
unsafe extern "C" fn log_drain_emitted(_: NvAppHandle) -> NvEventBatch {
    NvEventBatch::EMPTY
}
unsafe extern "C" fn log_apply_patch(_: NvAppHandle, _: NvBufferSlice) -> u32 {
    1
}
unsafe extern "C" fn log_snapshot(_: NvAppHandle) -> NvBufferSlice {
    NvBufferSlice::EMPTY
}
unsafe extern "C" fn log_restore(_: NvAppHandle, slice: NvBufferSlice) {
    log(if slice.len == 0 { "restore_empty" } else { "restore_nonempty" });
}

static LOG_SURFACE: NvSurfaceApi = NvSurfaceApi {
    create: log_create,
    destroy: log_destroy,
    render: noop_render,
    dispatch_events: noop_dispatch,
    poll_work: None,
    set_wake_callback: Some(log_set_wake),
};
static LOG_HOST: NvHostApi = NvHostApi {
    bind_host: log_bind_host,
    dispatch_host_events: log_dispatch_host,
};
static LOG_DIRECT: NvDirectHostApi = NvDirectHostApi {
    bind_direct_host: log_bind_direct,
    dispatch_direct_completion: log_dispatch_direct_done,
    dispatch_direct_event: log_dispatch_direct_ev,
};
static LOG_COMPONENT: NvComponentApi = NvComponentApi {
    set_props: log_set_props,
    drain_emitted_events: log_drain_emitted,
};
/// Replies with the query reversed; to an empty query with two replies, against the contract.
unsafe extern "C" fn reverse(_: NvAppHandle, query: NvBufferSlice, sink: NvBytesSink, ctx: *mut c_void) {
    // SAFETY: The host passes a readable query and a sink that is valid for this call.
    unsafe {
        let reply: Vec<u8> = query.as_slice().iter().rev().copied().collect();
        nativeview_abi::invoke_bytes_sink(Some(sink), ctx, &reply);
        if query.len == 0 {
            nativeview_abi::invoke_bytes_sink(Some(sink), ctx, b"again");
        }
    }
}
static INSPECT: NvInspectApi = NvInspectApi { inspect: reverse };

unsafe extern "C" fn inspect_get_iface(id: InterfaceId) -> *const c_void {
    match id {
        NV_IFACE_INSPECT => (&raw const INSPECT).cast(),
        // SAFETY: Same contract as this function.
        _ => unsafe { log_get_iface(id) },
    }
}

static LOG_DEV: NvDevApi = NvDevApi {
    apply_hot_patch: log_apply_patch,
    snapshot_state: log_snapshot,
    restore_state: log_restore,
};

unsafe extern "C" fn log_get_iface(id: InterfaceId) -> *const c_void {
    match id {
        NV_IFACE_SURFACE => (&raw const LOG_SURFACE).cast(),
        NV_IFACE_HOST => (&raw const LOG_HOST).cast(),
        NV_IFACE_DIRECT_HOST => (&raw const LOG_DIRECT).cast(),
        NV_IFACE_COMPONENT => (&raw const LOG_COMPONENT).cast(),
        NV_IFACE_DEV => (&raw const LOG_DEV).cast(),
        _ => core::ptr::null(),
    }
}

unsafe extern "C" fn dummy_wake(_: *mut c_void) {}

#[test]
fn errors_on_missing_surface_and_null_handle() {
    // SAFETY: Static test `nv_get_interface` entry points.
    unsafe {
        assert!(matches!(
            CAbiAppInstance::from_get_interface(null_get_iface, SurfaceId::ROOT),
            Err(CAbiAppError::MissingSurfaceInterface)
        ));
        assert!(matches!(
            CAbiAppInstance::from_get_interface(null_handle_get_iface, SurfaceId::ROOT),
            Err(CAbiAppError::NullHandle)
        ));
    }
}

#[test]
fn a_module_answers_developer_tools_when_it_exports_the_interface() {
    let app = |get_iface| {
        CAbiAppInstance::from_module_with_state(
            NvAppModule::from_get_interface(get_iface),
            SurfaceId::ROOT,
            None,
        )
        .expect("instantiate app")
    };
    assert_eq!(app(inspect_get_iface).inspect(b"abc"), b"cba");
    assert_eq!(app(inspect_get_iface).inspect(b""), b"", "a second reply is no reply");
    assert_eq!(app(log_get_iface).inspect(b"abc"), b"", "a module without the interface");
    let _ = take_log();
}

#[test]
fn drop_order_clears_wake_and_unbinds_hosts_before_destroy() {
    let _ = take_log();
    let module = NvAppModule::from_get_interface(log_get_iface);
    let mut inst =
        CAbiAppInstance::from_module_with_state(module, SurfaceId::ROOT, Some(b"snap"))
            .expect("instantiate log app");

    // Empty props must pass NULL pointer; empty host batch short-circuits without FFI.
    assert_eq!(inst.set_props(&[]), Ok(true));
    assert!(!inst.dispatch_host_events(&[]));
    assert!(inst.dispatch_host_events(b"payload"));

    // SAFETY: `dummy_wake` does not dereference `ctx`.
    assert!(unsafe { inst.set_wake_callback(Some(dummy_wake), core::ptr::null_mut()) });
    assert!(inst.bind_host(Some(NvHostCallbacks {
        host_ctx: core::ptr::null_mut(),
        invoke: None,
        channel_publish: None,
    })));
    assert!(inst.bind_direct_host(Some(NvDirectHostEnv::EMPTY)));

    drop(inst);
    assert_eq!(
        take_log(),
        vec![
            "restore_nonempty",
            "host_dispatch",
            "wake_set",
            "host_bind",
            "direct_bind",
            "wake_clear",
            "direct_unbind",
            "host_unbind",
            "destroy",
        ]
    );
}

#[test]
fn explicit_unbind_avoids_double_unbind_on_drop() {
    let _ = take_log();
    let module = NvAppModule::from_get_interface(log_get_iface);
    let mut inst = CAbiAppInstance::from_module_with_state(module, SurfaceId::ROOT, Some(&[]))
        .expect("instantiate log app");
    assert!(inst.bind_host(Some(NvHostCallbacks {
        host_ctx: core::ptr::null_mut(),
        invoke: None,
        channel_publish: None,
    })));
    assert!(inst.bind_host(None));
    drop(inst);
    assert_eq!(take_log(), vec!["host_bind", "host_unbind", "destroy"]);
}
