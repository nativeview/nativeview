use super::*;

#[test]
fn hostile_frame0_u32_max_node_count_rejected_without_oom() {
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(1),
        env_hash: 0,
    };
    // 24-byte minimal valid NV02 keyframe + 40-byte signed footer claiming u32::MAX nodes.
    let min_nv02 = minimal_nv02_header(1, 0, 6);
    let hostile = sign_frame0_payload(&min_nv02, u32::MAX, meta);
    assert_eq!(hostile.len(), 64);

    assert!(matches!(
        Frame0File::validate_bytes(&hostile, meta),
        Err(Frame0Miss::Corrupt(_))
    ));
    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    assert!(matches!(
        Frame0File::boot_bytes_into_replica(&hostile, meta, &mut replica),
        Err(Frame0Miss::Corrupt(_))
    ));
    // Direct StoreWireReplica::submit_nv02_frame_with_hint must ALSO bound hostile hints cleanly.
    replica
        .submit_nv02_frame_with_hint(&min_nv02, u32::MAX as usize)
        .expect("bounded hint on empty NV02 must succeed without OOM");
}

#[test]
fn frame0_rejects_delta_frames_and_node_count_mismatch() {
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(5),
        env_hash: 0,
    };
    let delta_hdr = minimal_nv02_header(2, 0, 6);
    assert!(matches!(
        Frame0File::encode_nv02(&delta_hdr, 0, meta),
        Err(PersistenceError::Corrupt(_))
    ));
    let signed_delta = sign_frame0_payload(&delta_hdr, 0, meta);
    assert!(matches!(
        Frame0File::validate_bytes(&signed_delta, meta),
        Err(Frame0Miss::Corrupt(_))
    ));

    // Valid 10-node keyframe whose footer falsely claims 5 nodes (passes payload.len()/4 check
    // but must fail post-decode live-node verification, reset replica, and delete disk file).
    let store = build_store(10);
    let mut raw_nv02 = Vec::new();
    WireEncoder::default().encode_full(&store, &mut raw_nv02);
    let lying_footer = sign_frame0_payload(&raw_nv02, 5, meta);
    let path = temp_file("lying_count.nv02");
    std::fs::write(&path, &lying_footer).expect("write lying frame0");

    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    assert!(matches!(
        Frame0File::boot_into_replica(&path, meta, &mut replica),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert_eq!(
        replica.backend().commits,
        0,
        "lying footer node_count must fail BEFORE backend.commit runs"
    );
    assert_eq!(replica.store().stats().live_nodes, 0);
    assert!(replica.needs_keyframe());
    assert!(
        !path.exists(),
        "mismatched node_count frame0 must be deleted"
    );
}

#[test]
fn frame0_backend_commit_error_preserves_cache_while_corrupt_body_deletes_it() {
    struct FailingCommitBackend;
    impl StoreBackend for FailingCommitBackend {
        fn name(&self) -> &'static str {
            "failing-commit"
        }
        fn set_viewport(&mut self, _: nativeview_abi::SurfaceId, _: Viewport) {}
        fn commit(
            &mut self,
            _: &NodeStore,
            _: &ChangeSet,
        ) -> Result<BackendApplyStats, BackendError> {
            Err(BackendError::Internal("transient gpu surface lost".into()))
        }
        fn reset(&mut self) {}
    }

    let store = build_store(8);
    let meta = Frame0Meta {
        table_schema_hash: core_tables_schema_hash(),
        app_build_id: nativeview_engine::AppBuildId(9),
        env_hash: 0,
    };
    let path = temp_file("backend_err.nv02");
    Frame0File::save(&path, &store, meta).expect("save valid frame0");

    let mut failing = StoreWireReplica::new(FailingCommitBackend, core_realization_order());
    assert!(matches!(
        Frame0File::boot_into_replica(&path, meta, &mut failing),
        Err(Frame0Miss::Backend(ref msg)) if msg.contains("transient gpu surface lost")
    ));
    assert_eq!(
        failing.store().stats().live_nodes,
        0,
        "Backend::commit failure must reset replica so store and backend never diverge"
    );
    assert!(failing.needs_keyframe());
    assert!(
        path.exists(),
        "transient BackendError::commit failure must NOT delete a valid frame0.nv02"
    );

    // Corrupt NV02 body (valid frame == 1 header claiming 1 op, truncated op payload, valid footer XXH64)
    // MUST return Corrupt and delete the corrupt file.
    let mut bad_body = minimal_nv02_header(1, 1, 7);
    bad_body.extend_from_slice(&(1u32 | (16u32 << 16)).to_le_bytes());
    let signed_bad_body = sign_frame0_payload(&bad_body, 0, meta);
    std::fs::write(&path, &signed_bad_body).expect("write corrupt body frame0");
    let mut ok_replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    assert!(matches!(
        Frame0File::boot_into_replica(&path, meta, &mut ok_replica),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert!(
        !path.exists(),
        "corrupt NV02 decode failure must auto-delete frame0.nv02"
    );
}

#[test]
fn hostile_padded_sparse_node_and_resource_frame0_rejected_without_oom() {
    let meta = Frame0Meta::core(nativeview_engine::AppBuildId(0), 0);
    // Pad payload with 16,384 Op::ReleaseResources entries (65 KiB -> session budget ~17 MiB) +
    // 1 Op::CreateNodes at NodeId(600_000) (19.2 MiB > 17 MiB) -> rejected before allocating.
    let pad_count: u32 = 16_384;
    let mut ops_body = Vec::with_capacity((pad_count as usize + 8) * 4);
    ops_body.extend_from_slice(&(5u32 | (pad_count << 16)).to_le_bytes());
    ops_body.extend_from_slice(&pad_count.to_le_bytes());
    ops_body.resize(ops_body.len() + (pad_count as usize) * 4, 0u8);
    ops_body.extend_from_slice(&(3u32 | (1u32 << 16)).to_le_bytes());
    ops_body.extend_from_slice(&1u32.to_le_bytes());
    ops_body.extend_from_slice(&600_000u32.to_le_bytes());

    let total_words = 6 + (ops_body.len() / 4) as u32;
    let mut nv02 = minimal_nv02_header(1, 2, total_words);
    nv02.extend_from_slice(&ops_body);

    // Direct bare-NodeStore WireDecoder check BEFORE any StoreWireReplica::reset():
    // proves rejection happens before growing `nodes` capacity.
    let mut bare_node = NodeStore::replica();
    let mut bare_dec = WireDecoder::default();
    assert_eq!(
        bare_dec.apply(&mut bare_node.tx(), &nv02),
        Err(nativeview_store::wire::WireError::Budget)
    );
    assert_eq!(
        bare_node.capacity(),
        1,
        "direct WireDecoder rejection must not grow bare NodeStore::nodes"
    );

    let hostile = sign_frame0_payload(&nv02, 1, meta);
    let path = temp_file("hostile_sparse_node.nv02");
    std::fs::write(&path, &hostile).expect("write hostile node frame0");
    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    assert!(matches!(
        Frame0File::boot_into_replica(&path, meta, &mut replica),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert_eq!(replica.store().stats().live_nodes, 0);
    assert_eq!(replica.store().capacity(), 1);
    assert_eq!(replica.backend().commits, 0);
    assert!(
        !path.exists(),
        "hostile WireError::Budget frame0 must be auto-removed as Corrupt"
    );

    // Hostile padded ResourceId(400_000) (~22.4 MiB > 17 MiB) using a REAL registered codec
    // (`AriaRelations`) on disk via `Frame0File::boot_into_replica` -> rejected by SessionBudget
    // (non-vacuous: same codec/blob at ResourceId(1) succeeds!), slots stay 1, file deleted.
    use nativeview_store::FlatResource;
    use nativeview_tables::tables::AriaRelations;
    let mut valid_words = Vec::new();
    let sample_rel = AriaRelations { controls: "panel-1".into(), ..Default::default() };
    assert!(sample_rel.write_words(&mut valid_words));
    let valid_blob = nativeview_store::words_as_le_bytes(&valid_words).to_vec();
    let build_res_nv02 = |rid: u32, with_pad: bool| {
        let mut def = Vec::new();
        def.extend_from_slice(&rid.to_le_bytes());
        def.extend_from_slice(&AriaRelations::KIND.lo().to_le_bytes());
        def.extend_from_slice(&AriaRelations::KIND.hi().to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes()); // child_count
        def.extend_from_slice(&(valid_blob.len() as u32).to_le_bytes());
        def.extend_from_slice(&valid_blob);
        while !def.len().is_multiple_of(4) {
            def.push(0);
        }
        let mut ops = Vec::new();
        let mut op_count = 0u32;
        if with_pad {
            ops.extend_from_slice(&(5u32 | (pad_count << 16)).to_le_bytes());
            ops.extend_from_slice(&pad_count.to_le_bytes());
            ops.resize(ops.len() + (pad_count as usize) * 4, 0u8);
            op_count += 1;
        }
        ops.extend_from_slice(&(4u32 | (1u32 << 16)).to_le_bytes());
        ops.extend_from_slice(&((def.len() / 4) as u32).to_le_bytes());
        ops.extend_from_slice(&def);
        op_count += 1;
        let mut nv02 = minimal_nv02_header(1, op_count, 6 + (ops.len() / 4) as u32);
        nv02.extend_from_slice(&ops);
        nv02
    };
    // Sanity check: identical registered AriaRelations payload at ResourceId(1) boots cleanly.
    let valid_res_frame0 = sign_frame0_payload(&build_res_nv02(1, false), 0, meta);
    Frame0File::boot_bytes_into_replica(&valid_res_frame0, meta, &mut replica)
        .expect("registered AriaRelations payload at ResourceId(1) must decode cleanly");

    // Direct bare-NodeStore WireDecoder check BEFORE any StoreWireReplica::reset():
    // proves neither `nodes` nor `resources` slots grew on the rejected hostile payload.
    let hostile_res_nv02 = build_res_nv02(400_000, true);
    let mut bare_res = NodeStore::replica();
    let mut bare_res_dec = WireDecoder::default();
    assert_eq!(
        bare_res_dec.apply(&mut bare_res.tx(), &hostile_res_nv02),
        Err(nativeview_store::wire::WireError::Budget)
    );
    assert_eq!(
        bare_res.capacity(),
        1,
        "direct WireDecoder resource rejection must keep bare NodeStore::nodes == 1"
    );
    assert_eq!(
        bare_res.resources().words_live(),
        0,
        "direct WireDecoder resource rejection must keep bare resources() empty"
    );

    let hostile_res = sign_frame0_payload(&hostile_res_nv02, 0, meta);
    let res_path = temp_file("hostile_sparse_res.nv02");
    std::fs::write(&res_path, &hostile_res).expect("write hostile resource frame0");
    assert!(matches!(
        Frame0File::boot_into_replica(&res_path, meta, &mut replica),
        Err(Frame0Miss::Corrupt(_))
    ));
    assert_eq!(
        replica.store().resources().words_live(),
        0,
        "rejected resource frame0 must keep resources() empty"
    );
    assert!(
        !res_path.exists(),
        "hostile resource WireError::Budget frame0 must be auto-removed as Corrupt"
    );
}

#[test]
fn frame0_budget_overrun_maps_to_corrupt_and_removes_hostile_disk_file() {
    use nativeview_store::wire::{encode_declare_table_entry, WireDecoder, WireError};
    use nativeview_store::NvTable;

    let _ = (<Layout as NvTable>::slot(), <Visual as NvTable>::slot());
    let slot_bytes_per_node =
        (<Layout as NvTable>::DESC.words() + <Visual as NvTable>::DESC.words() + 4)
            * size_of::<u32>()
            + size_of::<nativeview_store::NodeRow>();
    assert!(slot_bytes_per_node > 64);
    let n_nodes: u32 = ((18 * 1024 * 1024) / (slot_bytes_per_node - 64)) as u32;

    let mut decls = Vec::new();
    encode_declare_table_entry(&mut decls, 0, &<Layout as NvTable>::DESC);
    encode_declare_table_entry(&mut decls, 1, &<Visual as NvTable>::DESC);

    let mut ops = Vec::new();
    // Op 1: DeclareTables (opcode=1, count=2)
    ops.extend_from_slice(&(1u32 | (2u32 << 16)).to_le_bytes());
    ops.extend_from_slice(&((decls.len() / 4) as u32).to_le_bytes());
    ops.extend_from_slice(&decls);
    // Op 2: CreateNodes (opcode=3, extended count=n_nodes)
    ops.extend_from_slice(&(3u32 | (0xFFFFu32 << 16)).to_le_bytes());
    ops.extend_from_slice(&(1u32 + n_nodes).to_le_bytes());
    ops.extend_from_slice(&n_nodes.to_le_bytes());
    for id in 1..=n_nodes {
        ops.extend_from_slice(&id.to_le_bytes());
    }
    // Op 3 & 4: Patch (opcode=6) on Layout (wire_slot=0) and Visual (wire_slot=1) for NodeId::ROOT.
    for wire_slot in [0u32, 1u32] {
        ops.extend_from_slice(&(6u32 | (wire_slot << 8) | (1u32 << 16)).to_le_bytes());
        ops.extend_from_slice(&2u32.to_le_bytes());
        ops.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
        ops.extend_from_slice(&0u32.to_le_bytes());
    }

    let mut nv02 = minimal_nv02_header(1, 4, 6 + (ops.len() / 4) as u32);
    nv02.extend_from_slice(&ops);

    let meta = Frame0Meta::core(nativeview_engine::AppBuildId(0), 0);
    let envelope = sign_frame0_payload(&nv02, n_nodes, meta);
    let path = temp_file("budget_overrun.nv02");
    std::fs::write(&path, &envelope).expect("write budget overrun frame0");

    // Prove the raw NV02 payload fails specifically with `WireError::Budget` (not SchemaMismatch
    // or Truncated) so wire format bumps can never silently turn this DoS test vacuous.
    let mut bare = NodeStore::replica();
    let mut bare_dec = WireDecoder::default();
    assert_eq!(
        bare_dec.apply(&mut bare.tx(), &nv02),
        Err(WireError::Budget),
        "hostile frame0 NV02 payload must fail specifically with WireError::Budget"
    );

    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    assert_eq!(
        Frame0File::boot_into_replica(&path, meta, &mut replica).unwrap_err(),
        Frame0Miss::Corrupt("NV02 decode failed")
    );
    assert_eq!(replica.store().stats().live_nodes, 0);
    assert_eq!(replica.backend().commits, 0);
    assert!(replica.needs_keyframe());
    assert!(
        !path.exists(),
        "deterministic WireError::Budget overrun must auto-delete hostile frame0.nv02"
    );
}

#[test]
fn frame0_churned_keyframe_roundtrips_cleanly() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut ids = Vec::with_capacity(2_500);
    {
        let mut tx = store.tx();
        for _ in 0..2_500 {
            ids.push(tx.create());
        }
        tx.commit_into(&mut changes);
    }
    let survivor = *ids.last().expect("survivor node");
    assert!(survivor.index() >= 2_500);
    {
        let mut tx = store.tx();
        for &id in &ids[..ids.len() - 1] {
            tx.remove(id);
        }
        tx.set_children(NodeId::ROOT, &[survivor]);
        tx.edit::<Visual>(survivor)
            .background(Rgba::rgb(12, 34, 56));
        tx.edit::<TextContent>(survivor).text("survived-churn");
        tx.commit_into(&mut changes);
    }

    let meta = Frame0Meta::core(nativeview_engine::AppBuildId(0), 0);
    let path = temp_file("churned_keyframe.nv02");
    let _ = std::fs::remove_file(&path);
    Frame0File::save(&path, &store, meta).expect("save churned frame0");

    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    let (footer, _stats) =
        Frame0File::boot_into_replica(&path, meta, &mut replica).expect("boot churned frame0");
    assert_eq!(footer.node_count, 2);
    assert_eq!(replica.store().stats().live_nodes, 2);
    assert!(replica.store().is_live(survivor));
    assert_eq!(
        replica.store().row::<TextContent>(survivor).text(),
        "survived-churn"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn frame0_keyframe_resets_replica_holding_only_non_root_nodes() {
    let mut replica = StoreWireReplica::new(
        CountingBackend {
            commits: 0,
            last_live: 0,
        },
        core_realization_order(),
    );
    // Build a frame == 1 packet containing ONLY non-root NodeId::new(5, 0) (no ROOT).
    let mut ops = Vec::new();
    ops.extend_from_slice(&(3u32 | (1u32 << 16)).to_le_bytes());
    ops.extend_from_slice(&1u32.to_le_bytes());
    ops.extend_from_slice(&5u32.to_le_bytes());
    let mut non_root_f1 = minimal_nv02_header(1, 1, 6 + (ops.len() / 4) as u32);
    non_root_f1.extend_from_slice(&ops);
    replica
        .submit_nv02_frame(&non_root_f1)
        .expect("submit non-root frame 1");
    assert!(replica.store().is_live(NodeId::new(5, 0)));
    assert!(!replica.store().is_live(NodeId::ROOT));

    // Submitting a fresh frame == 1 keyframe with only ROOT must wipe non-root NodeId::new(5, 0).
    let root_store = build_store(2);
    let mut root_f1 = Vec::new();
    WireEncoder::default().encode_full(&root_store, &mut root_f1);
    replica
        .submit_nv02_frame(&root_f1)
        .expect("fresh keyframe resets non-root live replica");
    assert!(replica.store().is_live(NodeId::ROOT));
    assert!(!replica.store().is_live(NodeId::new(5, 0)));
}

#[test]
fn write_file_atomic_and_create_if_absent_are_crash_safe_and_non_destructive() {
    let dir = temp_file("atomic_dir");
    let _ = std::fs::remove_dir_all(&dir);
    let nested = dir.join("sub").join("data.nv");

    // 1. Creates missing parent dirs, writes & syncs atomically, leaves zero sibling temp files.
    write_file_atomic(&nested, b"v1-bytes", true).expect("atomic write v1");
    assert_eq!(std::fs::read(&nested).unwrap(), b"v1-bytes");

    // 2. Replaces existing file atomically (both sync=false and sync=true).
    write_file_atomic(&nested, b"v2-longer-bytes", false).expect("atomic write v2");
    assert_eq!(std::fs::read(&nested).unwrap(), b"v2-longer-bytes");
    write_file_atomic(&nested, b"v3", true).expect("atomic write v3");
    assert_eq!(std::fs::read(&nested).unwrap(), b"v3");

    // 3. `create_file_atomic_if_absent` never clobbers an existing file and leaves zero temp files.
    let created_existing =
        create_file_atomic_if_absent(&nested, b"must-not-overwrite", true).expect("if_absent");
    assert!(!created_existing);
    assert_eq!(std::fs::read(&nested).unwrap(), b"v3");

    let fresh = dir.join("sub").join("fresh.nv");
    let created_fresh = create_file_atomic_if_absent(&fresh, b"initial-seed", true)
        .expect("create fresh file");
    assert!(created_fresh);
    assert_eq!(std::fs::read(&fresh).unwrap(), b"initial-seed");

    // 4. Rejects missing file name and failing rename over directory with zero leftover temp files.
    assert!(matches!(
        write_file_atomic(Path::new(""), b"x", true),
        Err(PersistenceError::Io(_))
    ));
    let dir_target = dir.join("sub").join("existing_dir");
    std::fs::create_dir(&dir_target).unwrap();
    assert!(matches!(
        write_file_atomic(&dir_target, b"x", true),
        Err(PersistenceError::Io(_))
    ));

    let mut entries: Vec<String> = std::fs::read_dir(dir.join("sub"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(entries, vec!["data.nv", "existing_dir", "fresh.nv"]);

    let _ = std::fs::remove_dir_all(&dir);
}
