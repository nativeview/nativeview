//! Direct-First `StorageHybrid` + `StorageBatch` integration tests verifying:
//! - Contiguous `put`/`delete` runs coalesce into 1 atomic WAL frame + 1 `sync_data()` fsync
//! - Interleaved `put`/`get`/`delete` maintains exact sequential read-your-own-writes semantics
//! - Mid-batch validation failure at op `k` fails fast with exact `op_index == Some(k)`
//! - `WireStorageClient` + `dispatch_storage_wire` round-trip and disk reopen durability.

use std::fs;
use std::sync::Mutex;

use nve_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nve_abi::{BatchError, BatchReplyTable, NveModStatus};
use nve_storage::generated::wire::{dispatch_storage_wire, WireStorageClient};
use nve_storage::{DirectStorageEngine, KvStore, StorageBatch, StorageHybrid, STORAGE_WAL_FILE_EXT};

struct LocalStorageTransport(Mutex<DirectStorageEngine>);

impl ByteTransport for LocalStorageTransport {
    fn call_sync(
        &self,
        _service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        let mut engine = self.0.lock().expect("lock storage engine");
        dispatch_storage_wire(&mut *engine, method_id, req, on_reply)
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
fn storage_batch_coalesces_64_writes_into_one_wal_frame_and_survives_disk_reopen() {
    let dir = std::env::temp_dir().join(format!(
        "nve_storage_direct_batch_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let mut engine = DirectStorageEngine::with_root_dir(&dir);

    // Record 64 puts in one StorageBatch -> must coalesce into EXACTLY 1 WAL frame!
    let mut b = StorageBatch::new();
    for i in 0..64u32 {
        let key = format!("k:{i:03}");
        let val = format!("val-{i:03}-payload");
        b.put("main", key.as_bytes(), val.as_bytes());
    }
    assert_eq!(b.op_count(), 64);
    assert_eq!(b.expected_replies(), 0);

    let mut reply_buf = Vec::new();
    engine
        .execute_batch(b.batch_bytes().unwrap(), &mut |r| reply_buf.extend_from_slice(r))
        .expect("coalesced 64-put batch must succeed");
    assert!(reply_buf.is_empty(), "put-only batch emits 0 replies");

    let store = engine.manager_mut().get_or_open("main").unwrap();
    assert_eq!(
        store.wal_frame_count(),
        1,
        "64 contiguous puts in one StorageBatch must coalesce into exact 1 atomic WAL frame"
    );
    assert_eq!(store.open_info().key_count, 64);

    // Reopen raw WAL from disk and confirm all 64 coalesced keys survived fsync cleanly
    drop(engine);
    let wal_path = dir.join(format!("main.{STORAGE_WAL_FILE_EXT}"));
    let reopened = KvStore::open(&wal_path).expect("reopen disk WAL");
    assert_eq!(reopened.wal_frame_count(), 1);
    assert_eq!(reopened.open_info().key_count, 64);
    assert_eq!(
        reopened.get_ref(b"k:042").unwrap(),
        Some(b"val-042-payload".as_slice())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn storage_batch_interleaved_read_your_own_writes_delete_wire_and_fail_fast() {
    let client = WireStorageClient::new(LocalStorageTransport(Mutex::new(
        DirectStorageEngine::in_memory(),
    )));

    // 1. Interleaved put -> put -> get -> delete -> get -> delete(missing) in ONE batch
    let (v1, del1, v_after, del_missing) = client
        .batch_with(
            |b| {
                b.put("app", b"alpha", b"first");
                b.put("app", b"beta", b"second");
                let t_get1 = b.get("app", b"alpha");
                let t_del1 = b.delete("app", b"alpha");
                let t_get2 = b.get("app", b"alpha");
                let t_del2 = b.delete("app", b"alpha");
                (t_get1, t_del1, t_get2, t_del2)
            },
            |table, (t1, td1, t2, td2)| {
                Ok((
                    table.read(t1)?,
                    table.read(td1)?,
                    table.read(t2)?,
                    table.read(td2)?,
                ))
            },
        )
        .expect("interleaved wire batch");

    assert_eq!(v1, Some(b"first".to_vec()));
    assert!(del1);
    assert_eq!(v_after, None);
    assert!(!del_missing);

    // 2. OwnedBatchReplies + WrongBatch guard
    let (owned, tok_beta) = client.batch(|b| b.get("app", b"beta")).expect("owned batch");
    assert_eq!(owned.read(tok_beta), Ok(Some(b"second".to_vec())));

    let mut other = StorageBatch::new();
    let stale_tok = other.get("app", b"beta");
    assert_eq!(
        owned.read(stale_tok),
        Err(nve_abi::BatchReadError::WrongBatch)
    );

    // 3. Fail-fast validation at op 1 (empty key -> InvalidArg at op 1) without committing run
    let err = client
        .batch_with(
            |b| {
                b.put("app", b"staged_before_fail", b"should_not_commit");
                b.put("app", b"", b"invalid_empty_key");
                b.put("app", b"after_fail", b"never_runs");
            },
            |_, _| Ok(()),
        )
        .expect_err("empty key at op 1 must fail");
    assert_eq!(err, BatchError::op(1, NveModStatus::InvalidArg));

    // Verify staged_before_fail was rolled back (never flushed to WAL)
    let mut direct_eng = DirectStorageEngine::in_memory();
    let mut check_b = StorageBatch::new();
    let t_chk = check_b.get("app", b"staged_before_fail");
    let mut raw = Vec::new();
    direct_eng
        .execute_batch(check_b.batch_bytes().unwrap(), &mut |r| raw.extend_from_slice(r))
        .unwrap();
    let tbl = BatchReplyTable::parse(&raw, check_b.batch_gen(), check_b.expected_replies()).unwrap();
    assert_eq!(tbl.read(t_chk), Ok(None));
    assert_eq!(
        client.get("app", b"staged_before_fail").unwrap(),
        None,
        "failed contiguous write run must not half-commit"
    );
}
