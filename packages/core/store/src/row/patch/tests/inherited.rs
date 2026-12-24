use super::*;

#[test]
fn apply_row_patch_inherited_rejected_resource_preserves_parent_and_explicit_mask() {
    #[derive(Debug, Clone)]
    struct WrongKindRes(u32);
    impl FlatResource for WrongKindRes {
        const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.patch.inherited_wrong_kind");
        type View<'a> = u32;
        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            out.push(self.0);
            true
        }
        fn validate(w: &[u32]) -> bool {
            w.len() == 1
        }
        fn view(w: ValidatedWords<'_, Self>) -> u32 {
            w[0]
        }
    }

    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.patch.inherited_res", storage = "sparse", flags = "publish", inherited)]
    struct InheritedWithRes {
        #[effect(paint)]
        #[default(Rgba::BLACK)]
        color: Rgba,
        #[effect(paint)]
        blob: Res<ChildBlob>,
    }

    let mut store = NodeStore::new();
    let (parent, child_only_bad, child_mixed, child_own_res, parent_blob_id, own_blob_id, dead_id, wrong_kind_id) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let child_only_bad = tx.create();
        let child_mixed = tx.create();
        let child_own_res = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[child_only_bad, child_mixed, child_own_res]);

        tx.edit::<InheritedWithRes>(parent)
            .color(Rgba::rgb(10, 20, 30))
            .blob(Some(&ChildBlob(vec![111, 222])));
        let parent_blob_id = tx.store().row::<InheritedWithRes>(parent).blob();

        tx.edit::<InheritedWithRes>(child_own_res)
            .blob(Some(&ChildBlob(vec![333])));
        let own_blob_id = tx.store().row::<InheritedWithRes>(child_own_res).blob();

        // Create a live resource of the wrong kind, and a dead/stale ChildBlob id.
        let wrong_kind_id = tx.store_mut().resources.intern(&WrongKindRes(55));
        let temp_dead = tx.store_mut().resources.intern(&ChildBlob(vec![999]));
        tx.store_mut().resources.release(temp_dead);

        commit_tx(tx);
        (
            parent,
            child_only_bad,
            child_mixed,
            child_own_res,
            parent_blob_id,
            own_blob_id,
            temp_dead,
            wrong_kind_id,
        )
    };

    // Case 1: Standalone inherited patch carrying ONLY a dead or wrong-kind `ResourceId`:
    // MUST NOT attach the table and MUST preserve parent's inherited resource.
    for bad_id in [dead_id, wrong_kind_id] {
        let mut patch = RowPatch::new();
        patch.set_res_id(InheritedWithRes::BLOB, bad_id);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let mut tx = store.tx();
        tx.apply_row_patch(child_only_bad, RowPatchView::from_words(&words).unwrap());
        commit_tx(tx);

        assert!(
            !store.has::<InheritedWithRes>(child_only_bad),
            "rejected inherited resource op must not spuriously attach table (bad_id={bad_id:?})"
        );
        let root_r = ResolvedRow::<InheritedWithRes>::root(&store);
        let parent_r = ResolvedRow::<InheritedWithRes>::resolve(&store, parent, &root_r);
        let child_r = ResolvedRow::<InheritedWithRes>::resolve(&store, child_only_bad, &parent_r);
        assert_eq!(child_r.get().blob(), parent_blob_id);
        assert_eq!(store.resource::<ChildBlob>(child_r.get().blob()), Some(&[111u32, 222][..]));
    }

    // Case 2: Mixed patch (valid scalar `color` + rejected wrong-kind `blob`):
    // `color` MUST apply and set bit 0, while `blob` bit 1 MUST remain unset so parent's
    // inherited `blob` is NOT overridden with `ResourceId::NONE`.
    {
        let mut patch = RowPatch::new();
        patch
            .set(InheritedWithRes::COLOR, Rgba::WHITE)
            .set_res_id(InheritedWithRes::BLOB, wrong_kind_id);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let mut tx = store.tx();
        tx.apply_row_patch(child_mixed, RowPatchView::from_words(&words).unwrap());
        commit_tx(tx);
    }
    let mixed_row = store.row::<InheritedWithRes>(child_mixed);
    assert!(mixed_row.is_color_explicit(), "valid scalar op must set its explicit bit");
    assert!(
        !mixed_row.is_blob_explicit(),
        "rejected resource op must NOT set word-0 explicit bit"
    );
    let root_r = ResolvedRow::<InheritedWithRes>::root(&store);
    let parent_r = ResolvedRow::<InheritedWithRes>::resolve(&store, parent, &root_r);
    let mixed_resolved = ResolvedRow::<InheritedWithRes>::resolve(&store, child_mixed, &parent_r);
    assert_eq!(mixed_resolved.get().color(), Rgba::WHITE);
    assert_eq!(
        mixed_resolved.get().blob(),
        parent_blob_id,
        "parent's inherited resource must remain intact"
    );

    // Case 3: Mixed patch on a child that ALREADY explicitly owns a valid resource:
    // rejected resource op must NOT clobber the child's existing explicit bit or resource!
    {
        let mut patch = RowPatch::new();
        patch
            .set(InheritedWithRes::COLOR, Rgba::rgb(99, 88, 77))
            .set_res_id(InheritedWithRes::BLOB, dead_id);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let mut tx = store.tx();
        tx.apply_row_patch(child_own_res, RowPatchView::from_words(&words).unwrap());
        commit_tx(tx);
    }
    let own_row = store.row::<InheritedWithRes>(child_own_res);
    assert!(own_row.is_color_explicit());
    assert!(
        own_row.is_blob_explicit(),
        "existing explicit resource bit must stay set when incoming resource op is rejected"
    );
    assert_eq!(own_row.blob(), own_blob_id);

    store.resources.release(wrong_kind_id);
}

