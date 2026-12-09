use super::*;

#[test]
fn state_file_atomic_roundtrip_schema_mismatch_corrupt_recovery_and_reset() {
    let path = temp_file("state.nv");
    let _ = std::fs::remove_file(&path);

    let mut sf = StateFile::open(&path, 7).expect("open fresh StateFile");
    assert_eq!(sf.generation(), 0);
    assert!(!sf.recovery_stats().loaded_from_disk);
    assert_eq!(sf.load().expect("load empty"), None);

    let out1 = sf.save(b"gen-1-payload").expect("save gen 1");
    assert_eq!(out1.generation, 1);
    assert_eq!(
        out1.byte_len.0,
        STATE_FILE_HEADER_SIZE + b"gen-1-payload".len()
    );
    let out2 = sf.save(b"gen-2-longer-payload").expect("save gen 2");
    assert_eq!(out2.generation, 2);
    assert_eq!(
        sf.load().expect("load gen 2").as_deref(),
        Some(b"gen-2-longer-payload".as_slice())
    );

    // Reopen with matching schema -> loaded_from_disk = true (single-read cached payload).
    let reopened = StateFile::open(&path, 7).expect("reopen matching schema");
    assert!(reopened.recovery_stats().loaded_from_disk);
    assert!(!reopened.recovery_stats().recovered_from_corrupt);
    assert_eq!(
        reopened.load().expect("load reopened").as_deref(),
        Some(b"gen-2-longer-payload".as_slice())
    );

    // Reopen expecting an OLDER schema (expected 6 < on-disk 7 = newer file on disk) ->
    // returns SchemaMismatch WITHOUT deleting or moving user data.
    assert!(matches!(
        StateFile::open(&path, 6),
        Err(PersistenceError::SchemaMismatch {
            expected: 6,
            actual: 7
        })
    ));
    assert!(
        path.exists(),
        "newer on-disk schema mismatch must preserve state file untouched"
    );
    let still_intact = StateFile::open(&path, 7).expect("original schema still readable");
    assert_eq!(
        still_intact.load().expect("load intact").as_deref(),
        Some(b"gen-2-longer-payload".as_slice())
    );

    // Reopen with a NEWER app schema (expected 8 > on-disk 7 = older file on disk) ->
    // rotates on-disk file to `<name>.v7` and keeps persistence active with fresh state.
    let rotated_backup = path.with_file_name(format!(
        "{}.v7",
        path.file_name().unwrap().to_str().unwrap()
    ));
    let _ = std::fs::remove_file(&rotated_backup);
    let mut upgraded = StateFile::open(&path, 8).expect("older schema rotates cleanly");
    assert_eq!(upgraded.recovery_stats().rotated_from_older_schema, Some(7));
    assert!(!upgraded.recovery_stats().loaded_from_disk);
    assert_eq!(upgraded.load().expect("fresh upgraded state"), None);
    assert!(
        rotated_backup.exists(),
        "older schema file must be rotated to .v7 backup"
    );
    upgraded
        .save(b"gen-v8-payload")
        .expect("save under upgraded v8");
    assert_eq!(
        upgraded.load().expect("load v8").as_deref(),
        Some(b"gen-v8-payload".as_slice())
    );
    let _ = std::fs::remove_file(&rotated_backup);
    // Restore schema 7 file for subsequent bit-flip/quarantine checks below.
    assert!(matches!(
        StateFile::open(&path, 7),
        Err(PersistenceError::SchemaMismatch {
            expected: 7,
            actual: 8
        })
    ));
    upgraded.reset().expect("reset before v7 save");
    let mut sf_v7 = StateFile::open(&path, 7).expect("reopen clean v7");
    sf_v7
        .save(b"gen-2-longer-payload")
        .expect("re-save v7 payload");

    // Single bit-flip in header (magic, schema_version, len), checksum, OR payload must report
    // Corrupt (never SchemaMismatch).
    let valid_raw = std::fs::read(&path).expect("read raw state");
    for pos in [0usize, 7, 8, 11, 12, 15, 16, 23, valid_raw.len() - 1] {
        let mut flipped = valid_raw.clone();
        flipped[pos] ^= 0x01;
        assert!(
            matches!(
                StateFile::decode_envelope(&flipped, 7),
                Err(PersistenceError::Corrupt(_))
            ),
            "bit flip at byte {pos} must fail with Corrupt, not SchemaMismatch"
        );
    }
    assert!(matches!(
        StateFile::decode_envelope(&valid_raw[..STATE_FILE_HEADER_SIZE - 1], 7),
        Err(PersistenceError::Corrupt(_))
    ));

    // Corrupt file on disk is quarantined to `<name>.corrupt` on reopen.
    let mut corrupt_raw = valid_raw;
    let last = corrupt_raw.len() - 1;
    corrupt_raw[last] ^= 0x01;
    std::fs::write(&path, &corrupt_raw).expect("write bit-flipped state");

    let backup_path = path.with_file_name(format!(
        "{}.corrupt",
        path.file_name().unwrap().to_str().unwrap()
    ));
    let _ = std::fs::remove_file(&backup_path);
    let recovered = StateFile::open(&path, 7).expect("recover from bit flip");
    assert!(recovered.recovery_stats().recovered_from_corrupt);
    assert_eq!(recovered.load().expect("load recovered"), None);
    assert!(!path.exists());
    assert!(
        backup_path.exists(),
        "corrupt state file must be moved to .corrupt backup instead of silently lost"
    );
    let _ = std::fs::remove_file(&backup_path);

    // I/O error (e.g. path is an existing directory) must return Err(Io) without removing it.
    let dir_path = temp_file("state_is_dir");
    std::fs::create_dir_all(&dir_path).expect("create dir");
    assert!(matches!(
        StateFile::open(&dir_path, 7),
        Err(PersistenceError::Io(_))
    ));
    assert!(dir_path.is_dir(), "I/O error must never delete path");
    let _ = std::fs::remove_dir(&dir_path);

    // write_file_atomic must reject paths with no file name.
    assert!(matches!(
        write_file_atomic(Path::new(""), b"abc", true),
        Err(PersistenceError::Io(ref e)) if e.kind() == std::io::ErrorKind::InvalidInput
    ));

    // Direct quarantine_corrupt() resets both generation() and recovery_stats().generation to 0.
    let q_path = temp_file("state_quarantine.nv");
    let q_backup = q_path.with_file_name(format!(
        "{}.corrupt",
        q_path.file_name().unwrap().to_str().unwrap()
    ));
    let _ = std::fs::remove_file(&q_path);
    let _ = std::fs::remove_file(&q_backup);
    {
        let mut sf_q = StateFile::open(&q_path, 7).expect("open quarantine target");
        sf_q.save(b"v7-payload-1").expect("save 1");
        sf_q.save(b"v7-payload-2").expect("save 2");
        assert_eq!(sf_q.generation(), 2);
    }
    let mut sf_q_reopen = StateFile::open(&q_path, 7).expect("reopen before quarantine");
    assert_eq!(sf_q_reopen.generation(), 1);
    assert_eq!(sf_q_reopen.recovery_stats().generation, 1);
    sf_q_reopen
        .quarantine_corrupt()
        .expect("quarantine_corrupt");
    assert_eq!(sf_q_reopen.generation(), 0);
    assert_eq!(sf_q_reopen.recovery_stats().generation, 0);
    assert!(!sf_q_reopen.recovery_stats().loaded_from_disk);
    assert!(sf_q_reopen.recovery_stats().recovered_from_corrupt);
    assert_eq!(sf_q_reopen.load().expect("load quarantined"), None);
    assert!(!q_path.exists());
    assert!(q_backup.exists());
    let _ = std::fs::remove_file(&q_backup);

    // Reset + in-memory mode.
    let mut mem = StateFile::new_in_memory(3);
    assert!(mem.path().is_none());
    mem.save(b"mem-state").expect("save mem");
    assert_eq!(
        mem.load().expect("load mem").as_deref(),
        Some(b"mem-state".as_slice())
    );
    mem.reset().expect("reset mem");
    assert_eq!(mem.load().expect("load reset mem"), None);
}

