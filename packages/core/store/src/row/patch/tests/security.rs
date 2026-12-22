use super::*;
use crate::table::NvTable;

#[test]
fn hostile_wire_cpu_budget_and_multiframe_sparse_id_ram_bound() {
    // 1. Multi-source cycle budget caps hostile chain redefinitions cleanly.
    let mut store = NodeStore::replica();
    let w = 1u32.to_le_bytes();
    for i in 1..=64u32 {
        let kids = if i == 1 {
            Vec::new()
        } else {
            vec![ResourceId::new(i - 1, 0)]
        };
        let mut budget = 10_000;
        assert_eq!(
            store.resources.define_at_with_budget(
                ResourceId::new(i, 0),
                ChildBlob::KIND,
                false,
                &kids,
                &w,
                &mut budget,
                None
            ),
            Ok(true)
        );
    }
    // Redefining node 1 with child 64 under a tiny budget (8 visits) stops early and rejects cleanly.
    let mut tight_budget = 8;
    assert_eq!(
        store.resources.define_at_with_budget(
            ResourceId::new(1, 0),
            ChildBlob::KIND,
            false,
            &[ResourceId::new(64, 0)],
            &w,
            &mut tight_budget,
            None
        ),
        Ok(false)
    );
    assert_eq!(tight_budget, 0);

    // 2. Multi-frame sparse-ID RAM amplification attack: 56-byte frames cannot jump +1023 slots/frame!
    let make_single_def_frame = |frame_no: u64, res_id: u32| -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&res_id.to_le_bytes());
        body.extend_from_slice(&ChildBlob::KIND.lo().to_le_bytes());
        body.extend_from_slice(&ChildBlob::KIND.hi().to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes()); // flags
        body.extend_from_slice(&0u32.to_le_bytes()); // child_count
        body.extend_from_slice(&4u32.to_le_bytes()); // byte_len
        body.extend_from_slice(&1u32.to_le_bytes()); // payload
        let mut frame = Vec::new();
        frame.extend_from_slice(&crate::wire::MAGIC.to_le_bytes());
        frame.extend_from_slice(&(crate::wire::VERSION as u32).to_le_bytes());
        frame.extend_from_slice(&frame_no.to_le_bytes());
        frame.extend_from_slice(&1u32.to_le_bytes());
        frame.extend_from_slice(&((6 + 2 + body.len() / 4) as u32).to_le_bytes());
        frame.extend_from_slice(&((Op::DefineResources as u32) | (1u32 << 16)).to_le_bytes());
        frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        frame
    };

    let mut victim = NodeStore::replica();
    let mut dec = WireDecoder::default();
    // Frame 1: id=1024 allowed within initial 1024 slack.
    {
        let f1 = make_single_def_frame(1, 1024);
        let mut tx = victim.tx();
        dec.apply(&mut tx, &f1).expect("frame 1 within initial slack");
        commit_tx(tx);
    }
    let slots_after_f1 = victim.resources().slots();
    // Frame 2: a tiny frame jumping to the last legal slot would need ~MAX_RESOURCE_SLOTS entries,
    // far above the session slot budget (16 MiB + frame bytes), so it MUST be rejected with Budget
    // before any allocation (the budget is byte-based: +1023 slots no longer exceeds it).
    {
        let last = crate::wire::budget::MAX_RESOURCE_SLOTS - 1;
        assert!(
            last as usize * crate::resource::ResourceStore::ENTRY_BYTES
                > crate::wire::budget::SESSION_BASE_SLOT_BYTES * 2,
            "premise: the jump outspends the budget"
        );
        let f2 = make_single_def_frame(2, last);
        let mut tx = victim.tx();
        assert_eq!(dec.apply(&mut tx, &f2), Err(WireError::Budget));
    }
    assert_eq!(victim.resources().slots(), slots_after_f1);
}

