//! Hardening & concurrency tests for [`DirectWireDispatcher`]: panic boundary isolation,
//! `schema_hash` verification, inline `call_sync`, `reload_gen` isolation on `SurfaceId::ROOT`,
//! post-shutdown rejection, start-vs-cancel races, corrupt `(NULL, len > 0)` replies, and
//! concurrent `call` / `cancel` / `observe_events` stress.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use nativeview_abi::{HostServiceId, InterfaceId, NvModStatus, SurfaceId, SurfaceToken};

use super::tests::{
    M_CORRUPT_NULL, M_ECHO, M_HOLD_START, M_HUGE, M_PENDING, M_START_ERROR, OK, Recorder, SCHEMA,
    cancels, dispatcher, invocations, log, pending_ids, register, surface, tag,
};
use super::{
    DirectCallPolicy, DirectCallTag, DirectWireDispatchConfig, DirectWireDispatcher, DirectWireSink,
};
use crate::direct::DirectEventHub;

#[test]
fn panicking_sink_is_caught_inside_extern_c_callback() {
    struct PanickingSink;
    impl DirectWireSink for PanickingSink {
        fn on_reply(&self, _: DirectCallTag, _: i32, _: &[u8]) {
            panic!("intentional sink panic inside on_call_done");
        }
        fn on_event(&self, _: u64, _: HostServiceId, _: u32, _: u32, _: &[u8]) {}
    }
    let iid = register(0x7E57_0010);
    let d = DirectWireDispatcher::new(
        surface(50),
        Arc::new(PanickingSink),
        None,
        DirectWireDispatchConfig::new(1024),
    );
    // Must not abort the process when `PanickingSink::on_reply` panics inside `on_call_done`.
    d.call(tag(1, 1), iid, Some(SCHEMA), M_ECHO, b"boom");
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn schema_hash_mismatch_rejected_before_bridge_on_call_and_call_sync() {
    let iid = register(0x7E57_0011);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(1, 1), iid, Some(SCHEMA ^ 1), M_ECHO, b"nope");
    assert_eq!(
        rec.replies(),
        [(tag(1, 1), NvModStatus::SchemaMismatch.as_i32(), Vec::new())]
    );
    let sync_res = d.call_sync(iid, Some(SCHEMA ^ 1), M_ECHO, b"nope", |st, bytes| {
        (st, bytes.to_vec())
    });
    assert_eq!(sync_res, (NvModStatus::SchemaMismatch.as_i32(), Vec::new()));
    assert_eq!(invocations(iid), 0);

    // Matching hash succeeds on both paths.
    let ok = d.call_sync(iid, Some(SCHEMA), M_ECHO, b"yes", |st, bytes| {
        (st, bytes.to_vec())
    });
    assert_eq!(ok, (OK, b"yes".to_vec()));
    assert_eq!(invocations(iid), 1);
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn call_sync_inline_handles_ok_errors_oversize_corrupt_async_and_panic() {
    let iid = register(0x7E57_0012);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(63));

    // Inline zero-copy echo never touches the shared sink.
    let (st, payload) = d.call_sync(iid, Some(SCHEMA), M_ECHO, b"inline", |s, b| {
        (s, b.to_vec())
    });
    assert_eq!((st, payload), (OK, b"inline".to_vec()));
    assert!(rec.replies().is_empty());

    // Method 0 -> InvalidArg, unknown interface -> Unsupported, start error -> NotFound.
    assert_eq!(
        d.call_sync(iid, None, 0, b"", |s, _| s),
        NvModStatus::InvalidArg.as_i32()
    );
    assert_eq!(
        d.call_sync(InterfaceId(0x7E57_FFFE), None, M_ECHO, b"", |s, _| s),
        NvModStatus::Unsupported.as_i32()
    );
    assert_eq!(
        d.call_sync(iid, None, M_START_ERROR, b"", |s, _| s),
        NvModStatus::NotFound.as_i32()
    );

    // Oversized reply -> InvalidArg; corrupt (NULL, len > 0) -> Codec.
    assert_eq!(
        d.call_sync(iid, None, M_HUGE, b"", |s, b| (s, b.len())),
        (NvModStatus::InvalidArg.as_i32(), 0)
    );
    assert_eq!(
        d.call_sync(iid, None, M_CORRUPT_NULL, b"", |s, b| (s, b.len())),
        (NvModStatus::Codec.as_i32(), 0)
    );

    // Bridge trying to complete asynchronously on `call_sync` is rejected and cancelled immediately.
    let async_res = d.call_sync(iid, None, M_PENDING, b"", |s, b| (s, b.len()));
    assert_eq!(async_res, (NvModStatus::Unsupported.as_i32(), 0));
    assert_eq!(cancels(iid).len(), 1);
    assert!(pending_ids(iid).is_empty());
    assert_eq!(d.in_flight(), 0);

    // Panicking inline callback safely unwinds in Rust AFTER leaving `extern "C"`.
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        d.call_sync(iid, None, M_ECHO, b"p", |_, _| -> () {
            panic!("inline sync callback panic");
        });
    }));
    assert!(caught.is_err());
    assert_eq!(d.in_flight(), 0);

    // Stopped dispatcher returns Cancelled without consulting bridge.
    let before = invocations(iid);
    d.shutdown();
    assert_eq!(
        d.call_sync(iid, Some(SCHEMA), M_ECHO, b"after", |s, b| (s, b.len())),
        (NvModStatus::Cancelled.as_i32(), 0)
    );
    assert_eq!(invocations(iid), before);
}