#[test]
fn frame0_file_roundtrip_mismatches_and_corrupt_auto_delete() {
    let store = build_store(32);
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(0xDEAD_BEEF_1234_5678),
        env_hash: 0xCAFE_BABE_0000_0001,
    };

    let path = temp_file("frame0.nv02");
    let _ = std::fs::remove_file(&path);

    // NotFound before save.
    assert_eq!(
        Frame0File::read_and_validate(&path, meta).unwrap_err(),
        Frame0Miss::NotFound
    );

    let saved_footer = Frame0File::save(&path, &store, meta).expect("save frame0");
    assert_eq!(saved_footer.node_count, store.stats().live_nodes as u32);
    assert_eq!(saved_footer.flags, 0);

    // Boot from disk into replica -> exact node count parity.
    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        RealizationOrder::default(),
    );
    let (footer, stats) =
        Frame0File::boot_into_replica(&path, meta, &mut replica).expect("boot frame0");
    assert_eq!(footer, saved_footer);
    assert!(stats.mutation_count >= 32);
    assert_eq!(replica.store().stats().live_nodes, store.stats().live_nodes);
    assert_eq!(replica.backend().commits, 1);

    // Footer metadata mismatches on disk must reject cleanly WITHOUT deleting a valid cache file.
    let raw = std::fs::read(&path).expect("read frame0 bytes");
    assert!(matches!(
        Frame0File::read_and_validate(
            &path,
            Frame0Meta {
                table_schema_hash: meta.table_schema_hash ^ 1,
                ..meta
            }
        ),
        Err(Frame0Miss::SchemaMismatch { .. })
    ));
    assert!(matches!(
        Frame0File::boot_into_replica(
            &path,
            Frame0Meta {
                app_build_id: nativeview_engine::AppBuildId(meta.app_build_id.0 ^ 1),
                ..meta
            },
            &mut replica
        ),
        Err(Frame0Miss::BuildIdMismatch { .. })
    ));
    assert!(matches!(
        Frame0File::read_and_validate(
            &path,
            Frame0Meta {
                env_hash: meta.env_hash ^ 1,
                ..meta
            }
        ),
        Err(Frame0Miss::EnvHashMismatch { .. })
    ));
    assert!(
        path.exists(),
        "metadata mismatch must not delete valid cache"
    );

    // Non-zero flags (re-signed with valid XXH64) -> FlagsMismatch.
    let mut flagged = raw.clone();
    let flag_off = flagged.len() - FRAME0_FOOTER_SIZE + 4;
    flagged[flag_off..flag_off + 4].copy_from_slice(&1u32.to_le_bytes());
    let hash_off = flagged.len() - 8;
    let rehash = nativeview_abi::xxh64(&flagged[..hash_off], 0x4E56_4546_524D_3032);
    flagged[hash_off..].copy_from_slice(&rehash.to_le_bytes());
    assert_eq!(
        Frame0File::validate_bytes(&flagged, meta).unwrap_err(),
        Frame0Miss::FlagsMismatch(1)
    );

    // 1. Truncated below footer -> Corrupt + auto-deleted.
    std::fs::write(&path, &raw[..FRAME0_FOOTER_SIZE - 1]).expect("write truncated");
    assert!(matches!(
        Frame0File::read_and_validate(&path, meta),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert!(!path.exists(), "truncated frame0 must be auto-deleted");

    // 2. Single bit-flip in payload -> Corrupt + auto-deleted.
    let mut flip_payload = raw.clone();
    flip_payload[12] ^= 0x01;
    std::fs::write(&path, &flip_payload).expect("write payload flip");
    assert!(matches!(
        Frame0File::read_and_validate(&path, meta),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert!(
        !path.exists(),
        "payload-corrupt frame0 must be auto-deleted"
    );

    // 3. Single bit-flip in footer metadata -> Corrupt + auto-deleted.
    let mut flip_meta = raw.clone();
    let meta_off = flip_meta.len() - FRAME0_FOOTER_SIZE + 10;
    flip_meta[meta_off] ^= 0x80;
    std::fs::write(&path, &flip_meta).expect("write footer meta flip");
    assert!(matches!(
        Frame0File::read_and_validate(&path, meta),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert!(
        !path.exists(),
        "footer-meta-corrupt frame0 must be auto-deleted"
    );

    // 4. Single bit-flip in footer checksum -> Corrupt + auto-deleted.
    let mut flip_hash = raw;
    let last = flip_hash.len() - 1;
    flip_hash[last] ^= 0x04;
    std::fs::write(&path, &flip_hash).expect("write checksum flip");
    assert!(matches!(
        Frame0File::read_and_validate(&path, meta),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert!(
        !path.exists(),
        "checksum-corrupt frame0 must be auto-deleted"
    );
}

#[test]
fn frame0_decode_into_presized_store_has_o1_allocations_1k_vs_5k() {
    // Positive probe verifying CountingAlloc actually observes allocations on this thread.
    let (_, probe_allocs) = count_allocs(|| {
        let mut v = Vec::<u8>::with_capacity(64);
        v.push(1);
        v
    });
    assert!(
        probe_allocs >= 1,
        "CountingAlloc probe must observe >= 1 allocation"
    );

    let store_1k = build_store(1_000);
    let store_5k = build_store(5_000);
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(42),
        env_hash: 99,
    };
    let bytes_1k = Frame0File::encode(&store_1k, meta).expect("encode 1k");
    let bytes_5k = Frame0File::encode(&store_5k, meta).expect("encode 5k");

    let decode_measure = |bytes: &[u8]| -> (usize, usize) {
        let mut target = NodeStore::replica();
        let mut decoder = WireDecoder::default();
        let mut changes = ChangeSet::default();
        let (live, allocs) = count_allocs(|| {
            let (footer, payload) =
                Frame0File::validate_bytes(bytes, meta).expect("valid frame0 bytes");
            target
                .reserve_for_frame0(footer.node_count as usize, payload.len())
                .expect("reserve store");
            changes
                .reserve_for_frame0(footer.node_count as usize, payload.len())
                .expect("reserve changes");
            let mut tx = target.tx();
            decoder
                .apply(&mut tx, payload)
                .expect("decode NV02 into pre-sized NodeStore");
            tx.commit_into(&mut changes);
            target.stats().live_nodes
        });
        (live, allocs)
    };

    // Sanity-check encode_nv02 helper too.
    let mut raw_nv02 = Vec::new();
    WireEncoder::default().encode_full(&store_1k, &mut raw_nv02);
    let wrapped =
        Frame0File::encode_nv02(&raw_nv02, store_1k.stats().live_nodes as u32, meta).expect("wrap");
    assert_eq!(wrapped, bytes_1k);

    let (live_1k, allocs_1k) = decode_measure(&bytes_1k);
    let (live_5k, allocs_5k) = decode_measure(&bytes_5k);
    eprintln!("[persistence] NV02 decode allocs: 1k={allocs_1k}, 5k={allocs_5k}");
    assert_eq!(live_1k, 1_001);
    assert_eq!(live_5k, 5_001);
    assert!(allocs_1k >= 1);
    assert_eq!(
        allocs_5k, allocs_1k,
        "Frame-0 NV02 decode allocations must be strictly constant after pre-sizing: 1k={allocs_1k}, 5k={allocs_5k}"
    );
}

