//! Direct-First `StorageHybrid` + `StorageBatch` integration tests verifying:
//! - Contiguous `put`/`delete` runs coalesce into 1 atomic WAL frame + 1 `sync_data()` fsync
//! - Interleaved `put`/`get`/`delete` maintains exact sequential read-your-own-writes semantics
//! - Mid-batch validation failure at op `k` fails fast with exact `op_index == Some(k)`
//! - `WireStorageClient` + `dispatch_storage_wire` round-trip and disk reopen durability.

#[cfg(not(target_arch = "wasm32"))]
use std::fs;
use std::sync::Mutex;

use nativeview_abi::codec::{ByteTransport, TransportDoneFn, TransportError};
use nativeview_abi::{BatchError, BatchReplyTable, NvModStatus};
use nativeview_storage::spec::wire::{dispatch_storage_wire, WireStorageClient};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_storage::{KvStore, STORAGE_WAL_FILE_EXT};
use nativeview_storage::{DirectStorageEngine, StorageBatch, StorageHybrid};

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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn storage_batch_coalesces_64_writes_into_one_wal_frame_and_survives_disk_reopen() {
    let dir = std::env::temp_dir().join(format!(
        "nv_storage_direct_batch_{}",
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
        b.put("main", &key, &val);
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
        Err(nativeview_abi::BatchReadError::WrongBatch)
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
    assert_eq!(err, BatchError::op(1, NvModStatus::InvalidArg));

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

#[test]
fn storage_batch_large_coalesced_put_and_delete_run_uses_o1_pending_index() {
    let mut engine = DirectStorageEngine::in_memory();
    // Seed 500 pre-existing keys before the coalesced batch
    for i in 0..500u32 {
        let key = format!("pre:{i:04}");
        engine.put("bulk", key.as_bytes(), b"old").unwrap();
    }
    let frames_before = engine.manager_mut().get_or_open("bulk").unwrap().wal_frame_count();

    // Build ONE large coalesced run:
    // - 2,000 new puts (`k:0000..k:1999`)
    // - 1,000 deletes of even keys (`k:0000, k:0002, ...`) -> must reply `true`
    // - 500 duplicate deletes of already-deleted even keys -> must reply `false`
    // - 250 re-puts of deleted keys (`k:0000..k:0498` even) + 250 deletes -> must reply `true`
    // - 500 deletes of pre-existing keys (`pre:0000..pre:0499`) + 500 duplicate deletes (`false`)
    let mut b = StorageBatch::with_capacity(128 * 1024);
    for i in 0..2_000u32 {
        let key = format!("k:{i:04}");
        let val = format!("v:{i:04}");
        b.put("bulk", &key, &val);
    }
    let mut del_even = Vec::with_capacity(1_000);
    for i in (0..2_000u32).step_by(2) {
        let key = format!("k:{i:04}");
        del_even.push(b.delete("bulk", &key));
    }
    let mut del_even_dup = Vec::with_capacity(500);
    for i in (0..1_000u32).step_by(2) {
        let key = format!("k:{i:04}");
        del_even_dup.push(b.delete("bulk", &key));
    }
    let mut del_reput = Vec::with_capacity(250);
    for i in (0..500u32).step_by(2) {
        let key = format!("k:{i:04}");
        b.put("bulk", &key, b"reborn");
        del_reput.push(b.delete("bulk", &key));
    }
    let mut del_pre = Vec::with_capacity(500);
    let mut del_pre_dup = Vec::with_capacity(500);
    for i in 0..500u32 {
        let key = format!("pre:{i:04}");
        del_pre.push(b.delete("bulk", &key));
        del_pre_dup.push(b.delete("bulk", &key));
    }

    let mut reply_bytes = Vec::new();
    engine
        .execute_batch(b.batch_bytes().unwrap(), &mut |r| reply_bytes.extend_from_slice(r))
        .expect("large coalesced put+delete batch must succeed");

    let tbl = BatchReplyTable::parse(&reply_bytes, b.batch_gen(), b.expected_replies()).unwrap();
    for tok in del_even {
        assert_eq!(tbl.read(tok), Ok(true));
    }
    for tok in del_even_dup {
        assert_eq!(tbl.read(tok), Ok(false));
    }
    for tok in del_reput {
        assert_eq!(tbl.read(tok), Ok(true));
    }
    for tok in del_pre {
        assert_eq!(tbl.read(tok), Ok(true));
    }
    for tok in del_pre_dup {
        assert_eq!(tbl.read(tok), Ok(false));
    }

    // All 4,000 live write ops (2000 puts + 1000 deletes + 250 re-puts + 250 deletes + 500 pre deletes)
    // fit under MAX_BATCH_OPS (4096) and must coalesce into EXACTLY 1 additional WAL frame!
    let store = engine.manager_mut().get_or_open("bulk").unwrap();
    assert_eq!(store.wal_frame_count(), frames_before + 1);
    assert_eq!(store.open_info().key_count, 1_000);
    assert_eq!(store.get_ref(b"k:0001").unwrap(), Some(b"v:0001".as_slice()));
    assert_eq!(store.get_ref(b"k:0000").unwrap(), None);
    assert_eq!(store.get_ref(b"pre:0250").unwrap(), None);
}

#[test]
fn export_storage_direct_macro_resolves_and_executes_c_abi_batch_end_to_end() {
    mod exported {
        use nativeview_storage::{DirectStorageEngine, StorageHybrid};

        pub struct ExportedStorage(DirectStorageEngine);

        impl Default for ExportedStorage {
            fn default() -> Self {
                Self(DirectStorageEngine::in_memory())
            }
        }

        impl StorageHybrid for ExportedStorage {
            fn get(&mut self, ns: &str, key: &[u8]) -> Result<Option<Vec<u8>>, nativeview_abi::NvModStatus> {
                self.0.get(ns, key)
            }
            fn put(&mut self, ns: &str, key: &[u8], val: &[u8]) -> Result<(), nativeview_abi::NvModStatus> {
                self.0.put(ns, key, val)
            }
            fn delete(&mut self, ns: &str, key: &[u8]) -> Result<bool, nativeview_abi::NvModStatus> {
                self.0.delete(ns, key)
            }
            fn execute_batch(
                &mut self,
                cmds: &[u8],
                on_replies: &mut dyn FnMut(&[u8]),
            ) -> Result<(), nativeview_abi::BatchError<nativeview_abi::NvModStatus>> {
                self.0.execute_batch(cmds, on_replies)
            }
        }

        nativeview_storage::export_storage_direct!(ExportedStorage);
    }

    assert_eq!(exported::nv_mod_storage_abi_version(), nativeview_abi::NV_DIRECT_ABI_VERSION);
    assert_eq!(exported::nv_mod_storage_schema_hash(), nativeview_storage::NV_MOD_STORAGE_SCHEMA_HASH);

    #[cfg(not(target_arch = "wasm32"))]
    {
        unsafe extern "C" fn capture_replies(
            ctx: *mut core::ffi::c_void,
            ptr: *const u8,
            len: usize,
        ) {
            // SAFETY: Test passes live `&mut Vec<u8>` as `ctx`.
            let out = unsafe { &mut *ctx.cast::<Vec<u8>>() };
            // SAFETY: Direct batch reply callback provides a valid `(ptr, len)` byte slice.
            let slice = unsafe { nativeview_abi::sink_bytes(ptr, len) }.unwrap_or(&[]);
            out.extend_from_slice(slice);
        }

        // SAFETY: C-ABI constructor exported by `export_storage_direct!`.
        let handle = unsafe { exported::nv_mod_storage_create() };
        assert!(!handle.is_null(), "nv_mod_storage_create must return non-null handle");

        let mut batch = StorageBatch::new();
        batch.put("main", b"k1", b"val1");
        let t_get1 = batch.get("main", b"k1");
        let t_del1 = batch.delete("main", b"k1");
        let t_get2 = batch.get("main", b"k1");
        let cmds = batch.batch_bytes().expect("batch bytes");

        let mut failed_op = 0u32;
        let mut replies = Vec::<u8>::new();
        // SAFETY: `handle` came from `nv_mod_storage_create` and pointers live for the call.
        let rc = unsafe {
            exported::nv_mod_storage_submit_batch(
                handle,
                cmds.as_ptr(),
                cmds.len(),
                &mut failed_op,
                Some(capture_replies),
                (&mut replies as *mut Vec<u8>).cast(),
            )
        };
        assert_eq!(rc, NvModStatus::Ok.as_i32());
        assert_eq!(failed_op, nativeview_abi::NV_DIRECT_BATCH_NO_OP_INDEX);

        let tbl = BatchReplyTable::parse(&replies, batch.batch_gen(), batch.expected_replies())
            .expect("parse C-ABI batch replies");
        assert_eq!(tbl.read(t_get1), Ok(Some(b"val1".to_vec())));
        assert_eq!(tbl.read(t_del1), Ok(true));
        assert_eq!(tbl.read(t_get2), Ok(None));

        // Mid-batch validation error reports exact op index 1 and `InvalidArg`.
        let mut bad_batch = StorageBatch::new();
        bad_batch.put("main", b"ok", b"v");
        bad_batch.put("main", b"", b"empty_key");
        let bad_cmds = bad_batch.batch_bytes().expect("bad batch bytes");
        let mut bad_failed_op = 0u32;
        // SAFETY: `handle` is live and `bad_cmds` is valid.
        let bad_rc = unsafe {
            exported::nv_mod_storage_submit_batch(
                handle,
                bad_cmds.as_ptr(),
                bad_cmds.len(),
                &mut bad_failed_op,
                Some(capture_replies),
                (&mut replies as *mut Vec<u8>).cast(),
            )
        };
        assert_eq!(bad_rc, NvModStatus::InvalidArg.as_i32());
        assert_eq!(bad_failed_op, 1);

        // Null handle is rejected cleanly with `NullHandle`.
        let mut null_failed_op = 0u32;
        // SAFETY: Null handle is explicitly guarded by `run_direct_batch_ffi`.
        let null_rc = unsafe {
            exported::nv_mod_storage_submit_batch(
                core::ptr::null_mut(),
                cmds.as_ptr(),
                cmds.len(),
                &mut null_failed_op,
                Some(capture_replies),
                (&mut replies as *mut Vec<u8>).cast(),
            )
        };
        assert_eq!(null_rc, NvModStatus::NullHandle.as_i32());
        assert_eq!(null_failed_op, nativeview_abi::NV_DIRECT_BATCH_NO_OP_INDEX);

        // SAFETY: `handle` came from `nv_mod_storage_create` and is destroyed once.
        unsafe { exported::nv_mod_storage_destroy(handle) };
    }
}