#[test]
fn corrupt_null_len_reply_maps_to_codec_on_async_call() {
    let iid = register(0x7E57_0013);
    let (d, rec) = dispatcher(DirectWireDispatchConfig::new(1024));
    d.call(tag(9, 1), iid, None, M_CORRUPT_NULL, b"");
    assert_eq!(
        rec.replies(),
        [(tag(9, 1), NvModStatus::Codec.as_i32(), Vec::new())]
    );
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn post_shutdown_rejected_calls_skip_policy_and_emit_no_replies() {
    struct CountingPolicy(Arc<AtomicUsize>);
    impl DirectCallPolicy for CountingPolicy {
        fn admit(&self, _: InterfaceId, _: u32, _: &[u8]) -> Result<(), NvModStatus> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err(NvModStatus::PermissionDenied)
        }
    }
    let iid = register(0x7E57_0014);
    let hits = Arc::new(AtomicUsize::new(0));
    let rec = Arc::new(Recorder::default());
    let d = DirectWireDispatcher::new(
        surface(54),
        Arc::clone(&rec) as Arc<dyn DirectWireSink>,
        Some(Arc::new(CountingPolicy(Arc::clone(&hits)))),
        DirectWireDispatchConfig::new(1024),
    );
    d.shutdown();

    // Every error path (method 0, policy deny, unknown iface, schema mismatch, echo) must be
    // dropped immediately after shutdown with zero policy calls and zero sink replies.
    d.call(tag(1, 1), iid, None, 0, b"");
    d.call(tag(1, 2), iid, None, M_ECHO, b"");
    d.call(tag(1, 3), InterfaceId(0x7E57_FFFD), None, M_ECHO, b"");
    d.call(tag(1, 4), iid, Some(SCHEMA ^ 7), M_ECHO, b"");
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert!(rec.replies().is_empty());
    assert_eq!(invocations(iid), 0);

    // `call_sync` also skips policy when stopped.
    assert_eq!(
        d.call_sync(iid, None, M_ECHO, b"", |s, _| s),
        NvModStatus::Cancelled.as_i32()
    );
    assert_eq!(hits.load(Ordering::Relaxed), 0);
}

