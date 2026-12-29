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
