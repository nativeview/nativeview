use super::*;

#[test]
fn nvqb_and_nvqp_boundary_limits_heap_spill_and_distinct_nv0q_errors() {
    // 1. NVQB >256B heap-spill round-trip (40 tags = 22 + 2 + 320 = 344 bytes > SYNC_STACK_BUF_BYTES).
    let forty_tags: Vec<Tag64> = (0..40u64).map(|i| Tag64::keyed("spill", i)).collect();
    let spill_len = with_encoded_sync_packet(
        7,
        5_000,
        SyncMessageRef::InvalidateTags(&forty_tags),
        |pkt| {
            let dec = decode_sync_packet(pkt).unwrap();
            assert_eq!(dec.message, SyncMessage::InvalidateTags(forty_tags.clone()));
            pkt.len()
        },
    )
    .unwrap();
    assert_eq!(spill_len, 22 + 2 + 40 * 8);

    // 2. NVQB TooManyTags & RemoveSlot TooLarge.
    let too_many: Vec<Tag64> = (0..=MAX_SYNC_TAGS as u64).map(Tag64::from_raw).collect();
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::InvalidateTags(&too_many)),
        Err(SyncError::TooManyTags(MAX_SYNC_TAGS + 1))
    );
    let huge_args = vec![0u8; MAX_SYNC_ARGS_BYTES + 1];
    assert_eq!(
        encode_sync_packet(
            1,
            0,
            SyncMessageRef::RemoveSlot {
                proc_id: GetItem::ID,
                encoded_args: &huge_args,
            }
        ),
        Err(SyncError::TooLarge(MAX_SYNC_ARGS_BYTES + 1))
    );

    // 3. Distinct DehydrateError variants preserved inside NVQB QuerySettled validation.
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"NV")),
        Err(SyncError::Dehydrate(DehydrateError::Truncated))
    );
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"BAD!2\0\0\0\0")),
        Err(SyncError::Dehydrate(DehydrateError::InvalidMagic))
    );
    assert_eq!(
        encode_sync_packet(1, 0, SyncMessageRef::QuerySettled(b"NV0Q\x09\0\0\0\0")),
        Err(SyncError::Dehydrate(DehydrateError::UnsupportedVersion(9)))
    );

    // 4. NVQP TooLarge + max_age_ms == 0 + max_age_ms == u64::MAX edge cases.
    let huge_payload = vec![0u8; MAX_PERSIST_PAYLOAD_BYTES + 1];
    assert_eq!(
        encode_persist_envelope("b", 0, 1000, &huge_payload),
        Err(PersistError::TooLarge(MAX_PERSIST_PAYLOAD_BYTES + 1))
    );

    let clock = Shared::new(ManualClock::new(10_000));
    let client = make_client(Shared::clone(&clock), ScriptedTransport::default());
    client
        .set_query_data::<GetItem>(
            &1,
            Item {
                id: 1,
                title: "Boundary".into(),
                closed: false,
            },
        )
        .unwrap();
    let zero_age = client.persist_bytes("b", 0).unwrap();
    let dst_same = make_client(Shared::new(ManualClock::new(10_000)), ScriptedTransport::default());
    assert_eq!(dst_same.restore_persisted_bytes(&zero_age, "b").unwrap(), 1);
    let dst_plus1 =
        make_client(Shared::new(ManualClock::new(10_001)), ScriptedTransport::default());
    assert_eq!(
        dst_plus1.restore_persisted_bytes(&zero_age, "b"),
        Err(PersistError::Expired {
            age_ms: 1,
            max_age_ms: 0,
        })
    );

    let inf_age = client.persist_bytes("b", u64::MAX).unwrap();
    let dst_far = make_client(
        Shared::new(ManualClock::new(10_000_000_000)),
        ScriptedTransport::default(),
    );
    assert_eq!(dst_far.restore_persisted_bytes(&inf_age, "b").unwrap(), 1);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn file_persister_concurrent_writers_and_oversized_load_rejection() {
    use nativeview_query::FilePersister;

    let unique = format!(
        "nv_query_file_conc_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let dir = std::env::temp_dir().join(unique);
    let persister = Shared::new(FilePersister::new(&dir));
    let clock = Shared::new(ManualClock::new(10_000));

    let mut handles = Vec::new();
    for worker in 0..8u64 {
        let p = Shared::clone(&persister);
        let c_clk = Shared::clone(&clock);
        handles.push(std::thread::spawn(move || {
            let client = make_client(c_clk, ScriptedTransport::default());
            client
                .set_query_data::<GetItem>(
                    &worker,
                    Item {
                        id: worker,
                        title: format!("Worker {worker}"),
                        closed: false,
                    },
                )
                .unwrap();
            let cfg = PersistConfig::new("shared.key", "conc-v1", 60_000);
            for _ in 0..4 {
                p.save(
                    &cfg.key,
                    &client.persist_bytes(&cfg.buster, cfg.max_age_ms).unwrap(),
                )
                .unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    // Resulting snapshot must decode cleanly (zero torn reads) and leave zero orphan .tmp files.
    let bytes = persister.load("shared.key").unwrap().unwrap();
    decode_persist_envelope(&bytes).unwrap();
    let tmp_files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmp_files.is_empty(), "orphan tmp files: {tmp_files:?}");

    // Oversized file on disk MUST fail with PersistError::TooLarge rather than OOMing.
    let big_path = persister.path_for_key("oversized.key");
    let big_file = std::fs::File::create(&big_path).unwrap();
    big_file
        .set_len((MAX_PERSIST_ENVELOPE_BYTES as u64) + 16)
        .unwrap();
    drop(big_file);
    assert!(matches!(
        persister.load("oversized.key"),
        Err(PersistError::TooLarge(_))
    ));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn counting_alloc_zero_alloc_hot_paths_and_bounded_codec_allocs() {
    use nativeview_test_support::count_allocs;

    // Positive probe so CountingAlloc is verified active.
    let (_, probe) = count_allocs(|| Vec::<u8>::with_capacity(64));
    assert!(probe >= 1, "CountingAlloc must observe heap allocations");

    let clock = Shared::new(ManualClock::new(10_000));
    let client = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let h = client
        .subscribe::<ListItems>(&1, QueryOptions::default().stale_time_ms(60_000))
        .unwrap();
    client
        .set_query_data::<ListItems>(
            &1,
            vec![Item {
                id: 1,
                title: "A".into(),
                closed: false,
            }],
        )
        .unwrap();
    // Warm up lazy read.
    let _ = client.read::<ListItems>(h);

    // 1. Unattached read path = ZERO allocations.
    let (_, read_allocs) = count_allocs(|| client.read::<ListItems>(h));
    assert_eq!(read_allocs, 0, "unattached read hit must stay 0-alloc");

    // 2. Unattached invalidate_tags_into with pre-sized scratch = ZERO allocations.
    let tags = [Tag64::of("items.list")];
    let mut scratch = Vec::with_capacity(8);
    let (_, inv_allocs) = count_allocs(|| client.invalidate_tags_into(&tags, &mut scratch));
    assert_eq!(
        inv_allocs, 0,
        "unattached invalidate_tags_into must stay 0-alloc"
    );

    // 3. Stack-buffered NVQB encode for InvalidateAll & 4-tag InvalidateTags = ZERO allocations.
    let four_tags = [
        Tag64::of("a"),
        Tag64::of("b"),
        Tag64::of("c"),
        Tag64::of("d"),
    ];
    let (_, enc_all_allocs) = count_allocs(|| {
        with_encoded_sync_packet(1, 10_000, SyncMessageRef::InvalidateAll, |pkt| pkt.len())
            .unwrap()
    });
    assert_eq!(enc_all_allocs, 0, "InvalidateAll stack encode must be 0-alloc");

    let (_, enc_tags_allocs) = count_allocs(|| {
        with_encoded_sync_packet(
            1,
            10_000,
            SyncMessageRef::InvalidateTags(&four_tags),
            |pkt| pkt.len(),
        )
        .unwrap()
    });
    assert_eq!(
        enc_tags_allocs, 0,
        "4-tag InvalidateTags stack encode must be 0-alloc"
    );

    // 4. Applying remote InvalidateTags & InvalidateAll packets WITH matching active slots = ZERO allocations!
    let matching_tags = [Tag64::of("items.list")];
    let pkt_tags_hit =
        encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateTags(&matching_tags)).unwrap();
    let (applied_tags, apply_hit_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_tags_hit).unwrap());
    assert!(applied_tags);
    assert_eq!(
        apply_hit_allocs, 0,
        "remote InvalidateTags matching active slot must be 0-alloc"
    );

    let pkt_all = encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateAll).unwrap();
    let (applied_all, apply_all_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_all).unwrap());
    assert!(applied_all);
    assert_eq!(
        apply_all_allocs, 0,
        "remote InvalidateAll matching active slot must be 0-alloc"
    );

    let pkt_tags =
        encode_sync_packet(999, 10_000, SyncMessageRef::InvalidateTags(&four_tags)).unwrap();
    let (_, apply_miss_allocs) =
        count_allocs(|| client.apply_remote_sync_packet(&pkt_tags).unwrap());
    assert_eq!(
        apply_miss_allocs, 0,
        "remote InvalidateTags with <=32 tags and no active matches must be 0-alloc"
    );

    // 5. Bounded allocations for persist_bytes & restore_persisted_bytes.
    let (blob, persist_allocs) = count_allocs(|| client.persist_bytes("v1", 60_000).unwrap());
    assert!(
        persist_allocs <= 8,
        "persist_bytes should perform bounded allocations (got {persist_allocs})"
    );
    let dst = make_client(Shared::clone(&clock), ScriptedTransport::default());
    let (applied, restore_allocs) =
        count_allocs(|| dst.restore_persisted_bytes(&blob, "v1").unwrap());
    assert_eq!(applied, 1);
    assert!(
        restore_allocs <= 24,
        "restore_persisted_bytes should perform bounded allocations (got {restore_allocs})"
    );
}