#[test]
fn observe_events_isolates_reload_gen_on_shared_surface_id_root() {
    let hub = DirectEventHub::global();
    let svc = HostServiceId(0x7E57_0015);
    let tok_gen1 = SurfaceToken::new(SurfaceId::ROOT, 101);
    let tok_gen2 = SurfaceToken::new(SurfaceId::ROOT, 202);
    let tok_any_gen = SurfaceToken::new(SurfaceId::ROOT, 0);

    let rec1 = Arc::new(Recorder::default());
    let rec2 = Arc::new(Recorder::default());
    let d1 = DirectWireDispatcher::new(
        tok_gen1,
        Arc::clone(&rec1) as Arc<dyn DirectWireSink>,
        None,
        DirectWireDispatchConfig::new(1024),
    );
    let d2 = DirectWireDispatcher::new(
        tok_gen2,
        Arc::clone(&rec2) as Arc<dyn DirectWireSink>,
        None,
        DirectWireDispatchConfig::new(1024),
    );
    d1.observe_events(1);
    d2.observe_events(2);

    let _ = hub.emit(tok_gen1, svc, 1, 0, b"only-g1");
    let _ = hub.emit(tok_gen2, svc, 2, 0, b"only-g2");
    let _ = hub.emit(tok_any_gen, svc, 3, 0, b"root-any-gen");
    let _ = hub.emit(SurfaceToken::NULL, svc, 4, 0, b"broadcast");

    d1.shutdown();
    d2.shutdown();

    let evs1: Vec<_> = rec1
        .events()
        .into_iter()
        .filter(|e| e.1 == svc.0)
        .collect();
    let evs2: Vec<_> = rec2
        .events()
        .into_iter()
        .filter(|e| e.1 == svc.0)
        .collect();
    assert_eq!(
        evs1,
        [
            (1, svc.0, 1, b"only-g1".to_vec()),
            (1, svc.0, 3, b"root-any-gen".to_vec()),
            (1, svc.0, 4, b"broadcast".to_vec()),
        ]
    );
    assert_eq!(
        evs2,
        [
            (2, svc.0, 2, b"only-g2".to_vec()),
            (2, svc.0, 3, b"root-any-gen".to_vec()),
            (2, svc.0, 4, b"broadcast".to_vec()),
        ]
    );
}

#[test]
fn concurrent_cancel_while_call_starting_still_cancels_bridge_op() {
    let iid = register(0x7E57_0016);
    let entered = Arc::new(Barrier::new(2));
    let resume = Arc::new(Barrier::new(2));
    log()
        .hold_barriers
        .insert(iid.0, (Arc::clone(&entered), Arc::clone(&resume)));

    let rec = Arc::new(Recorder::default());
    let d = Arc::new(DirectWireDispatcher::new(
        surface(56),
        Arc::clone(&rec) as Arc<dyn DirectWireSink>,
        None,
        DirectWireDispatchConfig::new(1024),
    ));

    let d_caller = Arc::clone(&d);
    let t = std::thread::spawn(move || {
        d_caller.call(tag(7, 42), iid, Some(SCHEMA), M_HOLD_START, b"race");
    });

    // Wait until `fake_bridge` is inside `M_HOLD_START`, BEFORE it inserts into `pending`.
    entered.wait();
    // Cancel the call while `invoke_with_call_id` is still in flight (first cancel misses `pending`).
    assert_eq!(d.cancel_call(42), 1);
    // Let `M_HOLD_START` register its pending op and return `0`.
    resume.wait();
    t.join().expect("caller thread");

    // Dispatcher must have detected the in-flight cancel and invoked cancel again so no pending
    // op is orphaned and no reply is emitted.
    assert!(
        pending_ids(iid).is_empty(),
        "start-vs-cancel race must not orphan pending bridge op"
    );
    assert_eq!(cancels(iid).len(), 2);
    assert!(rec.replies().is_empty());
    assert_eq!(d.in_flight(), 0);
}

#[test]
fn concurrent_call_cancel_and_observe_events_are_race_free() {
    let iid = register(0x7E57_0017);
    let rec = Arc::new(Recorder::default());
    let d = Arc::new(DirectWireDispatcher::new(
        surface(57),
        Arc::clone(&rec) as Arc<dyn DirectWireSink>,
        None,
        DirectWireDispatchConfig::new(1024),
    ));
    let barrier = Arc::new(Barrier::new(4));

    let mut handles = Vec::new();
    for worker in 0..2u64 {
        let d = Arc::clone(&d);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            for i in 0..64u64 {
                d.call(tag(worker + 1, i), iid, Some(SCHEMA), M_PENDING, b"");
                let _ = d.call_sync(iid, Some(SCHEMA), M_ECHO, b"ok", |st, _| st);
                if i % 4 == 0 {
                    let _ = d.cancel_call(i);
                }
            }
        }));
    }
    for obs in 0..2u64 {
        let d = Arc::clone(&d);
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            b.wait();
            for g in 0..64u64 {
                d.observe_events(obs * 100 + g);
                if g % 8 == 0 {
                    let _ = d.cancel_group((g % 2) + 1);
                }
            }
        }));
    }
    for h in handles {
        h.join().expect("worker thread");
    }
    d.shutdown();
    assert_eq!(d.in_flight(), 0);
    assert!(pending_ids(iid).is_empty());
}