#[test]
fn apply_row_patch_inherited_64bit_hi_word_skip_and_orphan_word0_preserve_inheritance() {
    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.patch.inherited_wide64", storage = "sparse", flags = "publish", inherited)]
    struct InheritedWide64 {
        #[effect(paint)]
        #[default(Rgba::BLACK)]
        color: Rgba,
        #[effect(paint)]
        stamp: u64,
        #[effect(paint)]
        blob: Res<ChildBlob>,
    }

    let mut store = NodeStore::new();
    let (parent, child_str_hi, child_wide64_hi, child_orphan_typo, child_orphan_res, parent_blob) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let child_str_hi = tx.create();
        let child_wide64_hi = tx.create();
        let child_orphan_typo = tx.create();
        let child_orphan_res = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(
            parent,
            &[child_str_hi, child_wide64_hi, child_orphan_typo, child_orphan_res],
        );

        tx.edit::<PatchTypo>(parent)
            .color(Rgba::rgb(10, 20, 30))
            .font_size(22.0)
            .family("Inter");
        tx.edit::<InheritedWide64>(parent)
            .color(Rgba::rgb(40, 50, 60))
            .stamp(0x1122_3344_5566_7788)
            .blob(Some(&ChildBlob(vec![7, 8, 9])));
        let parent_blob = tx.store().row::<InheritedWide64>(parent).blob();
        commit_tx(tx);
        (
            parent,
            child_str_hi,
            child_wide64_hi,
            child_orphan_typo,
            child_orphan_res,
            parent_blob,
        )
    };

    // Helper: construct a canonical single-table wire RowPatchView with ascending word ops.
    let build_wire_patch = |key: nativeview_abi::table::TableKey, ops: &[(u8, u16, u32, u32)]| -> Vec<u32> {
        let mut sorted = ops.to_vec();
        sorted.sort_by_key(|o| o.0);
        let mut w = vec![1u32, key.lo(), key.hi(), sorted.len() as u32];
        for (word, flags, clear_mask, set_bits) in sorted {
            w.push(u32::from(word) | (u32::from(flags) << 16));
            w.push(clear_mask);
            w.push(set_bits);
        }
        w
    };

    // Scenario A1: `Str` field (`PatchTypo::FAMILY`, `bits == 64`): valid scalar op on `color` +
    // skipped scalar op on `family.word + 1` (high word of the 2-word Str) + word-0 explicit bits
    // for BOTH `color` (bit 0) and `family` (bit 3). Must NOT flip `family`'s explicit bit!
    {
        let explicit_mask = (1u32 << PatchTypo::COLOR.explicit_bit)
            | (1u32 << PatchTypo::FAMILY.explicit_bit);
        let words = build_wire_patch(
            PatchTypo::KEY,
            &[
                (0, crate::WORD_OP_SCALAR, explicit_mask, explicit_mask),
                (PatchTypo::COLOR.word, crate::WORD_OP_SCALAR, u32::MAX, Rgba::WHITE.0),
                (PatchTypo::FAMILY.word + 1, crate::WORD_OP_SCALAR, u32::MAX, 123),
            ],
        );
        let view = RowPatchView::from_words(&words).expect("valid crafted Str hi-word patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_str_hi, view);
        commit_tx(tx);
    }
    let row_str = store.row::<PatchTypo>(child_str_hi);
    assert!(row_str.is_color_explicit(), "valid scalar op must set its explicit bit");
    assert!(
        !row_str.is_family_explicit(),
        "skipped op on Str f.word + 1 must NOT flip 64-bit Str explicit bit"
    );
    let root_typo = ResolvedRow::<PatchTypo>::root(&store);
    let parent_typo = ResolvedRow::<PatchTypo>::resolve(&store, parent, &root_typo);
    let resolved_str = ResolvedRow::<PatchTypo>::resolve(&store, child_str_hi, &parent_typo);
    assert_eq!(resolved_str.get().color(), Rgba::WHITE);
    assert_eq!(
        resolved_str.get().family(),
        "Inter",
        "parent's inherited font family must not be wiped"
    );

    // Scenario A2: `Wide64` (`u64`) field (`InheritedWide64::STAMP`, `bits == 64`): valid scalar
    // op on `color` + valid low word `stamp.word` + skipped mismatched `WORD_OP_RESOURCE` op on
    // `stamp.word + 1` + word-0 explicit bits for `color` and `stamp`. Must NOT flip `stamp`'s
    // explicit bit or wipe parent inheritance!
    {
        let explicit_mask = (1u32 << InheritedWide64::COLOR.explicit_bit)
            | (1u32 << InheritedWide64::STAMP.explicit_bit);
        let words = build_wire_patch(
            InheritedWide64::KEY,
            &[
                (0, crate::WORD_OP_SCALAR, explicit_mask, explicit_mask),
                (
                    InheritedWide64::COLOR.word,
                    crate::WORD_OP_SCALAR,
                    u32::MAX,
                    Rgba::rgb(1, 2, 3).0,
                ),
                (
                    InheritedWide64::STAMP.word,
                    crate::WORD_OP_SCALAR,
                    u32::MAX,
                    0xDEAD_BEEF,
                ),
                (
                    InheritedWide64::STAMP.word + 1,
                    crate::WORD_OP_RESOURCE,
                    u32::MAX,
                    1,
                ),
            ],
        );
        let view = RowPatchView::from_words(&words).expect("valid crafted Wide64 hi-word patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_wide64_hi, view);
        commit_tx(tx);
    }
    let row_w64 = store.row::<InheritedWide64>(child_wide64_hi);
    assert!(row_w64.is_color_explicit());
    assert!(
        !row_w64.is_stamp_explicit(),
        "skipped op on Wide64 f.word + 1 must NOT flip 64-bit stamp explicit bit"
    );
    let root_w64 = ResolvedRow::<InheritedWide64>::root(&store);
    let parent_w64 = ResolvedRow::<InheritedWide64>::resolve(&store, parent, &root_w64);
    let resolved_w64 = ResolvedRow::<InheritedWide64>::resolve(&store, child_wide64_hi, &parent_w64);
    assert_eq!(resolved_w64.get().color(), Rgba::rgb(1, 2, 3));
    assert_eq!(
        resolved_w64.get().stamp(),
        0x1122_3344_5566_7788,
        "parent's inherited 64-bit stamp must remain intact"
    );

    // Control check: a complete valid 64-bit `RowPatch::set` on `STAMP` DOES apply and flip its bit.
    {
        let mut valid_p = RowPatch::new();
        valid_p.set(InheritedWide64::STAMP, 0xAABB_CCDD_EEFF_0011);
        let mut v_words = Vec::new();
        assert!(valid_p.write_words(&mut v_words));
        let mut tx = store.tx();
        tx.apply_row_patch(child_wide64_hi, RowPatchView::from_words(&v_words).unwrap());
        commit_tx(tx);
    }
    let row_w64_after = store.row::<InheritedWide64>(child_wide64_hi);
    assert!(row_w64_after.is_stamp_explicit());
    assert_eq!(row_w64_after.stamp(), 0xAABB_CCDD_EEFF_0011);

    // Scenario B1: Crafted wire `RowPatchView` setting `color` + forged/orphan word-0 explicit
    // bits for unpatched `font_size` and `family` (with NO ops targeting their words at all).
    {
        let forged_mask = (1u32 << PatchTypo::COLOR.explicit_bit)
            | (1u32 << PatchTypo::FONT_SIZE.explicit_bit)
            | (1u32 << PatchTypo::FAMILY.explicit_bit)
            | (1u32 << 31); // out-of-range undeclared bit
        let words = build_wire_patch(
            PatchTypo::KEY,
            &[
                (0, crate::WORD_OP_SCALAR, forged_mask, forged_mask),
                (
                    PatchTypo::COLOR.word,
                    crate::WORD_OP_SCALAR,
                    u32::MAX,
                    Rgba::rgb(9, 8, 7).0,
                ),
            ],
        );
        let view = RowPatchView::from_words(&words).expect("valid crafted orphan word-0 patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_orphan_typo, view);
        commit_tx(tx);
    }
    let row_ot = store.row::<PatchTypo>(child_orphan_typo);
    assert!(row_ot.is_color_explicit());
    assert!(
        !row_ot.is_font_size_explicit(),
        "orphan word-0 explicit bit without data op must be rejected"
    );
    assert!(
        !row_ot.is_family_explicit(),
        "orphan word-0 explicit bit for Str must be rejected"
    );
    assert_eq!(
        row_ot.explicit_mask(),
        1u32 << PatchTypo::COLOR.explicit_bit,
        "only genuinely patched fields may have explicit bits set (no undeclared high bits)"
    );
    let root_typo = ResolvedRow::<PatchTypo>::root(&store);
    let parent_typo = ResolvedRow::<PatchTypo>::resolve(&store, parent, &root_typo);
    let resolved_ot = ResolvedRow::<PatchTypo>::resolve(&store, child_orphan_typo, &parent_typo);
    assert_eq!(resolved_ot.get().color(), Rgba::rgb(9, 8, 7));
    assert_eq!(resolved_ot.get().font_size(), 22.0);
    assert_eq!(resolved_ot.get().family(), "Inter");

    // Scenario B2: Crafted wire `RowPatchView` setting `color` + forged/orphan word-0 explicit
    // bit for unpatched `Res<ChildBlob>` (`blob`) and `stamp` with NO ops for them.
    {
        let forged_mask = (1u32 << InheritedWide64::COLOR.explicit_bit)
            | (1u32 << InheritedWide64::STAMP.explicit_bit)
            | (1u32 << InheritedWide64::BLOB.explicit_bit);
        let words = build_wire_patch(
            InheritedWide64::KEY,
            &[
                (0, crate::WORD_OP_SCALAR, forged_mask, forged_mask),
                (
                    InheritedWide64::COLOR.word,
                    crate::WORD_OP_SCALAR,
                    u32::MAX,
                    Rgba::rgb(77, 88, 99).0,
                ),
            ],
        );
        let view = RowPatchView::from_words(&words).expect("valid crafted orphan res patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_orphan_res, view);
        commit_tx(tx);
    }
    let row_or = store.row::<InheritedWide64>(child_orphan_res);
    assert!(row_or.is_color_explicit());
    assert!(!row_or.is_stamp_explicit());
    assert!(
        !row_or.is_blob_explicit(),
        "orphan word-0 explicit bit for unpatched Res<R> must be rejected"
    );
    let root_w64 = ResolvedRow::<InheritedWide64>::root(&store);
    let parent_w64 = ResolvedRow::<InheritedWide64>::resolve(&store, parent, &root_w64);
    let resolved_or =
        ResolvedRow::<InheritedWide64>::resolve(&store, child_orphan_res, &parent_w64);
    assert_eq!(resolved_or.get().color(), Rgba::rgb(77, 88, 99));
    assert_eq!(resolved_or.get().stamp(), 0x1122_3344_5566_7788);
    assert_eq!(
        resolved_or.get().blob(),
        parent_blob,
        "parent's inherited resource must not be clobbered by orphan word-0 bit"
    );
}

#[test]
fn apply_row_patch_inherited_packed_sibling_and_partial_mask_reject_forged_explicit_bits() {
    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.patch.inherited_packed", storage = "sparse", flags = "publish", inherited)]
    struct InheritedPacked {
        #[effect(paint)]
        align: PatchAlign,
        #[effect(paint)]
        wrap: bool,
        #[effect(paint)]
        #[default(400u16)]
        weight: u16,
        #[effect(paint)]
        opt_tint: Option<Rgba>,
    }

    // Premise check: `align`, `wrap`, `weight`, and `opt_tint`'s presence bit all pack into word 1.
    assert_eq!(InheritedPacked::ALIGN.word, InheritedPacked::WRAP.word);
    assert_eq!(InheritedPacked::ALIGN.word, InheritedPacked::WEIGHT.word);
    assert_eq!(InheritedPacked::ALIGN.word, InheritedPacked::OPT_TINT.word);

    let mut store = NodeStore::new();
    let (parent, child_sibling, child_partial) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let child_sibling = tx.create();
        let child_partial = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[child_sibling, child_partial]);
        tx.edit::<InheritedPacked>(parent)
            .align(PatchAlign::End)
            .wrap(true)
            .weight(700)
            .opt_tint(Some(Rgba::rgb(12, 34, 56)));
        commit_tx(tx);
        (parent, child_sibling, child_partial)
    };

    let build_wire_patch = |ops: &[(u8, u16, u32, u32)]| -> Vec<u32> {
        let mut sorted = ops.to_vec();
        sorted.sort_by_key(|o| o.0);
        let key = InheritedPacked::KEY;
        let mut w = vec![1u32, key.lo(), key.hi(), sorted.len() as u32];
        for (word, flags, clear_mask, set_bits) in sorted {
            w.push(u32::from(word) | (u32::from(flags) << 16));
            w.push(clear_mask);
            w.push(set_bits);
        }
        w
    };

    // Case 1: Patch ONLY `align` in shared packed word 1, while forging word-0 explicit bits
    // for sibling fields `wrap`, `weight`, and `opt_tint` that share word 1.
    {
        let forged_explicit = (1u32 << InheritedPacked::ALIGN.explicit_bit)
            | (1u32 << InheritedPacked::WRAP.explicit_bit)
            | (1u32 << InheritedPacked::WEIGHT.explicit_bit)
            | (1u32 << InheritedPacked::OPT_TINT.explicit_bit);
        let align_bits = (PatchAlign::Center as u32) << InheritedPacked::ALIGN.shift;
        let words = build_wire_patch(&[
            (0, crate::WORD_OP_SCALAR, forged_explicit, forged_explicit),
            (
                InheritedPacked::ALIGN.word,
                crate::WORD_OP_SCALAR,
                InheritedPacked::ALIGN.mask,
                align_bits,
            ),
        ]);
        let view = RowPatchView::from_words(&words).expect("valid crafted packed-sibling patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_sibling, view);
        commit_tx(tx);
    }
    let row_sib = store.row::<InheritedPacked>(child_sibling);
    assert!(row_sib.is_align_explicit(), "fully patched packed field must set its explicit bit");
    assert!(!row_sib.is_wrap_explicit(), "unpatched sibling in same word must NOT set explicit bit");
    assert!(!row_sib.is_weight_explicit(), "unpatched sibling in same word must NOT set explicit bit");
    assert!(!row_sib.is_opt_tint_explicit(), "unpatched wide-opt in same word must NOT set explicit bit");
    {
        let root_r = ResolvedRow::<InheritedPacked>::root(&store);
        let parent_r = ResolvedRow::<InheritedPacked>::resolve(&store, parent, &root_r);
        let sib_r = ResolvedRow::<InheritedPacked>::resolve(&store, child_sibling, &parent_r);
        assert_eq!(sib_r.get().align(), PatchAlign::Center);
        assert!(sib_r.get().wrap(), "parent wrap must remain inherited");
        assert_eq!(sib_r.get().weight(), 700, "parent weight must remain inherited");
        assert_eq!(
            sib_r.get().opt_tint(),
            Some(Rgba::rgb(12, 34, 56)),
            "parent opt_tint must remain inherited"
        );
    }

    // Case 2: Patch `align` fully + only a PARTIAL `clear_mask` on 16-bit `weight` (low 8 bits)
    // and only a PARTIAL `clear_mask` on `opt_tint`'s `val_word` (low 16 bits) + `opt_tint`'s
    // presence bit. Neither `weight` nor `opt_tint` has full mask coverage -> neither explicit
    // bit may flip!
    {
        let forged_explicit = (1u32 << InheritedPacked::ALIGN.explicit_bit)
            | (1u32 << InheritedPacked::WEIGHT.explicit_bit)
            | (1u32 << InheritedPacked::OPT_TINT.explicit_bit);
        let partial_weight_mask = 0x00FFu32 << InheritedPacked::WEIGHT.shift;
        let opt_presence_mask = 1u32 << InheritedPacked::OPT_TINT.shift;
        let word1_mask = InheritedPacked::ALIGN.mask | partial_weight_mask | opt_presence_mask;
        let word1_set = ((PatchAlign::Center as u32) << InheritedPacked::ALIGN.shift)
            | (0x42u32 << InheritedPacked::WEIGHT.shift)
            | opt_presence_mask;
        let words = build_wire_patch(&[
            (0, crate::WORD_OP_SCALAR, forged_explicit, forged_explicit),
            (InheritedPacked::ALIGN.word, crate::WORD_OP_SCALAR, word1_mask, word1_set),
            (
                InheritedPacked::OPT_TINT.val_word,
                crate::WORD_OP_SCALAR,
                0x0000_FFFF, // partial val_word mask instead of u32::MAX
                0x0000_1234,
            ),
        ]);
        let view = RowPatchView::from_words(&words).expect("valid crafted partial-mask patch");
        let mut tx = store.tx();
        tx.apply_row_patch(child_partial, view);
        commit_tx(tx);
    }
    let row_part = store.row::<InheritedPacked>(child_partial);
    assert!(row_part.is_align_explicit());
    assert!(
        !row_part.is_weight_explicit(),
        "partial clear_mask on multi-bit packed field must NOT set explicit bit"
    );
    assert!(
        !row_part.is_opt_tint_explicit(),
        "partial val_word clear_mask on wide Option<T> must NOT set explicit bit"
    );
    {
        let root_r = ResolvedRow::<InheritedPacked>::root(&store);
        let parent_r = ResolvedRow::<InheritedPacked>::resolve(&store, parent, &root_r);
        let part_r = ResolvedRow::<InheritedPacked>::resolve(&store, child_partial, &parent_r);
        assert_eq!(part_r.get().align(), PatchAlign::Center);
        assert_eq!(part_r.get().weight(), 700, "parent weight must stay inherited");
        assert_eq!(part_r.get().opt_tint(), Some(Rgba::rgb(12, 34, 56)));
    }

    // Control: genuine full `RowPatch::set` on `wrap`, `weight`, and `opt_tint` sets all bits.
    {
        let mut patch = RowPatch::new();
        patch
            .set(InheritedPacked::WRAP, false)
            .set(InheritedPacked::WEIGHT, 300)
            .set(InheritedPacked::OPT_TINT, Some(Rgba::WHITE));
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let mut tx = store.tx();
        tx.apply_row_patch(child_partial, RowPatchView::from_words(&words).unwrap());
        commit_tx(tx);
    }
    let row_after = store.row::<InheritedPacked>(child_partial);
    assert!(row_after.is_wrap_explicit());
    assert!(row_after.is_weight_explicit());
    assert!(row_after.is_opt_tint_explicit());
    assert!(!row_after.wrap());
    assert_eq!(row_after.weight(), 300);
    assert_eq!(row_after.opt_tint(), Some(Rgba::WHITE));
}

#[test]
fn semantic_color_word0_forged_and_none_palette_do_not_corrupt_inherited_explicit_bits() {
    use crate::table::NvTable;
    use crate::tokens::{SemanticColorSlot, SEMANTIC_COLOR_COUNT};
    use nativeview_abi::table::MAX_TABLE_WORDS;
    use nativeview_abi::ColorRgba;

    let mut palette = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    palette[0] = ColorRgba::rgb(0xFF, 0xFF, 0xFF); // 0xFFFF_FFFF would forge all 32 explicit bits!
    palette[1] = ColorRgba::rgb(0x11, 0x22, 0x33);

    let slot0 = SemanticColorSlot::role(0);
    let slot1 = SemanticColorSlot::role(1);

    let build_wire_patch = |ops: &[(u8, u16, u32, u32)]| -> Vec<u32> {
        let mut sorted = ops.to_vec();
        sorted.sort_by_key(|o| o.0);
        let mut w = vec![1u32, PatchTypo::KEY.lo(), PatchTypo::KEY.hi(), sorted.len() as u32];
        for (word, flags, clear_mask, set_bits) in sorted {
            w.push(u32::from(word) | (u32::from(flags) << 16));
            w.push(clear_mask);
            w.push(set_bits);
        }
        w
    };

    // 1. Hostile wire patch targeting word 0 of inherited `PatchTypo` with `WORD_OP_SEMANTIC_COLOR`
    //    plus a valid scalar op on `font_size`:
    //    - In `apply_table_with_palette`: MUST skip word 0 (never overwrite `out[0]` with Rgba bits!).
    //    - In `TxCore::apply_row_patch`: MUST preserve child's pre-existing explicit bits on word 0!
    let forged_w0_words = build_wire_patch(&[
        (0, crate::WORD_OP_SEMANTIC_COLOR, u32::MAX, u32::from(slot0.raw())),
        (PatchTypo::FONT_SIZE.word, crate::WORD_OP_SCALAR, u32::MAX, 24.0f32.to_bits()),
    ]);
    let forged_view = RowPatchView::from_words(&forged_w0_words).expect("wire-valid patch");

    let n = PatchTypo::DESC.words();
    let mut row = [0u32; MAX_TABLE_WORDS];
    let mut mask = [0u32; MAX_TABLE_WORDS];
    row[..n].copy_from_slice(PatchTypo::DESC.defaults);
    let init_explicit = 1u32 << PatchTypo::COLOR.explicit_bit;
    row[0] = init_explicit;
    assert!(forged_view.apply_table_with_mask_and_palette::<PatchTypo>(
        Some(&palette),
        &mut row[..n],
        &mut mask[..n],
    ));
    assert_eq!(
        row[0], init_explicit,
        "SemanticColor op at word 0 of inherited table must NEVER forge/clobber explicit bits"
    );
    assert_eq!(mask[0], 0, "skipped word-0 SemanticColor op must not mark word 0 written");
    assert_eq!(PatchTypo::FONT_SIZE.get(&row[..n]), 24.0);

    // Same hostile patch through `TxCore::apply_row_patch` on a child with pre-existing explicit color:
    let mut store = NodeStore::new();
    let child = {
        let mut tx = store.tx();
        tx.set_root_token_palette(palette);
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[child]);
        tx.edit::<PatchTypo>(child).color(Rgba::rgb(9, 8, 7));
        commit_tx(tx);
        child
    };
    {
        let mut tx = store.tx();
        tx.apply_row_patch(child, forged_view);
        commit_tx(tx);
    }
    let after = store.row::<PatchTypo>(child);
    assert!(
        after.is_color_explicit(),
        "forged word-0 SemanticColor op must NOT wipe pre-existing explicit bits on child row"
    );
    assert_eq!(after.color(), Rgba::rgb(9, 8, 7));
    assert!(
        !after.is_font_size_explicit(),
        "forged word-0 SemanticColor op must not act as a scalar explicit mask"
    );

    // 2. Legitimate mixed inherited patch (`SemanticColor` on `color` + `Scalar` on `font_size`):
    //    When replayed with `palette = None`, `font_size`'s explicit bit MUST be set, while
    //    `color`'s explicit bit MUST stay unset (since its `SemanticColor` data word was skipped).
    let mut mixed = RowPatch::new();
    mixed
        .set_semantic_color(PatchTypo::COLOR, slot1)
        .set(PatchTypo::FONT_SIZE, 19.0);
    let mut mixed_words = Vec::new();
    assert!(mixed.write_words(&mut mixed_words));
    let mixed_view = RowPatchView::from_words(&mixed_words).unwrap();

    let mut row_no_pal = [0u32; MAX_TABLE_WORDS];
    let mut mask_no_pal = [0u32; MAX_TABLE_WORDS];
    row_no_pal[..n].copy_from_slice(PatchTypo::DESC.defaults);
    assert!(mixed_view.apply_table_with_mask_and_palette::<PatchTypo>(
        None,
        &mut row_no_pal[..n],
        &mut mask_no_pal[..n],
    ));
    let color_bit = 1u32 << PatchTypo::COLOR.explicit_bit;
    let size_bit = 1u32 << PatchTypo::FONT_SIZE.explicit_bit;
    assert_eq!(
        row_no_pal[0] & color_bit,
        0,
        "skipped SemanticColor op (palette=None) must NOT set word-0 explicit bit"
    );
    assert_eq!(
        mask_no_pal[0] & color_bit,
        0,
        "skipped SemanticColor op (palette=None) must NOT mark word-0 explicit bit written"
    );
    assert_ne!(
        row_no_pal[0] & size_bit,
        0,
        "applied scalar op in mixed patch must still set its word-0 explicit bit"
    );
    assert_eq!(PatchTypo::FONT_SIZE.get(&row_no_pal[..n]), 19.0);

    // Control: with `Some(&palette)`, BOTH `color` and `font_size` apply and set explicit bits.
    let mut row_with_pal = [0u32; MAX_TABLE_WORDS];
    row_with_pal[..n].copy_from_slice(PatchTypo::DESC.defaults);
    assert!(mixed_view.apply_table_with_palette::<PatchTypo>(Some(&palette), &mut row_with_pal[..n]));
    assert_ne!(row_with_pal[0] & color_bit, 0);
    assert_ne!(row_with_pal[0] & size_bit, 0);
    assert_eq!(PatchTypo::COLOR.get(&row_with_pal[..n]), Rgba::from(palette[1]));
    assert_eq!(PatchTypo::FONT_SIZE.get(&row_with_pal[..n]), 19.0);
}
