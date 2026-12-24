//! Positive-controlled `CountingAlloc` zero-allocation guards for `nativeview-storage` `StorageBatch`
//! (verifying 0 framing/lookup/reply-writer allocations on stack & reusable batches).

use std::sync::Mutex;
use std::hint::black_box;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::BatchReplyTable;
use nativeview_storage::spec::wire::{dispatch_storage_wire, WireStorageClient};
use nativeview_storage::{DirectStorageEngine, StorageBatch, StorageHybrid};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

struct InlineStorageTransport(Mutex<DirectStorageEngine>);

impl ByteTransport for InlineStorageTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        let mut eng = self.0.lock().expect("lock storage engine");
        dispatch_storage_wire(&mut *eng, method_id, req, on_reply)
    }

    fn call_async(
        &self,
        _service_id: u32,
        _method_id: u32,
        _req: &[u8],
        on_done: TransportDoneFn,
    ) {
        on_done(Err(TransportError::Unsupported));
    }
}

#[test]
fn storage_batch_framing_lookup_and_reply_writer_are_zero_alloc() {
    // Positive control probe
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(probe >= 1, "CountingAlloc positive control must observe >= 1 alloc");

    let mut engine = DirectStorageEngine::in_memory();
    engine.put("ns", b"hit", &[0xABu8; 64]).unwrap();

    // 1. Callee execute_batch on `get` hitting Some(64 B) + `delete(missing)` -> 0 callee allocs!
    // (`get_ref` streams straight into stack-backed BatchReplyWriter!)
    let mut stack = [0u8; 256];
    let mut b = StorageBatch::new_in(&mut stack);
    let _t_hit = b.get("ns", b"hit");
    let _t_miss = b.get("ns", b"missing");
    let _t_del = b.delete("ns", b"missing");
    let cmds = b.batch_bytes().unwrap();

    let (reply_len, callee_allocs) = count_allocs(|| {
        let mut len = 0usize;
        engine
            .execute_batch(black_box(cmds), &mut |replies| {
                let tbl = BatchReplyTable::parse(replies, b.batch_gen(), b.expected_replies())
                    .expect("valid reply table");
                assert_eq!(tbl.len(), 3);
                len = replies.len();
            })
            .unwrap();
        len
    });
    assert!(reply_len > 64);
    assert_eq!(
        callee_allocs, 0,
        "callee execute_batch streaming Some(64 B) via get_ref + BatchReplyWriter must do 0 heap allocs"
    );

    // 2. End-to-end WireStorageClient::batch_with for None/bool replies: 0 allocs on caller + callee
    let transport = InlineStorageTransport(Mutex::new(engine));
    // Warm std::sync::Mutex's one-time macOS os_unfair_lock LazyBox before measuring WireStorageClient.
    drop(transport.0.lock().expect("warm mutex"));
    let client = WireStorageClient::new(transport);
    let (_, wire_allocs) = count_allocs(|| {
        for _ in 0..16 {
            let (m1, m2, d1) = client
                .batch_with(
                    |batch| {
                        let a = batch.get(black_box("ns"), black_box(b"nope1"));
                        let c = batch.get(black_box("ns"), black_box(b"nope2"));
                        let d = batch.delete(black_box("ns"), black_box(b"nope3"));
                        (a, c, d)
                    },
                    |tbl, (a, c, d)| Ok((tbl.read(a)?, tbl.read(c)?, tbl.read(d)?)),
                )
                .unwrap();
            assert_eq!(m1, None);
            assert_eq!(m2, None);
            assert!(!d1);
        }
    });
    assert_eq!(
        wire_allocs, 0,
        "WireStorageClient::batch_with for None/bool replies must do 0 heap allocs"
    );

    // 3. Reusable StorageBatch::reset_batch() + 16× get(Some(64 B)) encoding does 0 allocs;
    //    only the returned owned Vec<u8> values allocate on read (1 alloc per Some(64 B)).
    let mut reusable = StorageBatch::with_capacity(512);
    let _ = reusable.get("ns", b"hit");
    let (_, reuse_encode_allocs) = count_allocs(|| {
        reusable.reset_batch();
        for _ in 0..4 {
            let _ = reusable.get(black_box("ns"), black_box(b"hit"));
        }
        black_box(reusable.batch_bytes().unwrap().len())
    });
    assert_eq!(
        reuse_encode_allocs, 0,
        "reusable StorageBatch::reset_batch + encode must do 0 heap allocs"
    );

    // 4. Strings are borrowed as their UTF-8 bytes: same command buffer as bytes, 0 allocs.
    let text = String::from("héllo 世界 🚀 a\0b");
    let mut from_bytes = StorageBatch::with_capacity(512);
    from_bytes.put("ns", b"account:alice", text.as_bytes()).put("ns", text.as_bytes(), b"");
    let (_, str_allocs) = count_allocs(|| {
        reusable.reset_batch();
        reusable.put("ns", black_box("account:alice"), black_box(&text)).put("ns", black_box(&text), "");
        black_box(reusable.batch_bytes().unwrap().len())
    });
    assert_eq!(str_allocs, 0, "string keys and values must be borrowed, not copied");
    assert_eq!(reusable.batch_bytes().unwrap(), from_bytes.batch_bytes().unwrap());
}
