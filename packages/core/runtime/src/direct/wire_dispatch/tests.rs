//! [`DirectWireDispatcher`] against a fake host ops table + `wire_to_direct` bridge registered in
//! the process-global registries (each test owns a unique `InterfaceId`).

use core::ffi::c_void;
use core::mem::size_of;
use std::collections::HashMap;
use std::sync::{Arc, Barrier, Mutex, MutexGuard, OnceLock};

use nativeview_abi::{
    DirectHostRegistry, DirectOpsHeader, DirectWireBridgeRegistry, HostServiceId, InterfaceId,
    NV_DIRECT_ABI_VERSION, NvAsyncBytesDone, NvModStatus, NvSurfaceToken, SurfaceId, SurfaceToken,
};

use super::{
    DirectCallId, DirectCallPolicy, DirectCallTag, DirectWireDispatchConfig, DirectWireDispatcher,
    DirectWireSink,
};
use crate::direct::DirectEventHub;

pub(super) const SCHEMA: u64 = 0x7E57_D15B_A7C4_0001;
pub(super) const M_ECHO: u32 = 1;
pub(super) const M_PENDING: u32 = 2;
pub(super) const M_START_ERROR: u32 = 3;
pub(super) const M_HUGE: u32 = 4;
pub(super) const M_CORRUPT_NULL: u32 = 5;
pub(super) const M_HOLD_START: u32 = 6;

#[repr(C)]
struct FakeOps {
    hdr: DirectOpsHeader,
}

pub(super) struct Pending {
    pub(super) on_done: NvAsyncBytesDone,
    pub(super) done_ctx: usize,
}

#[derive(Default)]
pub(super) struct BridgeLog {
    /// `(interface, internal_id)` of pending async calls.
    pub(super) pending: HashMap<(u32, u64), Pending>,
    /// `(interface, cancelled internal_id)`.
    pub(super) cancels: Vec<(u32, u64)>,
    pub(super) invocations: Vec<(u32, u32)>,
    /// Optional two-step `(entered, resume)` barriers for deterministic start-vs-cancel testing.
    pub(super) hold_barriers: HashMap<u32, (Arc<Barrier>, Arc<Barrier>)>,
}

pub(super) fn log() -> MutexGuard<'static, BridgeLog> {
    static LOG: OnceLock<Mutex<BridgeLog>> = OnceLock::new();
    LOG.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

unsafe extern "C" fn fake_bridge(
    ops: *const c_void,
    _surface: NvSurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
) -> i32 {
    // SAFETY: `ops` is a registered, leaked `FakeOps`.
    let iface = unsafe { (*ops.cast::<FakeOps>()).hdr.interface_id.0 };
    let req: &[u8] = if req_len == 0 {
        &[]
    } else {
        // SAFETY: Bridge contract: `(req_ptr, req_len)` is readable for the call.
        unsafe { core::slice::from_raw_parts(req_ptr, req_len) }
    };
    log().invocations.push((iface, method_id));
    match method_id {
        0 => {
            let id = u64::from_le_bytes(req.try_into().expect("cancel carries internal id"));
            let pending = {
                let mut l = log();
                l.cancels.push((iface, id));
                l.pending.remove(&(iface, id))
            };
            // Hosts may still report the cancelled op; the dispatcher must swallow it.
            if let Some(p) = pending {
                // SAFETY: Calling back the dispatcher's own completion function.
                unsafe {
                    (p.on_done)(
                        p.done_ctx as *mut c_void,
                        id,
                        NvModStatus::Cancelled.as_i32(),
                        core::ptr::null(),
                        0,
                    )
                };
            }
            0
        }
        M_ECHO => {
            // SAFETY: Synchronous completion with the request bytes as reply.
            unsafe { on_done(done_ctx, request_id, 0, req.as_ptr(), req.len()) };
            0
        }
        M_PENDING => {
            log().pending.insert(
                (iface, request_id),
                Pending {
                    on_done,
                    done_ctx: done_ctx as usize,
                },
            );
            0
        }
        M_START_ERROR => NvModStatus::NotFound.as_i32(),
        M_HUGE => {
            let big = [7u8; 64];
            // SAFETY: Synchronous completion with a stack buffer.
            unsafe { on_done(done_ctx, request_id, 0, big.as_ptr(), big.len()) };
            0
        }
        M_CORRUPT_NULL => {
            // SAFETY: Deliberately corrupt `(NULL, len > 0)` reply to test `sink_bytes` guard.
            unsafe { on_done(done_ctx, request_id, 0, core::ptr::null(), 16) };
            0
        }
        M_HOLD_START => {
            let barriers = log().hold_barriers.get(&iface).cloned();
            if let Some((entered, resume)) = barriers {
                entered.wait();
                resume.wait();
            }
            // Register pending op AFTER concurrent cancel ran while start was in flight.
            log().pending.insert(
                (iface, request_id),
                Pending {
                    on_done,
                    done_ctx: done_ctx as usize,
                },
            );
            0
        }
        _ => NvModStatus::Unsupported.as_i32(),
    }
}

