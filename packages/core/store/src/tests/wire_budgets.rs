use super::*;

#[test]
fn wire_decoder_rejects_hostile_sparse_node_and_resource_keyframes_before_allocating() {
    use crate::wire::{Op, WireDecoder, WireError};

    // 1. Hostile padded keyframe jumping to NodeId(600_000): 600_000 * 32 B = 19.2 MiB >
    //    (16 MiB + 32 KiB * 16 = 16.5 MiB) -> rejected with WireError::Budget before allocating.
    let pad_body = vec![0u8; 8_192 * 4];
    let create_body = 600_000u32.to_le_bytes();
    let frame = build_wire_frame(&[
        (Op::ReleaseResources as u8, 0, 8_192, &pad_body),
        (Op::CreateNodes as u8, 0, 1, &create_body),
    ]);

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut tx = replica.tx();
    assert_eq!(dec.apply(&mut tx, &frame), Err(WireError::Budget));
    assert_eq!(tx.store().capacity(), 1);

    // 2. Hostile padded keyframe jumping to ResourceId(400_000): 400_000 * ENTRY_BYTES (~56 B) =
    //    ~22.4 MiB > (16 MiB + 64 KiB * 16 = 17 MiB) -> rejected with WireError::Budget before
    //    allocating; ResourceId(0) short-circuits to Resource; ResourceId(1 << 20) hits Budget.
    let shadow_blob = Shadows(vec![1.0]).to_le_bytes();
    let build_res_op = |rid: u32| {
        let mut def_res = Vec::new();
        def_res.extend_from_slice(&rid.to_le_bytes());
        def_res.extend_from_slice(&Shadows::KIND.lo().to_le_bytes());
        def_res.extend_from_slice(&Shadows::KIND.hi().to_le_bytes());
        def_res.extend_from_slice(&0u32.to_le_bytes());
        def_res.extend_from_slice(&0u32.to_le_bytes()); // child_count
        def_res.extend_from_slice(&(shadow_blob.len() as u32).to_le_bytes());
        def_res.extend_from_slice(&shadow_blob);
        def_res
    };
    let res_pad = vec![0u8; 16_384 * 4];
    let def_400k = build_res_op(400_000);
    let res_frame = build_wire_frame(&[
        (Op::ReleaseResources as u8, 0, 16_384, &res_pad),
        (Op::DefineResources as u8, 0, 1, &def_400k),
    ]);
    let mut res_replica = NodeStore::replica();
    let mut res_dec = WireDecoder::default();
    let mut res_tx = res_replica.tx();
    assert_eq!(
        res_dec.apply(&mut res_tx, &res_frame),
        Err(WireError::Budget)
    );
    assert_eq!(res_tx.store().resources().slots(), 1);

    let def_over_cap = build_res_op(1 << 20);
    let cap_frame = build_wire_frame(&[(Op::DefineResources as u8, 0, 1, &def_over_cap)]);
    let mut cap_replica = NodeStore::replica();
    let mut cap_dec = WireDecoder::default();
    let mut cap_tx = cap_replica.tx();
    assert_eq!(
        cap_dec.apply(&mut cap_tx, &cap_frame),
        Err(WireError::Budget)
    );

    let def_zero = build_res_op(0);
    let zero_frame = build_wire_frame(&[(Op::DefineResources as u8, 0, 1, &def_zero)]);
    let mut z_replica = NodeStore::replica();
    let mut z_dec = WireDecoder::default();
    let mut z_tx = z_replica.tx();
    assert_eq!(
        z_dec.apply(&mut z_tx, &zero_frame),
        Err(WireError::Resource { id: 0, kind: 0 })
    );

    // 3. Sparse byte-count overflow surfaces WireError::Budget before touching the allocator,
    //    while an in-`usize` un-reservable request under an unbounded budget surfaces
    //    WireError::Alloc and dense budget overrun surfaces WireError::Budget cleanly.
    let mut store = NodeStore::new();
    let sparse_slot = Text::slot();
    let mut huge_budget = crate::wire::budget::SessionBudget::with_limit(usize::MAX);
    assert_eq!(
        store.reserve_column_bulk(
            sparse_slot,
            usize::MAX / 2,
            usize::MAX / 2,
            &mut huge_budget
        ),
        Err(WireError::Budget)
    );
    let unreservable = (isize::MAX as usize) / 256;
    assert_eq!(
        store.reserve_column_bulk(sparse_slot, unreservable, unreservable, &mut huge_budget),
        Err(WireError::Alloc)
    );
    let dense_slot = Visual::slot();
    let mut tiny_budget = crate::wire::budget::SessionBudget::with_limit(16);
    assert_eq!(
        store.reserve_column_bulk(dense_slot, 1, 1024, &mut tiny_budget),
        Err(WireError::Budget)
    );
}