#[test]
fn resource_id_lifecycle_rejects_zombie_cross_kind_and_aba_reuse() {
    #[derive(Debug, Clone)]
    struct OtherBlob(u32);
    impl FlatResource for OtherBlob {
        const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.patch.other_blob");
        type View<'a> = u32;
        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            out.push(self.0);
            true
        }
        fn validate(words: &[u32]) -> bool {
            words.len() == 1
        }
        fn view(words: ValidatedWords<'_, Self>) -> u32 {
            words[0]
        }
    }

    let mut store = NodeStore::new();
    let (n1, n2, zombie_id, other_id) = {
        let mut tx = store.tx();
        let n1 = tx.create();
        let n2 = tx.create();
        tx.set_children(NodeId::ROOT, &[n1, n2]);
        tx.edit::<PatchBox>(n1).child_blob(Some(&ChildBlob(vec![77])));
        let zombie_id = tx.store().row::<PatchBox>(n1).child_blob();
        let other_id = tx.store_mut().resources.intern(&OtherBlob(999));
        // Release zombie_id in the SAME frame (refs: 1 -> 0, evicted from dedup, still pending_free).
        tx.edit::<PatchBox>(n1).child_blob(None);
        let reinterned = tx.store_mut().resources.intern(&ChildBlob(vec![77]));
        assert_ne!(reinterned, zombie_id, "released zombie must be evicted from dedup");
        tx.store_mut().resources.release(reinterned);

        // 1. Same-frame zombie resurrection MUST be rejected across all local APIs.
        assert!(!tx.set_resource_id(n1, PatchBox::CHILD_BLOB, zombie_id));
        tx.edit::<PatchBox>(n1).child_blob_id(zombie_id);
        assert_eq!(tx.store().row::<PatchBox>(n1).child_blob(), ResourceId::NONE);
        let mut rp_zombie = RowPatch::new();
        rp_zombie.set_res_id(PatchBox::CHILD_BLOB, zombie_id);
        let mut z_words = Vec::new();
        assert!(rp_zombie.write_words(&mut z_words));
        tx.apply_row_patch(n2, RowPatchView::from_words(&z_words).unwrap());
        assert!(
            !tx.store().has::<PatchBox>(n2),
            "apply_row_patch must not spuriously attach table when all ops are skipped"
        );

        // 2. Cross-kind binding (OtherBlob -> PatchBox::CHILD_BLOB expecting ChildBlob) MUST fail.
        assert!(!tx.set_resource_id(n1, PatchBox::CHILD_BLOB, other_id));
        tx.edit::<PatchBox>(n1).child_blob_id(other_id);
        assert_eq!(tx.store().row::<PatchBox>(n1).child_blob(), ResourceId::NONE);
        let mut rp_wrong = RowPatch::new();
        // Force raw resource op targeting PatchBox::CHILD_BLOB with wrong-kind id.
        let mut w_wrong = vec![
            1,
            PatchBox::KEY.lo(),
            PatchBox::KEY.hi(),
            1,
            u32::from(PatchBox::CHILD_BLOB.word) | (u32::from(crate::WORD_OP_RESOURCE) << 16),
            u32::MAX,
            other_id.0,
        ];
        rp_wrong.merge_view(RowPatchView::from_words(&w_wrong).unwrap());
        w_wrong.clear();
        assert!(rp_wrong.write_words(&mut w_wrong));
        tx.apply_row_patch(n2, RowPatchView::from_words(&w_wrong).unwrap());
        assert!(!tx.store().has::<PatchBox>(n2));

        commit_tx(tx);
        (n1, n2, zombie_id, other_id)
    };
    let _ = n2;

    // 3. ABA reuse protection: after `commit_tx` (`end_frame`), `zombie_id`'s slot is recycled
    //    with generation + 1; stale `zombie_id` MUST NOT alias the newly interned ChildBlob!
    let recycled_id = {
        let mut tx = store.tx();
        tx.edit::<PatchBox>(n1).child_blob(Some(&ChildBlob(vec![88])));
        let rid = tx.store().row::<PatchBox>(n1).child_blob();
        commit_tx(tx);
        rid
    };
    assert_eq!(recycled_id.index(), zombie_id.index(), "slot index reused");
    assert_ne!(
        recycled_id.generation(),
        zombie_id.generation(),
        "generation must bump on recycle"
    );
    assert_eq!(store.resource::<ChildBlob>(zombie_id), None, "stale ABA handle rejected");
    assert_eq!(store.resource::<ChildBlob>(recycled_id), Some(&[88u32][..]));
    store.resources.release(other_id);
}