pub(super) fn register(iface: u32) -> InterfaceId {
    let iid = InterfaceId(iface);
    let ops: &'static FakeOps = Box::leak(Box::new(FakeOps {
        hdr: DirectOpsHeader {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: size_of::<FakeOps>() as u32,
            interface_id: iid,
            reserved: 0,
            schema_hash: SCHEMA,
        },
    }));
    // SAFETY: `ops` is a leaked, aligned, fully initialized header-only ops table.
    let st = unsafe {
        DirectHostRegistry::global().register(
            iid,
            SCHEMA,
            core::ptr::from_ref(ops).cast(),
            size_of::<FakeOps>(),
        )
    };
    assert_eq!(st, NvModStatus::Ok);
    assert_eq!(
        DirectWireBridgeRegistry::global().register_wire_bridge(iid, SCHEMA, fake_bridge),
        NvModStatus::Ok
    );
    iid
}

/// Completes a pending async call of `iface` with `payload` (as the host would, later).
pub(super) fn complete_pending(iface: InterfaceId, internal_id: u64, payload: &[u8]) {
    let p = log()
        .pending
        .remove(&(iface.0, internal_id))
        .expect("pending call");
    // SAFETY: Calling back the dispatcher's own completion function.
    unsafe {
        (p.on_done)(
            p.done_ctx as *mut c_void,
            internal_id,
            0,
            payload.as_ptr(),
            payload.len(),
        )
    };
}

pub(super) fn pending_ids(iface: InterfaceId) -> Vec<u64> {
    let mut ids: Vec<u64> = log()
        .pending
        .keys()
        .filter(|k| k.0 == iface.0)
        .map(|k| k.1)
        .collect();
    ids.sort_unstable();
    ids
}

pub(super) fn cancels(iface: InterfaceId) -> Vec<u64> {
    log()
        .cancels
        .iter()
        .filter(|c| c.0 == iface.0)
        .map(|c| c.1)
        .collect()
}

pub(super) fn invocations(iface: InterfaceId) -> usize {
    log().invocations.iter().filter(|c| c.0 == iface.0).count()
}

/// `(group, service_id, event_id, payload)`.
pub(super) type EventRecord = (u64, u32, u32, Vec<u8>);

#[derive(Default)]
pub(super) struct Recorder {
    replies: Mutex<Vec<(DirectCallTag, i32, Vec<u8>)>>,
    events: Mutex<Vec<EventRecord>>,
}

impl Recorder {
    pub(super) fn replies(&self) -> Vec<(DirectCallTag, i32, Vec<u8>)> {
        self.replies.lock().unwrap().clone()
    }
    pub(super) fn events(&self) -> Vec<EventRecord> {
        self.events.lock().unwrap().clone()
    }
}

impl DirectWireSink for Recorder {
    fn on_reply(&self, tag: DirectCallTag, status: i32, payload: &[u8]) {
        self.replies
            .lock()
            .unwrap()
            .push((tag, status, payload.to_vec()));
    }
    fn on_event(
        &self,
        group: u64,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        payload: &[u8],
    ) {
        self.events
            .lock()
            .unwrap()
            .push((group, service_id.0, event_id, payload.to_vec()));
    }
}

pub(super) fn surface(raw: u32) -> SurfaceToken {
    SurfaceToken::new(SurfaceId::new(raw, 1), 1)
}

pub(super) fn dispatcher(config: DirectWireDispatchConfig) -> (DirectWireDispatcher, Arc<Recorder>) {
    let rec = Arc::new(Recorder::default());
    let sink = Arc::clone(&rec) as Arc<dyn DirectWireSink>;
    (
        DirectWireDispatcher::new(surface(40), sink, None, config),
        rec,
    )
}

