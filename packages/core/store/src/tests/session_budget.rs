use super::*;

#[test]
fn session_budget_allows_churned_keyframes_and_blocks_multiframe_stride_1024_amplification() {
    use crate::wire::{Op, WireDecoder, WireEncoder, WireError};

    // 1. Legitimate churned keyframe (create 2,500 nodes, remove 2..2499; define & drop 2,000
    //    resources keeping the last one) must round-trip cleanly via encode_full() into a fresh
    //    replica without hitting any arbitrary +1024 index cap.
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut created_ids = Vec::with_capacity(2_500);
    {
        let mut tx = src.tx();
        for _ in 0..2_500 {
            created_ids.push(tx.create());
        }
        tx.commit_into(&mut changes);
    }
    let last_node = *created_ids.last().expect("last churned node");
    assert!(last_node.index() >= 2_500);
    {
        let mut tx = src.tx();
        for &id in &created_ids[..created_ids.len() - 1] {
            tx.remove(id);
        }
        tx.set_children(NodeId::ROOT, &[last_node]);
        tx.commit_into(&mut changes);
    }
    // Churn 2,000 resources in one frame, then attach the last one so its ResourceId is > 2,000.
    let mut last_shadow = Shadows(vec![0.0]);
    {
        let mut tx = src.tx();
        for i in 1..=2_000u32 {
            let s = Shadows(vec![i as f32]);
            tx.edit::<Visual>(last_node).shadows(Some(&s));
            last_shadow = Shadows(vec![i as f32]);
        }
        tx.commit_into(&mut changes);
    }
    let last_rid = src.row::<Visual>(last_node).shadows();
    assert!(
        last_rid.0 >= 2_000,
        "expected churned ResourceId >= 2,000, got {}",
        last_rid.0
    );

    let mut keyframe = Vec::new();
    WireEncoder::default().encode_full(&src, &mut keyframe);
    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &keyframe)
            .expect("churned keyframe must round-trip cleanly under SessionBudget");
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        replica.live_nodes().collect::<Vec<_>>(),
        vec![NodeId::ROOT, last_node]
    );
    assert_eq!(
        replica.resource::<Shadows>(replica.row::<Visual>(last_node).shadows()),
        Some(last_shadow.0.clone())
    );

    // 2. Multi-frame stride-1024 node + dense-Visual attack (spoofing frame == 1 on every delta
    //    to prove non-fresh stores NEVER refill the 16 MiB base!) must hit WireError::Budget.
    let vis_decl = encode_table_decl(&Visual::DESC, 0);
    let mut atk_store = NodeStore::replica();
    let mut atk_dec = WireDecoder::default();
    let mut hit_budget_at = None;
    for step in 0..500u32 {
        let nid = (step + 1) * 1_024;
        let create = nid.to_le_bytes();
        let mut patch = Vec::new();
        patch.extend_from_slice(&nid.to_le_bytes());
        patch.extend_from_slice(&0u32.to_le_bytes());
        let frame = if step == 0 {
            build_wire_frame_num(
                1,
                &[
                    (Op::DeclareTables as u8, 0, 1, &vis_decl),
                    (Op::CreateNodes as u8, 0, 1, &create),
                    (Op::Patch as u8, 0, 1, &patch),
                ],
            )
        } else {
            // Alternate spoofed frame == 1 and normal delta frame numbers.
            let fnum = if step % 2 == 0 {
                1
            } else {
                u64::from(step + 1)
            };
            build_wire_frame_num(
                fnum,
                &[
                    (Op::CreateNodes as u8, 0, 1, &create),
                    (Op::Patch as u8, 0, 1, &patch),
                ],
            )
        };
        let mut tx = atk_store.tx();
        match atk_dec.apply(&mut tx, &frame) {
            Ok(_) => tx.commit_into(&mut changes),
            Err(WireError::Budget) => {
                hit_budget_at = Some(step);
                break;
            }
            Err(other) => panic!("unexpected error on stride-1024 step {step}: {other:?}"),
        }
    }
    assert!(
        hit_budget_at.is_some(),
        "500-frame stride-1024 node+dense stream must hit WireError::Budget"
    );
    assert!(
        atk_store.capacity() < 300_000,
        "stride-1024 stream must cap store capacity, got {}",
        atk_store.capacity()
    );

    // 3. Multi-frame stride-1024 resource attack must hit WireError::Budget well before 500 frames.
    let blob = Shadows(vec![42.0]).to_le_bytes();
    let mut res_store = NodeStore::replica();
    let mut res_dec = WireDecoder::default();
    let mut res_hit_at = None;
    for step in 0..500u32 {
        let rid = (step + 1) * 1_024;
        let mut def = Vec::new();
        def.extend_from_slice(&rid.to_le_bytes());
        def.extend_from_slice(&Shadows::KIND.lo().to_le_bytes());
        def.extend_from_slice(&Shadows::KIND.hi().to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes()); // child_count
        def.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        def.extend_from_slice(&blob);
        let frame = build_wire_frame_num(
            u64::from(step + 1),
            &[(Op::DefineResources as u8, 0, 1, &def)],
        );
        let mut tx = res_store.tx();
        match res_dec.apply(&mut tx, &frame) {
            Ok(_) => tx.commit_into(&mut changes),
            Err(WireError::Budget) => {
                res_hit_at = Some(step);
                break;
            }
            Err(other) => panic!("unexpected resource error at step {step}: {other:?}"),
        }
    }
    assert!(
        res_hit_at.is_some(),
        "500-frame stride-1024 resource stream must hit WireError::Budget"
    );
    assert!(
        res_store.resources().slots() < 350_000,
        "stride-1024 resource stream must cap slots, got {}",
        res_store.resources().slots()
    );
}