#[test]
fn wire_dynamic_dense_tables_forced_sparse_and_static_dense_budget_rejects_amplification() {
    use crate::wire::{Op, WireDecoder, WireError};

    // Part A: 32 wire-declared dynamic tables claiming Storage::Dense (32 words each) over 4,096
    // nodes with 1 patched node each must stay Storage::Sparse (row_count == 1, zero dense blow-up).
    let n_nodes: u32 = 4_096;
    let mut create_body = Vec::with_capacity((n_nodes as usize) * 4);
    for id in 1..=n_nodes {
        create_body.extend_from_slice(&id.to_le_bytes());
    }
    let mut decls = Vec::new();
    for i in 0..32u8 {
        let key = nativeview_hash::Key64(0xCAFE_D000_0000_0000 + u64::from(i));
        let name = format!("hostile.dyn.dense.{i:02}");
        crate::wire::DeclareTableWire {
            key,
            schema_hash: 0x100 + u64::from(i),
            wire_slot: crate::table::TableSlot(i),
            storage: 0, // Dense
            flags: 0,
            words: 32,
            str_words: 0,
            resource_words: 0,
            realization_priority: 0,
            defaults: &[0u32; 32],
            word_effects: &[1u8; 32],
            name: &name,
        }
        .encode(&mut decls);
    }
    let mut patch_root = Vec::new();
    patch_root.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
    patch_root.extend_from_slice(&0u32.to_le_bytes());

    let mut ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(34);
    ops.push((Op::DeclareTables as u8, 0, 32, &decls));
    ops.push((Op::CreateNodes as u8, 0, n_nodes, &create_body));
    for i in 0..32u8 {
        ops.push((Op::Patch as u8, i, 1, &patch_root));
    }
    let dyn_frame = build_wire_frame(&ops);

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &dyn_frame)
            .expect("dynamic dense tables decode safely as sparse");
        tx.commit_into(&mut changes);
    }
    let dyn_cols: Vec<_> = replica
        .columns
        .iter()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
        .flatten()
        .collect();
    assert_eq!(dyn_cols.len(), 32);
    for col in dyn_cols {
        assert!(
            !col.is_dense(),
            "wire-declared dynamic table must always use sparse storage"
        );
        assert_eq!(
            col.row_count(),
            1,
            "sparse dynamic column must allocate only 1 row, not {n_nodes}"
        );
    }

    // Re-declaring dynamic table 0 with mismatched storage flag must still fail SchemaMismatch.
    let mut mismatch_decl = Vec::new();
    let key0 = nativeview_hash::Key64(0xCAFE_D000_0000_0000);
    crate::wire::DeclareTableWire {
        key: key0,
        schema_hash: 0x100,
        wire_slot: crate::table::TableSlot(0),
        storage: 1, // Sparse instead of originally declared Dense
        flags: 0,
        words: 32,
        str_words: 0,
        resource_words: 0,
        realization_priority: 0,
        defaults: &[0u32; 32],
        word_effects: &[1u8; 32],
        name: "hostile.dyn.dense.00",
    }
    .encode(&mut mismatch_decl);
    let mismatch_frame = build_wire_frame(&[(Op::DeclareTables as u8, 0, 1, &mismatch_decl)]);
    {
        let mut tx = replica.tx();
        assert_eq!(
            dec.apply(&mut tx, &mismatch_frame),
            Err(WireError::SchemaMismatch { key: key0.0 })
        );
    }

    // Part B: Static Dense 32-word table amplification exceeds session slot budget and
    // returns WireError::Budget BEFORE allocating the dense column.
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "test.wire.dense_budget_32w", storage = "dense")]
    struct BigDense32 {
        #[effect(paint)]
        w00: u32,
        #[effect(paint)]
        w01: u32,
        #[effect(paint)]
        w02: u32,
        #[effect(paint)]
        w03: u32,
        #[effect(paint)]
        w04: u32,
        #[effect(paint)]
        w05: u32,
        #[effect(paint)]
        w06: u32,
        #[effect(paint)]
        w07: u32,
        #[effect(paint)]
        w08: u32,
        #[effect(paint)]
        w09: u32,
        #[effect(paint)]
        w10: u32,
        #[effect(paint)]
        w11: u32,
        #[effect(paint)]
        w12: u32,
        #[effect(paint)]
        w13: u32,
        #[effect(paint)]
        w14: u32,
        #[effect(paint)]
        w15: u32,
        #[effect(paint)]
        w16: u32,
        #[effect(paint)]
        w17: u32,
        #[effect(paint)]
        w18: u32,
        #[effect(paint)]
        w19: u32,
        #[effect(paint)]
        w20: u32,
        #[effect(paint)]
        w21: u32,
        #[effect(paint)]
        w22: u32,
        #[effect(paint)]
        w23: u32,
        #[effect(paint)]
        w24: u32,
        #[effect(paint)]
        w25: u32,
        #[effect(paint)]
        w26: u32,
        #[effect(paint)]
        w27: u32,
        #[effect(paint)]
        w28: u32,
        #[effect(paint)]
        w29: u32,
        #[effect(paint)]
        w30: u32,
        #[effect(paint)]
        w31: u32,
    }
    let big_slot = BigDense32::slot();
    let big_decl = encode_table_decl(&BigDense32::DESC, 0);
    // 250_000 nodes -> ~1.00 MiB wire -> budget ~32.8 MiB; 250_001 * 136 B = ~34.0 MiB > budget.
    let big_n: u32 = 250_000;
    let mut big_create = Vec::with_capacity((big_n as usize) * 4);
    for id in 1..=big_n {
        big_create.extend_from_slice(&id.to_le_bytes());
    }
    let budget_frame = build_wire_frame(&[
        (Op::DeclareTables as u8, 0, 1, &big_decl),
        (Op::CreateNodes as u8, 0, big_n, &big_create),
        (Op::Patch as u8, 0, 1, &patch_root),
    ]);
    let mut budget_replica = NodeStore::replica();
    let mut budget_dec = WireDecoder::default();
    {
        let mut tx = budget_replica.tx();
        assert_eq!(
            budget_dec.apply(&mut tx, &budget_frame),
            Err(WireError::Budget)
        );
    }
    assert_eq!(
        budget_replica.columns[big_slot.0 as usize]
            .as_ref()
            .map_or(0, |c| c.row_count()),
        0,
        "dense column must not be allocated when session slot budget is exceeded"
    );

    // Part C (P1 #2): Relaying a wire-declared dynamic `Storage::Dense` table preserves
    // `Storage::Dense` on the wire via `encode_full` (no SchemaMismatch on a downstream peer that
    // statically registered the table as Dense) while the intermediate relay backs it sparsely.
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "test.wire.relay_dense_fidelity", storage = "dense")]
    struct RelayDense {
        #[effect(paint)]
        val: u32,
    }
    assert!(
        crate::slot_of(RelayDense::DESC.key).is_none(),
        "RelayDense must start unregistered so intermediate relay allocates a dynamic slot"
    );
    let relay_decl = encode_table_decl(&RelayDense::DESC, 0);
    let create_root = NodeId::ROOT.raw().to_le_bytes();
    let mut patch_val = Vec::new();
    patch_val.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
    patch_val.extend_from_slice(&1u32.to_le_bytes()); // mask: word 0
    patch_val.extend_from_slice(&0xCAFE_1234u32.to_le_bytes());
    let incoming = build_wire_frame(&[
        (Op::DeclareTables as u8, 0, 1, &relay_decl),
        (Op::CreateNodes as u8, 0, 1, &create_root),
        (Op::Patch as u8, 0, 1, &patch_val),
    ]);

    let mut relay_store = NodeStore::replica();
    let mut relay_dec = WireDecoder::default();
    {
        let mut tx = relay_store.tx();
        relay_dec
            .apply(&mut tx, &incoming)
            .expect("intermediate relay decodes dynamic dense table");
        tx.commit_into(&mut changes);
    }
    let relay_col = relay_store
        .columns
        .iter()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
        .flatten()
        .find(|c| c.desc.key() == RelayDense::DESC.key)
        .expect("dynamic RelayDense column");
    assert!(
        !relay_col.is_dense(),
        "intermediate relay must back dynamic Dense table sparsely"
    );
    assert_eq!(relay_col.row_count(), 1);
    assert_eq!(
        relay_col.desc.storage(),
        nativeview_abi::table::Storage::Dense,
        "TableMeta::storage() must preserve declared wire Storage::Dense for relaying"
    );

    let mut relayed_bytes = Vec::new();
    crate::wire::WireEncoder::default().encode_full(&relay_store, &mut relayed_bytes);

    // Downstream peer compiles & registers RelayDense statically as Storage::Dense.
    let static_relay_slot = RelayDense::slot();
    let mut peer_b = NodeStore::replica();
    let mut peer_b_dec = WireDecoder::default();
    {
        let mut tx = peer_b.tx();
        peer_b_dec
            .apply(&mut tx, &relayed_bytes)
            .expect("downstream peer with static Dense table must accept relayed keyframe");
        tx.commit_into(&mut changes);
    }
    assert_eq!(peer_b.row::<RelayDense>(NodeId::ROOT).val(), 0xCAFE_1234);
    assert!(
        peer_b.columns[static_relay_slot.0 as usize]
            .as_ref()
            .expect("peer_b static column")
            .is_dense()
    );
}

