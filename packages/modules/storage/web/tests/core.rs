//! Host integration & hostile-input tests for `nativeview-storage-web`.

use nativeview_storage::{StorageBackend, StorageEntry, StorageError, StorageWriteOp};
use nativeview_storage_web::{
    decode_storage_key, decode_storage_value, encode_storage_key, encode_storage_value,
    BrowserStorage, LocalStorageBackend, MemoryKeyValueDriver, DEFAULT_STORAGE_KEY_PREFIX,
};

#[test]
fn hex_key_encoding_is_injective_prefix_preserving_and_order_preserving() {
    let keys: &[&[u8]] = &[
        b"\x00",
        b"\x00\x01",
        b"\x00\xff",
        b"a",
        b"a/1",
        b"a/2",
        b"a/10",
        b"b",
        b"\xfe\xff",
        b"\xff",
    ];
    let mut raw_sorted: Vec<&[u8]> = keys.to_vec();
    raw_sorted.sort();

    let encoded: Vec<String> = raw_sorted
        .iter()
        .map(|k| encode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", k).unwrap())
        .collect();
    let mut enc_sorted = encoded.clone();
    enc_sorted.sort();
    assert_eq!(encoded, enc_sorted, "hex key ordering must match raw byte order");

    for (raw, enc) in raw_sorted.iter().zip(&encoded) {
        let decoded = decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", enc)
            .expect("roundtrip decode");
        assert_eq!(decoded.as_slice(), *raw);
        assert!(
            decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "other", enc).is_none(),
            "namespace mismatch must not decode"
        );
    }

    assert!(decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", "nv:kv:v1:studio:").is_none());
    assert!(decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", "nv:kv:v1:studio:abc").is_none());
    assert!(decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", "nv:kv:v1:studio:GG").is_none());
    assert!(decode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "studio", "nv:kv:v1:studio:AA").is_none());
}

#[test]
fn base64_value_envelope_handles_empty_binary_and_rejects_corrupt_payloads() {
    let empty_enc = encode_storage_value(b"").unwrap();
    assert_eq!(empty_enc, "v1:");
    assert_eq!(decode_storage_value(&empty_enc).unwrap(), b"");

    let binary: Vec<u8> = (0u8..=255u8).collect();
    let bin_enc = encode_storage_value(&binary).unwrap();
    assert_eq!(decode_storage_value(&bin_enc).unwrap(), binary);

    for bad in ["", "v2:AAAA", "AAAA", "v1:!!!not-base64!!!", "v1:A"] {
        assert!(
            matches!(decode_storage_value(bad), Err(StorageError::Corrupt(_))),
            "expected Corrupt for {bad:?}"
        );
    }
}

#[test]
fn namespace_isolation_prefix_scan_and_foreign_keys() {
    let driver = MemoryKeyValueDriver::new();
    driver.insert_raw("unrelated-app-key", "hello");
    driver.insert_raw("nv:kv:v1:ns_a:not-hex!", "junk");
    let backend = LocalStorageBackend::with_driver(driver);

    let open_a = backend.open("ns_a").unwrap();
    assert_eq!(open_a.key_count, 0);

    backend.put("ns_a", b"user/02", b"two").unwrap();
    backend.put("ns_a", b"user/01", b"one").unwrap();
    backend.put("ns_a", b"user/10", b"ten").unwrap();
    backend.put("ns_a", b"other/01", b"other").unwrap();
    backend.put("ns_b", b"user/01", b"b-one").unwrap();

    assert_eq!(backend.get("ns_a", b"user/01").unwrap(), Some(b"one".to_vec()));
    assert_eq!(backend.get("ns_b", b"user/01").unwrap(), Some(b"b-one".to_vec()));
    assert_eq!(backend.get("ns_a", b"missing").unwrap(), None);

    let scanned = backend.scan_prefix("ns_a", b"user/", 2).unwrap();
    assert_eq!(
        scanned,
        vec![
            StorageEntry {
                key: b"user/01".to_vec(),
                value: b"one".to_vec(),
            },
            StorageEntry {
                key: b"user/02".to_vec(),
                value: b"two".to_vec(),
            },
        ]
    );
    assert!(backend.scan_prefix("ns_a", b"user/", 0).unwrap().is_empty());

    assert!(backend.delete("ns_a", b"user/02").unwrap());
    assert!(!backend.delete("ns_a", b"user/02").unwrap());
    assert_eq!(backend.open("ns_a").unwrap().key_count, 3);

    let compact = backend.compact("ns_a").unwrap();
    assert_eq!(compact.live_keys, 3);
    assert_eq!(compact.bytes_before, compact.bytes_after);
    assert!(compact.bytes_after > 0);
}

#[test]
fn batch_rolls_back_atomically_on_quota_exceeded() {
    let driver = MemoryKeyValueDriver::with_quota_bytes(220);
    let backend = LocalStorageBackend::with_driver(driver);

    backend.put("app", b"k1", b"initial").unwrap();
    let err = backend
        .commit_batch(
            "app",
            &[
                StorageWriteOp::Put {
                    key: b"k1".to_vec(),
                    value: b"updated".to_vec(),
                },
                StorageWriteOp::Put {
                    key: b"k2".to_vec(),
                    value: b"small".to_vec(),
                },
                StorageWriteOp::Put {
                    key: b"k3".to_vec(),
                    value: vec![0x55; 300],
                },
            ],
        )
        .unwrap_err();
    assert!(matches!(err, StorageError::QuotaExceeded(_)), "got {err:?}");

    // Both k1 (updated) and k2 (newly inserted) must have rolled back cleanly!
    assert_eq!(backend.get("app", b"k1").unwrap(), Some(b"initial".to_vec()));
    assert_eq!(backend.get("app", b"k2").unwrap(), None);
    assert_eq!(backend.get("app", b"k3").unwrap(), None);
}

#[test]
fn unavailable_storage_surfaces_typed_unavailable_error() {
    let driver = MemoryKeyValueDriver::new();
    driver.set_unavailable(Some("SecurityError: storage disabled".into()));
    let backend = LocalStorageBackend::with_driver(driver);

    assert!(matches!(backend.open("app"), Err(StorageError::Unavailable(_))));
    assert!(matches!(backend.get("app", b"k"), Err(StorageError::Unavailable(_))));
    assert!(matches!(backend.put("app", b"k", b"v"), Err(StorageError::Unavailable(_))));
    assert!(matches!(backend.delete("app", b"k"), Err(StorageError::Unavailable(_))));
    assert!(matches!(
        backend.scan_prefix("app", b"", 10),
        Err(StorageError::Unavailable(_))
    ));
    assert!(matches!(
        backend.commit_batch("app", &[]),
        Err(StorageError::Unavailable(_))
    ));
}

#[test]
fn browser_storage_validates_arguments_and_roundtrips() {
    let storage = BrowserStorage::new();
    assert!(matches!(storage.open("../escape"), Err(StorageError::InvalidArg(_))));
    assert!(matches!(storage.put("app", b"", b"v"), Err(StorageError::InvalidArg(_))));

    storage
        .commit_batch(
            "app",
            &[
                StorageWriteOp::Put {
                    key: b"a".to_vec(),
                    value: b"1".to_vec(),
                },
                StorageWriteOp::Put {
                    key: b"b".to_vec(),
                    value: b"2".to_vec(),
                },
                StorageWriteOp::Delete { key: b"a".to_vec() },
            ],
        )
        .unwrap();
    assert_eq!(storage.get("app", b"a").unwrap(), None);
    assert_eq!(storage.get("app", b"b").unwrap(), Some(b"2".to_vec()));
}

#[test]
fn commit_batch_coalesces_duplicates_orders_deletes_before_puts_and_frees_new_keys_on_rollback() {
    // 1. Duplicate keys coalesce last-write-wins without hitting transient quota for overwritten values.
    let driver = MemoryKeyValueDriver::with_quota_bytes(120);
    let backend = LocalStorageBackend::with_driver(driver);
    backend
        .commit_batch(
            "app",
            &[
                StorageWriteOp::Put {
                    key: b"dup".to_vec(),
                    value: vec![0xAA; 200],
                },
                StorageWriteOp::Put {
                    key: b"dup".to_vec(),
                    value: b"tiny".to_vec(),
                },
            ],
        )
        .expect("last-write-wins coalescing avoids oversized intermediate write");
    assert_eq!(backend.get("app", b"dup").unwrap(), Some(b"tiny".to_vec()));

    // 2. Deletes execute before Puts so replacing one large key with another fits tight quota.
    let payload_60 = vec![0x42u8; 60];
    let enc_k_len = encode_storage_key(DEFAULT_STORAGE_KEY_PREFIX, "app", b"old_k").unwrap().len();
    let enc_v_len = encode_storage_value(&payload_60).unwrap().len();
    let single_entry_bytes = enc_k_len + enc_v_len;
    let tight_driver = MemoryKeyValueDriver::with_quota_bytes(single_entry_bytes + 8);
    let tight = LocalStorageBackend::with_driver(tight_driver);
    tight.put("app", b"old_k", &payload_60).unwrap();
    tight
        .commit_batch(
            "app",
            &[
                StorageWriteOp::Put {
                    key: b"new_k".to_vec(),
                    value: payload_60.clone(),
                },
                StorageWriteOp::Delete {
                    key: b"old_k".to_vec(),
                },
            ],
        )
        .expect("Delete must run before Put so rotation stays within quota");
    assert_eq!(tight.get("app", b"old_k").unwrap(), None);
    assert_eq!(tight.get("app", b"new_k").unwrap(), Some(payload_60.clone()));

    // 3. Rollback deletes newly inserted keys BEFORE restoring deleted prior keys under tight quota.
    // Quota fits `new_k` (60B) + small headroom, NOT `new_k` + `ins_a` (48B); batch deletes `new_k`,
    // inserts `ins_a` (succeeds in freed space), then fails on `ins_b` (too big). Rollback MUST
    // delete `ins_a` first so restoring `new_k` succeeds under the exact same quota!
    let err = tight
        .commit_batch(
            "app",
            &[
                StorageWriteOp::Delete {
                    key: b"new_k".to_vec(),
                },
                StorageWriteOp::Put {
                    key: b"ins_a".to_vec(),
                    value: vec![0x11; 48],
                },
                StorageWriteOp::Put {
                    key: b"ins_b".to_vec(),
                    value: vec![0x22; 48],
                },
            ],
        )
        .unwrap_err();
    assert!(matches!(err, StorageError::QuotaExceeded(_)), "got {err:?}");
    assert_eq!(tight.get("app", b"ins_a").unwrap(), None);
    assert_eq!(tight.get("app", b"ins_b").unwrap(), None);
    assert_eq!(
        tight.get("app", b"new_k").unwrap(),
        Some(payload_60),
        "prior value must be restored after freeing newly inserted keys"
    );
}