#[test]
fn dirty_list_try_reserve_plus_one_prevents_grow_at_exact_64_and_patch_detach_repatch() {
    use crate::wire::{Op, WireDecoder};

    let vis_slot = Visual::slot();
    let vis_decl = encode_table_decl(&Visual::DESC, 0);
    let mut create_64 = Vec::with_capacity(64 * 4);
    let mut patch_64 = Vec::with_capacity(64 * 12);
    for id in 1..=64u32 {
        create_64.extend_from_slice(&id.to_le_bytes());
        patch_64.extend_from_slice(&id.to_le_bytes());
        patch_64.extend_from_slice(&1u32.to_le_bytes()); // mask: word 0 (bg)
        patch_64.extend_from_slice(&id.to_le_bytes());
    }
    let f1 = build_wire_frame_num(
        1,
        &[
            (Op::DeclareTables as u8, 0, 1, &vis_decl),
            (Op::CreateNodes as u8, 0, 64, &create_64),
            (Op::Patch as u8, 0, 64, &patch_64),
        ],
    );

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f1)
            .expect("exact 64-node dense patch succeeds");
        let col = tx.store().columns[vis_slot.0 as usize]
            .as_ref()
            .expect("Visual column");
        assert_eq!(col.dirty.as_slice().len(), 64);
        assert_eq!(
            col.dirty.buf_len(),
            65,
            "DirtyList::try_reserve(64) must allocate 65 slots (+1 scratch) and never double to 128 via grow()"
        );
        tx.commit_into(&mut changes);
    }

    // Frame 2: Write MODIFIED values to all 64 nodes so `changed == 1` fills `dirty.len() == 64`
    // (`buf_len == 65`), re-patch already-dirty NodeId::new(2, 0) (which bumps `buf_len` to 66 via
    // `reserve_bulk` and exercises `try_writer`'s `try_reserve(0)` fast path), then Detach ROOT
    // and re-Patch ROOT (pushing the 65th dirty entry so `dirty.len() == 65` and `buf_len() == 66`,
    // never 128 via grow()). Direct `len == buf_len` -> `try_reserve(0)` is tested below.
    let mut patch_64_mod = Vec::with_capacity(64 * 12);
    for id in 1..=64u32 {
        patch_64_mod.extend_from_slice(&id.to_le_bytes());
        patch_64_mod.extend_from_slice(&1u32.to_le_bytes());
        patch_64_mod.extend_from_slice(&(id ^ 0xFF00_0000).to_le_bytes());
    }
    let mut already_dirty_n2 = Vec::new();
    already_dirty_n2.extend_from_slice(&2u32.to_le_bytes());
    already_dirty_n2.extend_from_slice(&1u32.to_le_bytes());
    already_dirty_n2.extend_from_slice(&0xAABB_CCDDu32.to_le_bytes());
    let detach_root = NodeId::ROOT.raw().to_le_bytes();
    let mut repatch_root = Vec::new();
    repatch_root.extend_from_slice(&NodeId::ROOT.raw().to_le_bytes());
    repatch_root.extend_from_slice(&1u32.to_le_bytes());
    repatch_root.extend_from_slice(&0x1122_3344u32.to_le_bytes());
    let f2 = build_wire_frame_num(
        2,
        &[
            (Op::Patch as u8, 0, 64, &patch_64_mod),
            (Op::Patch as u8, 0, 1, &already_dirty_n2),
            (Op::Detach as u8, 0, 1, &detach_root),
            (Op::Patch as u8, 0, 1, &repatch_root),
        ],
    );
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f2).expect(
            "same-frame modified Patch(64) + already-dirty Patch + Detach + re-Patch succeeds",
        );
        let col = tx.store().columns[vis_slot.0 as usize]
            .as_ref()
            .expect("Visual column");
        assert_eq!(
            col.dirty.as_slice().len(),
            65,
            "all 64 modified nodes + re-attached ROOT must produce 65 dirty entries"
        );
        assert_eq!(
            col.dirty.buf_len(),
            66,
            "fallible dirty.try_reserve(+1 scratch) must allocate 66 slots, never 128 via grow()"
        );
        tx.commit_into(&mut changes);
    }
    assert_eq!(replica.row::<Visual>(NodeId::ROOT).bg(), Rgba(0x1122_3344));
    assert_eq!(replica.row::<Visual>(NodeId::new(2, 0)).bg(), Rgba(0xAABB_CCDD));

    // Direct DirtyList boundary: when `len == buf_len` (64 == 64), `try_reserve(0)` must add the
    // 1 scratch slot (65) so a subsequent no-op `push_if(_, false)` does NOT double to 128.
    let mut dl = crate::row::DirtyList::default();
    for i in 1..=64u32 {
        dl.push_if(crate::id::NodeIndex(i), true);
    }
    assert_eq!(dl.as_slice().len(), 64);
    assert_eq!(dl.buf_len(), 64);
    dl.try_reserve(0).expect("try_reserve(0) adds scratch slot");
    assert_eq!(dl.buf_len(), 65);
    dl.push_if(crate::id::NodeIndex(1), false);
    assert_eq!(dl.as_slice().len(), 64);
    assert_eq!(
        dl.buf_len(),
        65,
        "no-op push_if after try_reserve(0) must use scratch slot instead of 2x grow()"
    );
}