pub(super) fn tag(group: u64, call_id: u64) -> DirectCallTag {
    DirectCallTag { group, call_id: DirectCallId(call_id) }
}

pub(super) const OK: i32 = 0;

#[test]
fn sync_call_replies_inline_and_releases_slot() {
    let iid = register(0x7E57_0001);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(1, 10), iid, None, M_ECHO, b"ping");
    assert_eq!(rec.replies(), [(tag(1, 10), OK, b"ping".to_vec())]);
    d.call(tag(1, 11), iid, Some(SCHEMA), M_ECHO, b"");
    assert_eq!(rec.replies()[1], (tag(1, 11), OK, Vec::new()));
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn rejected_calls_reply_with_status_and_never_reach_the_bridge() {
    struct DenyMethod(u32);
    impl DirectCallPolicy for DenyMethod {
        fn admit(&self, _: InterfaceId, method_id: u32, _: &[u8]) -> Result<(), NvModStatus> {
            if method_id == self.0 {
                Err(NvModStatus::PermissionDenied)
            } else {
                Ok(())
            }
        }
    }
    let iid = register(0x7E57_0002);
    let rec = Arc::new(Recorder::default());
    let d = DirectWireDispatcher::new(
        surface(41),
        Arc::clone(&rec) as Arc<dyn DirectWireSink>,
        Some(Arc::new(DenyMethod(M_PENDING))),
        DirectWireDispatchConfig::new(1024),
    );
    d.call(tag(1, 1), iid, None, 0, b"");
    d.call(tag(1, 2), InterfaceId(0x7E57_FFFF), None, M_ECHO, b"");
    d.call(tag(1, 3), iid, None, M_PENDING, b"");
    d.call(tag(1, 4), iid, None, M_START_ERROR, b"");
    d.call(tag(1, 5), iid, Some(SCHEMA), M_ECHO, b"ok");
    assert_eq!(
        rec.replies(),
        [
            (tag(1, 1), NvModStatus::InvalidArg.as_i32(), Vec::new()),
            (tag(1, 2), NvModStatus::Unsupported.as_i32(), Vec::new()),
            (
                tag(1, 3),
                NvModStatus::PermissionDenied.as_i32(),
                Vec::new()
            ),
            (tag(1, 4), NvModStatus::NotFound.as_i32(), Vec::new()),
            (tag(1, 5), OK, b"ok".to_vec()),
        ]
    );
    // Only the start-error and echo calls reached the bridge.
    assert_eq!(invocations(iid), 2);
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn async_call_completes_exactly_once() {
    let iid = register(0x7E57_0003);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(7, 1), iid, None, M_PENDING, b"");
    assert!(rec.replies().is_empty());
    assert_eq!(d.in_flight(), 1);
    let [id] = pending_ids(iid)[..] else {
        panic!("one pending call")
    };
    let on_done = log().pending[&(iid.0, id)].on_done;
    complete_pending(iid, id, b"done");
    assert_eq!(rec.replies(), [(tag(7, 1), OK, b"done".to_vec())]);
    assert_eq!(d.in_flight(), 0);
    // A duplicate completion for the same internal id is dropped.
    // SAFETY: Calling back the dispatcher's own completion function.
    unsafe { on_done(core::ptr::null_mut(), id, 0, b"again".as_ptr(), 5) };
    assert_eq!(rec.replies().len(), 1);
}

#[test]
fn oversized_replies_become_invalid_arg() {
    let iid = register(0x7E57_0004);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(63));
    d.call(tag(1, 1), iid, None, M_HUGE, b"");
    assert_eq!(
        rec.replies(),
        [(tag(1, 1), NvModStatus::InvalidArg.as_i32(), Vec::new())]
    );
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(64));
    d.call(tag(1, 2), iid, None, M_HUGE, b"");
    assert_eq!(rec.replies()[0].2.len(), 64);
}