#[test]
fn dense_reserve_bulk_repeated_root_patches_and_empty_patch_do_not_inflate_rows() {
    use crate::wire::{Op, WireDecoder};

    let vis_slot = Visual::slot();
    let vis_decl = encode_table_decl(&Visual::DESC, 0);
    let create_root = NodeId::ROOT.raw().to_le_bytes();

    // 1. Empty Op::Patch (count == 0) must return Ok(()) without lazily allocating the column.
    let empty_patch_frame = build_wire_frame(&[
        (Op::DeclareTables as u8, 0, 1, &vis_decl),
        (Op::CreateNodes as u8, 0, 1, &create_root),
        (Op::Patch as u8, 0, 0, &[]),
        (Op::SetStrings as u8, 0, 0, &[]),
    ]);
    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &empty_patch_frame)
            .expect("empty Patch/SetStrings succeeds");
        tx.commit_into(&mut changes);
    }
    assert!(
        replica.columns[vis_slot.0 as usize].is_none(),
        "empty Op::Patch / Op::SetStrings must not allocate column"
    );

    // 2. 1,000 repeated (NodeId::ROOT, mask = 0) patches on a 1-node store must keep dense
    //    row_count() <= 64 instead of inflating to expected_rows + 1 (1,001).
    let repeat_count: u32 = 1_000;
    let mut repeated_body = Vec::with_capacity((repeat_count as usize) * 8);
    for _ in 0..repeat_count {
        repeated_body.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
        repeated_body.extend_from_slice(&0u32.to_le_bytes());
    }
    let repeat_frame = build_wire_frame(&[
        (Op::Patch as u8, 0, repeat_count, &repeated_body),
        (Op::Patch as u8, 0, repeat_count, &repeated_body),
    ]);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &repeat_frame)
            .expect("repeated ROOT patches succeed");
        tx.commit_into(&mut changes);
    }
    let col = replica.columns[vis_slot.0 as usize]
        .as_ref()
        .expect("Visual dense column");
    assert!(
        col.row_count() <= 64,
        "repeated patches to NodeId::ROOT must keep dense row_count() <= 64, got {}",
        col.row_count()
    );

    // 3. Two-op sparse Patch frame including NodeId::new(300, 0) (>= 256, page 1) in Op 2 exercises
    //    fallible try_writer -> try_attach + PagedIndex::try_set's dir resize and new-page branch.
    let text_slot = Text::slot();
    let text_decl = encode_table_decl(&Text::DESC, 1);
    let mut nodes_body = Vec::new();
    for id in 2..=65u32 {
        nodes_body.extend_from_slice(&id.to_le_bytes());
    }
    nodes_body.extend_from_slice(&300u32.to_le_bytes());
    let mut op1_patch = Vec::new();
    op1_patch.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
    op1_patch.extend_from_slice(&0u32.to_le_bytes());
    let mut op2_patch = Vec::new();
    for id in 2..=65u32 {
        op2_patch.extend_from_slice(&id.to_le_bytes());
        op2_patch.extend_from_slice(&0u32.to_le_bytes());
    }
    op2_patch.extend_from_slice(&300u32.to_le_bytes());
    op2_patch.extend_from_slice(&0u32.to_le_bytes());
    let two_op_sparse = build_wire_frame_num(
        3,
        &[
            (Op::DeclareTables as u8, 0, 1, &text_decl),
            (Op::CreateNodes as u8, 0, 65, &nodes_body),
            (Op::Patch as u8, 1, 1, &op1_patch),
            (Op::Patch as u8, 1, 65, &op2_patch),
        ],
    );
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &two_op_sparse)
            .expect("two-op sparse frame succeeds via try_writer -> try_attach + try_set");
        tx.commit_into(&mut changes);
    }
    assert!(replica.has::<Text>(NodeId::new(300, 0)));
    assert_eq!(
        replica.columns[text_slot.0 as usize]
            .as_ref()
            .expect("Text sparse column")
            .row_count(),
        66
    );
}