#[test]
fn paged_index_duplicate_patch_avoids_over_reserve_and_stride_256_hits_budget() {
    use crate::wire::{Op, WireDecoder, WireError};

    let build_dyn_sparse_decls = |table_count: u8, words: u8, key_base: u64, prefix: &str| {
        let defaults = vec![0u32; usize::from(words)];
        let effects = vec![1u8; usize::from(words)];
        let mut decls = Vec::new();
        for i in 0..table_count {
            let key = nativeview_hash::Key64(key_base + u64::from(i));
            let name = format!("{prefix}.{i:02}");
            crate::wire::DeclareTableWire {
                key,
                schema_hash: 0x300 + u64::from(i),
                wire_slot: crate::table::TableSlot(i),
                storage: 1, // Sparse
                flags: 0,
                words,
                str_words: 0,
                resource_words: 0,
                realization_priority: 0,
                defaults: &defaults,
                word_effects: &effects,
                name: &name,
            }
            .encode(&mut decls);
        }
        decls
    };

    // Vector 1a (positive): 1 high-index live node (NodeId::new(500_000, 0)) + 32 dynamic 1-word sparse
    // tables each receiving 2,000 repeated `(NodeId::new(500_000, 0), mask = 0)` patches -> succeeds with
    // `paged_pool_cap() <= 8` AND exact bounded/charged `owners`/`masks`/`rows` capacities <= 2,000.
    let high_id = NodeId::new(500_000, 0);
    let dup_decls = build_dyn_sparse_decls(32, 1, 0xCAFE_F000_0000_0000, "dup.paged");
    let create_high = high_id.raw().to_le_bytes();
    let repeat_n: u32 = 2_000;
    let mut dup_patch = Vec::with_capacity((repeat_n as usize) * 8);
    for _ in 0..repeat_n {
        dup_patch.extend_from_slice(&high_id.raw().to_le_bytes());
        dup_patch.extend_from_slice(&0u32.to_le_bytes());
    }
    let mut dup_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(34);
    dup_ops.push((Op::DeclareTables as u8, 0, 32, &dup_decls));
    dup_ops.push((Op::CreateNodes as u8, 0, 1, &create_high));
    for i in 0..32u8 {
        dup_ops.push((Op::Patch as u8, i, repeat_n, &dup_patch));
    }
    let dup_frame = build_wire_frame(&dup_ops);

    let mut dup_replica = NodeStore::replica();
    let mut dup_dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = dup_replica.tx();
        dup_dec
            .apply(&mut tx, &dup_frame)
            .expect("duplicate high-index 1-word sparse patches must stay within SessionBudget");
        tx.commit_into(&mut changes);
    }
    let dup_cols: Vec<_> = dup_replica
        .columns
        .iter()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
        .flatten()
        .collect();
    assert_eq!(dup_cols.len(), 32);
    for col in dup_cols {
        assert_eq!(col.row_count(), 1);
        assert!(
            col.paged_pool_cap() <= 8,
            "PagedIndex::reserve_for_nodes must cap pool_pages by expected_rows.div_ceil(256) (<= 8), got {}",
            col.paged_pool_cap()
        );
        assert!(col.owners_cap() <= repeat_n as usize);
        assert!(col.masks_cap() <= repeat_n as usize);
        assert!(col.rows_cap() <= repeat_n as usize);
    }

    // Vector 1b (negative — 17x duplicate-patch amplification): identical shape with 32-word dynamic
    // sparse tables (136 B/row * 2,000 * 32 = 8.70 MiB row buffers on top of 16.00 MiB nodes +
    // 0.51 MiB PagedIndex > ~25.06 MiB budget) MUST fail with WireError::Budget AND leave the
    // failing column completely unallocated (zero heap allocs on budget rejection).
    let wide_decls = build_dyn_sparse_decls(32, 32, 0xCAFE_F080_0000_0000, "dup.wide");
    let mut wide_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(34);
    wide_ops.push((Op::DeclareTables as u8, 0, 32, &wide_decls));
    wide_ops.push((Op::CreateNodes as u8, 0, 1, &create_high));
    for i in 0..32u8 {
        wide_ops.push((Op::Patch as u8, i, repeat_n, &dup_patch));
    }
    let wide_frame = build_wire_frame(&wide_ops);
    let mut wide_replica = NodeStore::replica();
    let mut wide_dec = WireDecoder::default();
    {
        let mut tx = wide_replica.tx();
        assert_eq!(
            wide_dec.apply(&mut tx, &wide_frame),
            Err(WireError::Budget),
            "32-word sparse duplicate-patch row buffers must be charged and hit WireError::Budget"
        );
    }
    let unallocated_tail = wide_replica
        .columns
        .iter()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
        .flatten()
        .any(|c| {
            c.owners_cap() == 0
                && c.masks_cap() == 0
                && c.rows_cap() == 0
                && c.paged_pool_cap() == 0
        });
    assert!(
        unallocated_tail,
        "failing sparse reserve_bulk must reject before allocating any buffer on the over-budget column"
    );

    // Vector 2a (positive control) & 2b (negative): 600 stride-256 live nodes (`NodeId(256..=153_600)`,
    // 4.92 MiB NodeRows). 8 dynamic sparse tables fit (~11.3 MiB < ~17.4 MiB) and MUST succeed,
    // proving 32 tables' failure is specifically caused by PagedIndex::pool budget charging.
    let stride_n: u32 = 600;
    let mut stride_create = Vec::with_capacity((stride_n as usize) * 4);
    let mut stride_patch = Vec::with_capacity((stride_n as usize) * 8);
    for k in 1..=stride_n {
        let nid = k * 256;
        stride_create.extend_from_slice(&nid.to_le_bytes());
        stride_patch.extend_from_slice(&nid.to_le_bytes());
        stride_patch.extend_from_slice(&0u32.to_le_bytes());
    }
    let ok_decls = build_dyn_sparse_decls(8, 1, 0xCAFE_F180_0000_0000, "stride.ok");
    let mut ok_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(10);
    ok_ops.push((Op::DeclareTables as u8, 0, 8, &ok_decls));
    ok_ops.push((Op::CreateNodes as u8, 0, stride_n, &stride_create));
    for i in 0..8u8 {
        ok_ops.push((Op::Patch as u8, i, stride_n, &stride_patch));
    }
    let ok_frame = build_wire_frame(&ok_ops);
    let mut ok_replica = NodeStore::replica();
    let mut ok_dec = WireDecoder::default();
    {
        let mut tx = ok_replica.tx();
        ok_dec
            .apply(&mut tx, &ok_frame)
            .expect("8-table stride-256 positive control must fit within SessionBudget");
        tx.commit_into(&mut changes);
    }
    let ok_cols: Vec<_> = ok_replica
        .columns
        .iter()
        .skip(crate::table::MAX_STATIC_TABLE_SLOTS)
        .flatten()
        .collect();
    assert_eq!(ok_cols.len(), 8);
    for col in ok_cols {
        assert_eq!(col.row_count(), stride_n as usize);
    }

    let stride_decls = build_dyn_sparse_decls(32, 1, 0xCAFE_F100_0000_0000, "stride.paged");
    let mut stride_ops: Vec<(u8, u8, u32, &[u8])> = Vec::with_capacity(34);
    stride_ops.push((Op::DeclareTables as u8, 0, 32, &stride_decls));
    stride_ops.push((Op::CreateNodes as u8, 0, stride_n, &stride_create));
    for i in 0..32u8 {
        stride_ops.push((Op::Patch as u8, i, stride_n, &stride_patch));
    }
    let stride_frame = build_wire_frame(&stride_ops);

    let mut stride_replica = NodeStore::replica();
    let mut stride_dec = WireDecoder::default();
    let mut tx = stride_replica.tx();
    assert_eq!(
        stride_dec.apply(&mut tx, &stride_frame),
        Err(WireError::Budget),
        "stride-256 32-dynamic-table PagedIndex::pool amplification must hit WireError::Budget"
    );
}