#[test]
fn row_patch_unbounded_merge_word_mask_and_view_hardening() {
    // 1. WordMask::apply masks out bits outside `clear_mask`.
    assert_eq!(WordMask(0x00FF).apply(0xAA00, 0xFFFF), 0xAAFF);
    assert_eq!(WordMask(0x000F).apply(0x0000, 0x00FF), 0x000F);

    // 2. Merging two valid 20-table RowPatchViews (40 distinct tables > MAX_PATCH_TABLES = 32)
    //    must NEVER panic in memory; `write_words` returns `false` cleanly.
    let build_20_table_words = |base_key: u64| -> Vec<u32> {
        let mut w = vec![20u32];
        for i in 0..20u64 {
            let k = nativeview_abi::Key64(base_key + i);
            w.extend_from_slice(&[k.lo(), k.hi(), 1, 0, u32::MAX, i as u32]);
        }
        w
    };
    let w_a = build_20_table_words(100);
    let w_b = build_20_table_words(200);
    let va = RowPatchView::from_words(&w_a).expect("valid 20-table patch A");
    let vb = RowPatchView::from_words(&w_b).expect("valid 20-table patch B");
    let mut merged = RowPatch::new();
    merged.merge_view(va);
    merged.merge_view(vb);
    assert_eq!(merged.table_count(), 40);
    let mut encoded = Vec::new();
    assert!(
        !merged.write_words(&mut encoded),
        "encoding > MAX_PATCH_TABLES must fail fallibly instead of panicking"
    );

    // 3. `RowPatchView::from_words` rejects invalid slices and unknown flags / word >= 32.
    assert!(RowPatchView::from_words(&[]).is_none());
    assert!(RowPatchView::from_words(&[1, 1, 0, 1, 256, u32::MAX, 1]).is_none());
    assert!(RowPatchView::from_words(&[1, 1, 0, 1, 3u32 << 16, u32::MAX, 1]).is_none());

    // 4. `WORD_OP_SEMANTIC_COLOR` strict ingress validation & replay guards.
    let sem_wf = |w: u32| w | (u32::from(crate::WORD_OP_SEMANTIC_COLOR) << 16);
    let valid_slot = crate::SemanticColorSlot::role_alpha(0, 0.8);
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), u32::MAX, u32::from(valid_slot.raw()),
    ]).is_some());
    // Rejects clear_mask != u32::MAX.
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), 0x0000_FFFF, u32::from(valid_slot.raw()),
    ]).is_none());
    // Rejects upper 16 bits set in set_bits (`(set_bits >> 16) != 0`).
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), u32::MAX, u32::from(valid_slot.raw()) | (1u32 << 16),
    ]).is_none());
    // Rejects SemanticColorSlot::NONE and out-of-range role indices.
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), u32::MAX, u32::from(crate::SemanticColorSlot::NONE.raw()),
    ]).is_none());
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), u32::MAX, crate::SEMANTIC_COLOR_COUNT as u32,
    ]).is_none());
    // Rejects non-zero alpha byte when alpha flag (bit 7) is clear.
    assert!(RowPatchView::from_words(&[
        1, 1, 0, 1, sem_wf(0), u32::MAX, (128u32 << 8) | 0,
    ]).is_none());

    // Replay ignores SemanticColor ops targeting str_words or res_words, and resolves valid words.
    let mut palette = [nativeview_abi::ColorRgba::TRANSPARENT; crate::SEMANTIC_COLOR_COUNT];
    palette[0] = nativeview_abi::ColorRgba::rgb(20, 40, 200);
    palette[1] = nativeview_abi::ColorRgba::rgb(220, 30, 60);
    let mut bad_targets = RowPatch::new();
    let bad_words = vec![
        1,
        PatchBox::KEY.lo(),
        PatchBox::KEY.hi(),
        2,
        sem_wf(u32::from(PatchBox::LABEL.word)),
        u32::MAX,
        u32::from(crate::SemanticColorSlot::role(0).raw()),
        sem_wf(u32::from(PatchBox::CHILD_BLOB.word)),
        u32::MAX,
        u32::from(crate::SemanticColorSlot::role(0).raw()),
    ];
    let bad_view = RowPatchView::from_words(&bad_words).expect("wire-valid semantic ops");
    bad_targets.merge_view(bad_view);
    let mut row = [0u32; 16];
    let n = PatchBox::DESC.words();
    row[..n].copy_from_slice(PatchBox::DESC.defaults);
    let mut masks = [0u32; 16];
    assert!(bad_view.apply_table_with_mask_and_palette::<PatchBox>(
        Some(&palette),
        &mut row[..n],
        &mut masks[..n],
    ));
    assert_eq!(masks[PatchBox::LABEL.word as usize], 0, "SemanticColor must never write str_words");
    assert_eq!(masks[PatchBox::CHILD_BLOB.word as usize], 0, "SemanticColor must never write res_words");

    // Valid SemanticColor op resolves live against switching palettes and skips when palette is None.
    let mut sem_patch = RowPatch::new();
    let slot_p0_80 = crate::SemanticColorSlot::role_alpha(0, 0.8);
    sem_patch.set_semantic_color(PatchBox::BG, slot_p0_80);
    let mut sem_words = Vec::new();
    assert!(sem_patch.write_words(&mut sem_words));
    let sem_view = RowPatchView::from_words(&sem_words).unwrap();
    assert!(sem_view.has_semantic_colors());
    assert_eq!(sem_view.get_semantic_color(PatchBox::BG), Some(slot_p0_80));
    assert_eq!(sem_view.get_prop(PatchBox::BG), None, "without palette, semantic color is unresolved");
    let resolved_a = sem_view.get_prop_with_palette(PatchBox::BG, Some(&palette)).unwrap();
    assert_eq!(resolved_a, Rgba::from(slot_p0_80.resolve(&palette).unwrap()));
    palette[0] = nativeview_abi::ColorRgba::rgb(10, 250, 90);
    let resolved_b = sem_view.get_prop_with_palette(PatchBox::BG, Some(&palette)).unwrap();
    assert_eq!(resolved_b, Rgba::from(slot_p0_80.resolve(&palette).unwrap()));
    assert_ne!(resolved_a, resolved_b);

    // const fn WordOp::semantic_color checks.
    const CONST_OP: Option<crate::WordOp> =
        crate::WordOp::semantic_color(1, crate::SemanticColorSlot::role(0));
    const CONST_NONE_OP: Option<crate::WordOp> =
        crate::WordOp::semantic_color(1, crate::SemanticColorSlot::NONE);
    assert!(CONST_OP.is_some());
    assert!(CONST_NONE_OP.is_none());
}

