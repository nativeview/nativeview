//! `CountingAlloc` zero-allocation hot-path guards for `nve-rpc-wire`.
//!
//! Run with `--test-threads=1` for deterministic single-thread accounting:
//! `cargo test --locked -p nve-rpc-wire --test zero_alloc -- --test-threads=1`

use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell;
use std::alloc::System;
use std::hint::black_box;
use std::sync::Mutex;

use nve_rpc::{ProcId, ReplyKind, Tag64};
use nve_rpc_wire::wire_codec::{
    encode_push_invalidate_into, encode_push_subscribe_into, encode_push_sync_into,
    encode_push_unsubscribe_into, encode_rpc_call_into, encode_rpc_cancel, encode_rpc_reply_into,
    frame_push_payload_into, frame_rpc_payload_into, PushInvalidateView, PushMessageView,
    RpcMessageView, RpcReplyView,
};

struct CountingAlloc;

thread_local! {
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[inline]
fn bump_alloc_count() {
    let _ = ALLOC_COUNT.try_with(|c| c.set(c.get().wrapping_add(1)));
}

#[inline]
fn thread_alloc_count() -> usize {
    ALLOC_COUNT.with(Cell::get)
}

#[inline]
fn measure_allocs<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = thread_alloc_count();
    let out = f();
    let after = thread_alloc_count();
    (out, after.wrapping_sub(before))
}

// SAFETY: Every GlobalAlloc method forwards unchanged arguments to `System`.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `layout` is forwarded unchanged to `System`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `layout` is forwarded unchanged to `System`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump_alloc_count();
        // SAFETY: `ptr`/`layout` came from a prior `System` allocation.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn counting_alloc_positive_probes() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let (nonzero, allocs) = measure_allocs(|| black_box(vec![1u8; 64]));
    drop(nonzero);
    assert!(
        allocs >= 1,
        "positive probe failed: Vec allocation must increment CountingAlloc (got {allocs})"
    );

    let (zeroed, zeroed_allocs) = measure_allocs(|| black_box(vec![0u8; 64]));
    drop(zeroed);
    assert!(
        zeroed_allocs >= 1,
        "positive probe failed: zeroed Vec allocation must increment CountingAlloc (got {zeroed_allocs})"
    );
}

#[test]
fn rpc_call_reply_cancel_codec_is_zero_alloc_in_steady_state() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let proc_id = ProcId::of("issues.v1.Issues/List");
    let headers: [(&str, &[u8]); 2] = [
        ("authorization", b"Bearer tok_12345"),
        ("x-trace-id", b"trace-99"),
    ];
    let body = b"\xa1\x00\x18\x2a";
    let tags = [
        Tag64::of("issues.list"),
        Tag64::keyed("issue", 42),
        Tag64::keyed_str("org", "acme"),
    ];

    let mut payload_buf = Vec::with_capacity(512);
    let mut frame_buf = Vec::with_capacity(512);
    let mut tags_out = Vec::with_capacity(16);

    // Warm reusable buffers once.
    encode_rpc_call_into(1, proc_id, &headers, body, &mut payload_buf).expect("warm call");
    frame_rpc_payload_into(1, &payload_buf, &mut frame_buf).expect("warm frame");
    encode_rpc_reply_into(1, 200, ReplyKind::Ok, &tags, false, body, &mut payload_buf)
        .expect("warm reply");

    let (checksum, allocs) = measure_allocs(|| {
        let mut acc = 0u64;

        encode_rpc_call_into(
            black_box(7),
            proc_id,
            &headers,
            black_box(body),
            &mut payload_buf,
        )
        .expect("encode call");
        frame_rpc_payload_into(1, &payload_buf, &mut frame_buf).expect("frame call");
        let call = match RpcMessageView::decode(&payload_buf, 4096).expect("decode call") {
            RpcMessageView::Call(c) => c,
            _ => unreachable!("expected RpcMessageView::Call"),
        };
        assert_eq!(call.call_id, 7);
        assert_eq!(call.proc_id, proc_id);
        for (k, v) in call.headers() {
            acc = acc.wrapping_add(k.len() as u64 + v.len() as u64);
        }
        acc = acc.wrapping_add(call.body.len() as u64);

        encode_rpc_reply_into(
            black_box(7),
            200,
            ReplyKind::Ok,
            &tags,
            false,
            black_box(body),
            &mut payload_buf,
        )
        .expect("encode reply");
        frame_rpc_payload_into(2, &payload_buf, &mut frame_buf).expect("frame reply");
        let reply = RpcReplyView::decode(&payload_buf, 4096).expect("decode reply");
        assert_eq!(reply.call_id, 7);
        assert_eq!(reply.http_status, 200);
        reply.copy_tags_into(&mut tags_out);
        for t in reply.tags() {
            acc = acc.wrapping_add(t.raw());
        }

        let cancel = encode_rpc_cancel(black_box(7));
        let cancelled = match RpcMessageView::decode(&cancel, 4096).expect("decode cancel") {
            RpcMessageView::Cancel { call_id } => call_id,
            _ => unreachable!("expected RpcMessageView::Cancel"),
        };
        acc.wrapping_add(u64::from(cancelled))
    });

    assert_eq!(
        allocs, 0,
        "Steady-state RPC call/reply/cancel encode+frame+decode must allocate 0 times, did {allocs}"
    );
    assert_eq!(tags_out.as_slice(), &tags);
    assert_ne!(checksum, 0);
}

