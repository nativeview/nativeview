use super::*;

#[test]
fn append_frame_poisons_handle_when_rollback_fails_and_recovers_when_rollback_succeeds() {
    let dir = std::env::temp_dir().join(format!(
        "nv_storage_engine_rollback_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("rollback.{STORAGE_WAL_FILE_EXT}"));

    // 1. Poison path: swap live writable File with a read-only File so both write_all and
    // rollback set_len fail -> handle MUST become None and reject subsequent writes.
    let mut store = KvStore::open(&path).unwrap();
    store.put(b"k1", b"alpha").unwrap();
    let clean_len = store.log_bytes();
    let ro_file = OpenOptions::new().read(true).open(&path).unwrap();
    if let LogBackend::Disk { file, .. } = &mut store.backend {
        *file = Some(ro_file);
    }
    assert!(matches!(store.put(b"k2", b"beta"), Err(StorageError::Io(_))));
    assert!(
        matches!(store.backend, LogBackend::Disk { file: None, .. }),
        "failed rollback must poison file handle to None"
    );
    assert!(matches!(
        store.put(b"k3", b"gamma"),
        Err(StorageError::Io(ref msg)) if msg.contains("closed")
    ));
    drop(store);

    // Reopening finds k1 intact and uncorrupted at clean_len.
    let mut reopened = KvStore::open(&path).unwrap();
    assert_eq!(reopened.log_bytes(), clean_len);
    assert_eq!(reopened.get_ref(b"k1").unwrap(), Some(b"alpha".as_slice()));
    assert_eq!(reopened.get_ref(b"k2").unwrap(), None);

    // 2. Rollback-success path: simulate partial tail bytes written past `byte_len`, then
    // verify rollback truncates/seeks cleanly back to `byte_len` so a subsequent write lands
    // contiguously and survives reopen.
    if let LogBackend::Disk {
        file: Some(f),
        byte_len,
        ..
    } = &mut reopened.backend
    {
        f.write_all(b"partial-torn-bytes").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), *byte_len + 18);
        f.set_len(*byte_len)
            .and_then(|()| f.seek(SeekFrom::Start(*byte_len)))
            .unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), *byte_len);
    }
    reopened.put(b"k2", b"survived").unwrap();
    drop(reopened);

    let final_store = KvStore::open(&path).unwrap();
    assert!(!final_store.open_info().recovered_torn_tail);
    assert_eq!(final_store.get_ref(b"k1").unwrap(), Some(b"alpha".as_slice()));
    assert_eq!(
        final_store.get_ref(b"k2").unwrap(),
        Some(b"survived".as_slice())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn counter_store_distinguishes_missing_unreadable_and_zero_and_survives_reopen() -> Result<(), StorageError> {
    let path = std::env::temp_dir().join(format!("nv-counter-{}.wal", std::process::id()));
    let _ = fs::remove_file(&path);
    let key = |name: &str| format!("test.{name}");
    {
        let mut store = KvStore::open(&path)?;
        store.put(b"test.short", &[1])?;
        store.put(b"test.long", &[1; 5])?;
        let (load, save) = store.into_counter_store(key);
        assert_eq!(load("missing"), Some(0));
        assert_eq!(load("short"), None);
        assert_eq!(load("long"), None);
        assert!(save("設定", 0x1234_5678));
        assert!(save("zero", 0));
        assert!(save("max", u32::MAX));
        assert_eq!(load("設定"), Some(0x1234_5678));
        let oversized = "a".repeat(crate::MAX_KEY_LEN + 1);
        assert_eq!(load(&oversized), None);
        assert!(!save(&oversized, 42));
    }
    {
        let store = KvStore::open(&path)?;
        assert_eq!(store.get_ref("test.設定".as_bytes())?, Some([0x78, 0x56, 0x34, 0x12].as_slice()));
        assert_eq!(store.get_ref(b"test.zero")?, Some([0; 4].as_slice()));
        let (load, _) = store.into_counter_store(key);
        assert_eq!(load("max"), Some(u32::MAX));
        assert_eq!(load("long"), None);
    }
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn shared_counter_store_supports_compaction_and_borrow_conflict_safety() -> Result<(), StorageError> {
    use std::cell::RefCell;
    use std::rc::Rc;

    let path = std::env::temp_dir().join(format!("nv-shared-counter-{}.wal", std::process::id()));
    let _ = fs::remove_file(&path);
    let key = |name: &str| format!("visits.{name}");
    {
        let db = Rc::new(RefCell::new(KvStore::open(&path)?));
        db.borrow_mut().put(b"other", b"keep")?;
        let (load, save) = KvStore::shared_counter_store(Rc::clone(&db), key);
        for n in 1..=20u32 {
            assert!(save("home", n));
        }
        assert_eq!(load("home"), Some(20));

        // Active mutable borrow fails gracefully without panicking.
        {
            let _borrowed = db.borrow_mut();
            assert_eq!(load("home"), None);
            assert!(!save("home", 99));
        }

        // Caller retains direct handle access to compact the WAL while callbacks stay live.
        let stats = db.borrow_mut().compact()?;
        assert_eq!(stats.live_keys, 2);
        assert!(
            stats.bytes_after < stats.bytes_before,
            "compaction must shrink repeated counter overwrites: {stats:?}"
        );
        assert_eq!(load("home"), Some(20));
        assert!(save("home", 21));
        assert_eq!(load("home"), Some(21));
    }
    {
        let store = KvStore::open(&path)?;
        assert_eq!(store.get_ref(b"other")?, Some(b"keep".as_slice()));
        let (load, _) = store.into_counter_store(key);
        assert_eq!(load("home"), Some(21));
    }
    fs::remove_file(path)?;
    Ok(())
}