#[test]
fn wire_detach_on_high_index_node_across_sparse_and_dynamic_tables_dedups_sparsely() {
    use crate::wire::{Op, WireDecoder};

    // Frame 1: create high-index NodeId::new(100_000, 0) (3.2 MiB << 16 MiB), declare 32 dynamic sparse
    // tables + static sparse Text, and attach all 33 to NodeId::new(100_000, 0).
    let high_id = NodeId::new(100_000, 0);
    let create_body = high_id.raw().to_le_bytes();
    let text_slot = Text::slot();
    let mut decls = encode_table_decl(&Text::DESC, 0);
    for i in 1..=32u8 {
        let key = nativeview_hash::Key64(0xCAFE_E000_0000_0000 + u64::from(i));
        let name = format!("sparse.detach.{i:02}");
        crate::wire::DeclareTableWire {
            key,
            schema_hash: 0x200 + u64::from(i),
            wire_slot: crate::table::TableSlot(i),
            storage: 1, // Sparse
            flags: 0,
            words: 1,
            str_words: 0,
            resource_words: 0,
            realization_priority: 0,
            defaults: &[0],
            word_effects: &[1],
            name: &name,
        }
        .encode(&mut decls);
    }
    let mut patch_high = Vec::new();
    patch_high.extend_from_slice(&high_id.raw().to_le_bytes());
    patch_high.extend_from_slice(&0u32.to_le_bytes());

    let mut f1_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(35);
    f1_ops.push((Op::DeclareTables as u8, 0, 33, &decls));
    f1_ops.push((Op::CreateNodes as u8, 0, 1, &create_body));
    for wire_slot in 0..=32u8 {
        f1_ops.push((Op::Patch as u8, wire_slot, 1, &patch_high));
    }
    let f1 = build_wire_frame_num(1, &f1_ops);

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f1).expect("apply frame 1");
        tx.commit_into(&mut changes);
    }

    // Frame 2: detach across all 33 sparse tables; also detach->re-attach->detach slot 0 (must
    // dedup to 1 entry), detach->re-attach slot 1 (must NOT appear in ChangeSet::detached), and
    // CreateNodes + Patch + Detach on a brand-new CREATED node (must NOT appear in detached).
    let fresh_id = NodeId::new(100_001, 0);
    let fresh_create = fresh_id.raw().to_le_bytes();
    let mut fresh_patch = Vec::new();
    fresh_patch.extend_from_slice(&fresh_id.raw().to_le_bytes());
    fresh_patch.extend_from_slice(&0u32.to_le_bytes());
    let fresh_detach = fresh_id.raw().to_le_bytes();

    let detach_body = high_id.raw().to_le_bytes();
    let mut f2_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(41);
    // Slot 0 (Text): Detach -> Patch -> Detach => single deduplicated detached entry.
    f2_ops.push((Op::Detach as u8, 0, 1, &detach_body));
    f2_ops.push((Op::Patch as u8, 0, 1, &patch_high));
    f2_ops.push((Op::Detach as u8, 0, 1, &detach_body));
    // Same-frame CREATED node: CreateNodes -> Patch -> Detach on Text => zero detached entry.
    f2_ops.push((Op::CreateNodes as u8, 0, 1, &fresh_create));
    f2_ops.push((Op::Patch as u8, 0, 1, &fresh_patch));
    f2_ops.push((Op::Detach as u8, 0, 1, &fresh_detach));
    // Slot 1 (dynamic): Detach -> Patch => stays attached, zero detached entry.
    f2_ops.push((Op::Detach as u8, 1, 1, &detach_body));
    f2_ops.push((Op::Patch as u8, 1, 1, &patch_high));
    // Slots 2..=32: plain Detach.
    for wire_slot in 2..=32u8 {
        f2_ops.push((Op::Detach as u8, wire_slot, 1, &detach_body));
    }
    let f2 = build_wire_frame_num(2, &f2_ops);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f2).expect("apply frame 2 detaches");
        tx.commit_into(&mut changes);
    }

    assert!(!replica.has::<Text>(fresh_id));
    assert_eq!(
        changes
            .table(text_slot)
            .expect("Text table changes")
            .detached,
        vec![high_id],
        "detach->re-attach->detach must deduplicate and same-frame CREATED node must not emit detached"
    );
    let mut reattached_seen = 0usize;
    let mut detached_dyn_seen = 0usize;
    for (idx, col) in replica
        .columns
        .iter()
        .enumerate()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
    {
        let Some(col) = col else { continue };
        let slot = TableSlot(idx as u8);
        assert!(
            col.detached.capacity() <= 8,
            "sparse column detached buffer must stay O(1), not dense"
        );
        if col.row_count() == 1 {
            reattached_seen += 1;
            assert!(
                changes.table(slot).is_none_or(|t| t.detached.is_empty()),
                "re-attached table must not report detached in ChangeSet"
            );
        } else {
            assert_eq!(col.row_count(), 0);
            detached_dyn_seen += 1;
            assert_eq!(
                changes.table(slot).expect("detached dyn change").detached,
                vec![high_id]
            );
        }
    }
    assert_eq!(reattached_seen, 1);
    assert_eq!(detached_dyn_seen, 31);
}