#[test]
fn in_flight_cap_rejects_until_a_slot_frees() {
    let iid = register(0x7E57_0005);
    let (d, rec) = dispatcher(DirectWireDispatchConfig {
        max_in_flight: 2,
        max_reply_bytes: 1024,
    });
    d.call(tag(1, 1), iid, None, M_PENDING, b"");
    d.call(tag(1, 2), iid, None, M_PENDING, b"");
    d.call(tag(1, 3), iid, None, M_PENDING, b"");
    assert_eq!(
        rec.replies(),
        [(tag(1, 3), NvModStatus::IoError.as_i32(), Vec::new())]
    );
    assert_eq!(d.in_flight(), 2);
    // Sync calls count against the cap too while in progress, so they are rejected now as well.
    d.call(tag(1, 4), iid, None, M_ECHO, b"");
    assert_eq!(rec.replies()[1].1, NvModStatus::IoError.as_i32());
    let ids = pending_ids(iid);
    complete_pending(iid, ids[0], b"");
    d.call(tag(1, 5), iid, None, M_ECHO, b"x");
    assert_eq!(
        rec.replies().last().unwrap(),
        &(tag(1, 5), OK, b"x".to_vec())
    );
    assert_eq!(d.in_flight(), 1);
    d.shutdown();
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn cancel_by_call_and_group_targets_only_matching_calls_without_replies() {
    let iid = register(0x7E57_0006);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    let (other, other_rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(1, 100), iid, None, M_PENDING, b"");
    d.call(tag(1, 101), iid, None, M_PENDING, b"");
    d.call(tag(2, 100), iid, None, M_PENDING, b"");
    other.call(tag(1, 100), iid, None, M_PENDING, b"");
    let all = pending_ids(iid);
    assert_eq!(all.len(), 4);

    // `call_id` 100 exists in two groups of `d` and in `other`: only `d`'s two are cancelled.
    assert_eq!(d.cancel_call(100), 2);
    let mut got_cancels = cancels(iid);
    got_cancels.sort_unstable();
    assert_eq!(got_cancels, [all[0], all[2]]);
    assert_eq!(d.in_flight(), 1);
    assert_eq!(other.in_flight(), 1);
    assert_eq!(d.cancel_call(100), 0);

    assert_eq!(d.cancel_group(2), 0);
    assert_eq!(d.cancel_group(1), 1);
    let mut got_cancels = cancels(iid);
    got_cancels.sort_unstable();
    assert_eq!(got_cancels, [all[0], all[1], all[2]]);
    assert_eq!(d.in_flight(), 0);
    // Cancelled calls never reply, even though the fake host reported `Cancelled`.
    assert!(rec.replies().is_empty());

    complete_pending(iid, all[3], b"other");
    assert_eq!(other_rec.replies(), [(tag(1, 100), OK, b"other".to_vec())]);
}

#[test]
fn shutdown_and_drop_cancel_everything_and_drop_later_calls() {
    let iid = register(0x7E57_0007);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(1, 1), iid, None, M_PENDING, b"");
    d.call(tag(2, 2), iid, None, M_PENDING, b"");
    d.shutdown();
    assert!(d.is_stopped());
    assert_eq!(cancels(iid).len(), 2);
    assert_eq!(d.in_flight(), 0);
    d.call(tag(3, 3), iid, None, M_ECHO, b"late");
    assert!(rec.replies().is_empty());
    d.shutdown();

    let (d2, _) = dispatcher(DirectWireDispatchConfig::new(1024));
    d2.call(tag(1, 9), iid, None, M_PENDING, b"");
    let id = *pending_ids(iid).last().unwrap();
    drop(d2);
    assert!(cancels(iid).contains(&id));
}

#[test]
fn events_forward_for_own_surface_and_broadcasts_until_stopped() {
    let hub = DirectEventHub::global();
    let svc = HostServiceId(0x7E57_0008);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.observe_events(5);
    let _ = hub.emit(surface(40), svc, 1, 0, b"mine");
    let _ = hub.emit(SurfaceToken::NULL, svc, 2, 0, b"all");
    let _ = hub.emit(surface(77), svc, 3, 0, b"theirs");
    // Re-observing replaces the old observer: no duplicate delivery, new group tag.
    d.observe_events(6);
    let _ = hub.emit(surface(40), svc, 4, 0, b"");
    d.stop_observing_events();
    let _ = hub.emit(surface(40), svc, 5, 0, b"");
    d.observe_events(7);
    d.shutdown();
    d.observe_events(8);
    let _ = hub.emit(surface(40), svc, 6, 0, b"");
    let ours: Vec<_> = rec.events().into_iter().filter(|e| e.1 == svc.0).collect();
    assert_eq!(
        ours,
        [
            (5, svc.0, 1, b"mine".to_vec()),
            (5, svc.0, 2, b"all".to_vec()),
            (6, svc.0, 4, Vec::new()),
        ]
    );
}