#[test]
fn push_subscribe_sync_invalidate_codec_is_zero_alloc_in_steady_state() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tags = [
        Tag64::of("issues.list"),
        Tag64::keyed("issue", 1),
        Tag64::keyed("issue", 2),
        Tag64::keyed("issue", 3),
    ];
    let mut payload_buf = Vec::with_capacity(512);
    let mut frame_buf = Vec::with_capacity(512);
    let mut tags_out = Vec::with_capacity(16);

    encode_push_sync_into(99, 12, false, &tags, &mut payload_buf).expect("warm sync");
    frame_push_payload_into(1, &payload_buf, &mut frame_buf).expect("warm push frame");

    let (sum, allocs) = measure_allocs(|| {
        let mut acc = 0u64;

        encode_push_subscribe_into(&tags, &mut payload_buf).expect("encode sub");
        let sub = match PushMessageView::decode(&payload_buf).expect("decode sub") {
            PushMessageView::Subscribe(s) => s,
            _ => unreachable!("expected Subscribe"),
        };
        assert_eq!(sub.len(), tags.len());

        encode_push_unsubscribe_into(&tags[..2], &mut payload_buf).expect("encode unsub");
        let unsub = match PushMessageView::decode(&payload_buf).expect("decode unsub") {
            PushMessageView::Unsubscribe(u) => u,
            _ => unreachable!("expected Unsubscribe"),
        };
        assert_eq!(unsub.len(), 2);

        encode_push_sync_into(black_box(99), black_box(12), false, &tags, &mut payload_buf)
            .expect("encode sync");
        let sync = match PushMessageView::decode(&payload_buf).expect("decode sync") {
            PushMessageView::Sync(s) => s,
            _ => unreachable!("expected Sync"),
        };
        assert_eq!(sync.server_epoch, 99);
        assert_eq!(sync.last_seq, 12);
        assert_eq!(sync.tags.len(), tags.len());

        encode_push_invalidate_into(
            black_box(99),
            black_box(13),
            false,
            &tags,
            &mut payload_buf,
        )
        .expect("encode inv");
        frame_push_payload_into(2, &payload_buf, &mut frame_buf).expect("frame inv");
        let inv = PushInvalidateView::decode(&payload_buf).expect("decode inv");
        assert_eq!(inv.server_epoch, 99);
        assert_eq!(inv.seq, 13);
        inv.copy_tags_into(&mut tags_out);
        for t in inv.tags() {
            acc = acc.wrapping_add(t.raw());
        }
        acc
    });

    assert_eq!(
        allocs, 0,
        "Steady-state Push codec encode+frame+decode must allocate 0 times, did {allocs}"
    );
    assert_eq!(tags_out.as_slice(), &tags);
    assert_ne!(sum, 0);
}

#[cfg(feature = "server")]
#[test]
fn hub_collect_targets_into_is_zero_alloc_in_steady_state() {
    use nve_rpc_wire::{TagInvalidationHub, TagInvalidationHubConfig};

    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let hub = TagInvalidationHub::new(TagInvalidationHubConfig::default());
    let shared_tags: [Tag64; 8] = core::array::from_fn(|i| Tag64::keyed("issues.shard", i as u64));
    for sid in 1..=256u32 {
        hub.on_peer_connected(sid, format!("tok-{sid}"));
        let personal = Tag64::keyed("user", u64::from(sid));
        hub.subscribe(
            sid,
            [
                shared_tags[(sid as usize) % 8],
                shared_tags[((sid as usize) + 2) % 8],
                personal,
            ],
        );
    }

    let mut targets = Vec::with_capacity(1024);
    // Warm multi-tag `collect_targets_into` and `publish` scratch buffers once.
    hub.collect_targets_into(&shared_tags, false, Some(1), &mut targets);
    assert_eq!(targets.len(), 255);
    let _ = hub.publish(&shared_tags, false, Some(1));

    let (count, allocs) = measure_allocs(|| {
        hub.collect_targets_into(black_box(&shared_tags), false, Some(1), &mut targets);
        targets.len()
    });
    assert_eq!(
        allocs, 0,
        "TagInvalidationHub::collect_targets_into (8 overlapping tags x 256 peers) must perform 0 heap allocs, did {allocs}"
    );
    assert_eq!(count, 255);

    let (pub_summary, pub_allocs) =
        measure_allocs(|| hub.publish(black_box(&shared_tags), false, Some(1)));
    assert_eq!(
        pub_allocs, 0,
        "TagInvalidationHub::publish steady-state ring + scratch target collection must perform 0 heap allocs, did {pub_allocs}"
    );
    assert_eq!(pub_summary.matched_peers, 255);
}
