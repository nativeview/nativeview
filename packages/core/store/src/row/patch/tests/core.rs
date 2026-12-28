use super::*;

#[test]
fn row_patch_preserves_packed_siblings_wide_opt_64bit_and_inherited_explicit_mask() {
    let mut patch = RowPatch::new();
    patch
        .set(PatchBox::ALIGN, PatchAlign::End)
        .set(PatchBox::OPT_TINT, Some(Rgba::rgb(11, 22, 33)))
        .set(PatchBox::STAMP, 0x0123_4567_89AB_CDEF)
        .set(PatchBox::GRID, GridLine::Span(3))
        .set(PatchTypo::COLOR, Rgba::WHITE)
        .set(PatchTypo::FONT_WEIGHT, 700);

    // Encode to flat words, validate, and apply via zero-copy RowPatchView.
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    assert!(RowPatch::validate(&words));
    let view = RowPatchView::from_words(&words).expect("valid patch words");

    assert_eq!(view.get_prop(PatchBox::ALIGN), Some(PatchAlign::End));
    assert_eq!(view.get_prop(PatchBox::WRAP), None);
    assert_eq!(view.get_prop(PatchBox::OPT_TINT), Some(Some(Rgba::rgb(11, 22, 33))));
    assert_eq!(view.get_prop(PatchBox::STAMP), Some(0x0123_4567_89AB_CDEF));
    assert_eq!(view.get_prop(PatchBox::GRID), Some(GridLine::Span(3)));
    assert_eq!(view.get_prop(PatchTypo::COLOR), Some(Rgba::WHITE));
    assert_eq!(view.get_prop(PatchTypo::FONT_SIZE), None);

    // Apply onto a row where sibling `wrap = true` shares the packed word with `align`:
    // `wrap` MUST remain intact!
    let mut store = NodeStore::new();
    let (n, child_n) = {
        let mut tx = store.tx();
        let n = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.set_children(n, &[c]);
        tx.edit::<PatchBox>(n)
            .wrap(true)
            .bg(Rgba::rgb(5, 6, 7))
            .label("keep-str");
        tx.edit::<PatchTypo>(n).font_size(24.0).family("Inter");
        commit_tx(tx);
        (n, c)
    };

    // Apply via Transaction::apply_row_patch and verify packed sibling & Str preservation.
    {
        let mut tx = store.tx();
        tx.apply_row_patch(n, view);
        commit_tx(tx);
    }
    let row = store.row::<PatchBox>(n);
    assert_eq!(row.align(), PatchAlign::End);
    assert!(row.wrap(), "packed sibling bit must stay untouched");
    assert_eq!(row.bg(), Rgba::rgb(5, 6, 7));
    assert_eq!(row.opt_tint(), Some(Rgba::rgb(11, 22, 33)));
    assert_eq!(row.stamp(), 0x0123_4567_89AB_CDEF);
    assert_eq!(row.grid(), GridLine::Span(3));
    assert_eq!(row.label(), "keep-str");

    // Inherited ResolvedRow::apply_patch propagates explicit bit to descendants!
    let root_typo = ResolvedRow::<PatchTypo>::root(&store);
    let mut parent_typo = ResolvedRow::<PatchTypo>::resolve(&store, n, &root_typo);
    assert_eq!(parent_typo.get().color(), Rgba::WHITE);
    assert_eq!(parent_typo.get().font_size(), 24.0);
    assert_eq!(parent_typo.get().font_weight(), 700);
    assert_eq!(parent_typo.get().family(), "Inter");

    let mut override_p = RowPatch::new();
    override_p.set(PatchTypo::COLOR, Rgba::BLACK); // explicit table default!
    let mut ov_words = Vec::new();
    assert!(override_p.write_words(&mut ov_words));
    assert!(parent_typo.apply_patch(RowPatchView::from_words(&ov_words).unwrap()));
    let child_typo = ResolvedRow::<PatchTypo>::resolve(&store, child_n, &parent_typo);
    assert_eq!(child_typo.get().color(), Rgba::BLACK);
    assert_eq!(child_typo.get().font_size(), 24.0);
    assert_eq!(child_typo.get().font_weight(), 700);
    assert_eq!(child_typo.get().family(), "Inter");
}

#[test]
fn nested_resource_refcounting_temp_scope_wire_topo_sort_and_reclaim() {
    let mut src = NodeStore::new();
    let mut dst = NodeStore::replica();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut wire = Vec::new();
    let mut dst_changes = ChangeSet::default();

    let (n, child_id, patch_id) = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let (cid, pid) = tx.with_temp_resources(|scope| {
            let cid = scope.intern(&ChildBlob(vec![10, 20, 30]));
            let mut p = RowPatch::new();
            p.set(PatchBox::BG, Rgba::rgb(1, 2, 3))
                .set_res_id(PatchBox::CHILD_BLOB, cid);
            let mut sub_tx = scope.tx();
            sub_tx.edit::<PatchBox>(n).patch_res(Some(&p));
            let pid = sub_tx.store().row::<PatchBox>(n).patch_res();
            (cid, pid)
        });
        let c = commit_tx(tx);
        enc.encode(&src, &c, &mut wire);
        let mut rtx = dst.tx();
        dec.apply(&mut rtx, &wire).expect("decode nested resource frame");
        rtx.commit_into(&mut dst_changes);
        (n, cid, pid)
    };

    // Both primary and replica own exactly 2 live resources (parent RowPatch + child ChildBlob).
    assert_eq!(src.stats().resources_live, 2);
    assert_eq!(dst.stats().resources_live, 2);
    let view = dst.resource::<RowPatch>(patch_id).expect("replica RowPatch view");
    assert_eq!(view.get_res_id(PatchBox::CHILD_BLOB), Some(child_id));
    assert_eq!(dst.resource::<ChildBlob>(child_id), Some(&[10u32, 20, 30][..]));

    // Full keyframe (`encode_full`) must also transitively discover `child_id` and emit it before `patch_id`.
    let mut keyframe = Vec::new();
    let mut kf_enc = WireEncoder::default();
    kf_enc.encode_full(&src, &mut keyframe);
    let mut kf_dst = NodeStore::replica();
    let mut kf_dec = WireDecoder::default();
    {
        let mut rtx = kf_dst.tx();
        kf_dec.apply(&mut rtx, &keyframe).expect("keyframe with nested resources");
        commit_tx(rtx);
    }
    assert_eq!(kf_dst.stats().resources_live, 2);
    assert_eq!(kf_dst.resource::<ChildBlob>(child_id), Some(&[10u32, 20, 30][..]));

    // Ephemeral parent updated in-place to reference a brand-new child in the SAME frame:
    // parent id was pushed to `defined` before child -> topological sort must emit child before parent!
    let new_child_id = {
        let mut tx = src.tx();
        let c0 = tx.with_temp_resources(|scope| {
            let cid = scope.intern(&ChildBlob(vec![99, 100]));
            let mut p = RowPatch::new();
            p.set_res_id(PatchBox::CHILD_BLOB, cid);
            scope.tx().edit::<PatchBox>(n).patch_res_ephemeral(&p);
            cid
        });
        let c = commit_tx(tx);
        wire.clear();
        enc.encode(&src, &c, &mut wire);
        let mut rtx = dst.tx();
        dec.apply(&mut rtx, &wire).expect("decode ephemeral switch");
        rtx.commit_into(&mut dst_changes);
        c0
    };
    assert_eq!(dst.resource::<ChildBlob>(new_child_id), Some(&[99u32, 100][..]));

    // Now remove node `n` -> cascading release drops both parent and child to 0 live resources & 0 slab words.
    {
        let mut tx = src.tx();
        tx.remove(n);
        let c = commit_tx(tx);
        wire.clear();
        enc.encode(&src, &c, &mut wire);
        let mut rtx = dst.tx();
        dec.apply(&mut rtx, &wire).expect("decode remove cascade");
        rtx.commit_into(&mut dst_changes);
    }
    assert_eq!(src.stats().resources_live, 0);
    assert_eq!(src.resources().words_live(), 0);
    assert_eq!(src.resources().child_edges_live(), 0);
    assert_eq!(dst.stats().resources_live, 0);
    assert_eq!(dst.resources().words_live(), 0);
    assert_eq!(dst.resources().child_edges_live(), 0);
}

#[test]
fn row_patch_validation_rejects_corrupt_and_hostile_wire_inputs() {
    // Empty slice, trailing words, non-zero masked-out bits, invalid flags, non-monotonic tables/words,
    // resource op with non-FULL clear_mask, and undeclared wire child_ids must all fail cleanly.
    assert!(!RowPatch::validate(&[]));
    assert!(RowPatch::validate(&[0]));
    assert!(!RowPatch::validate(&[0, 1])); // trailing word
    assert!(!RowPatch::validate(&[33])); // > MAX_PATCH_TABLES

    // Bad set_bits outside clear_mask.
    let key = PatchBox::KEY;
    assert!(!RowPatch::validate(&[1, key.lo(), key.hi(), 1, 0, 0x0F, 0xFF]));
    // Bad resource op with partial clear_mask.
    assert!(!RowPatch::validate(&[
        1,
        key.lo(),
        key.hi(),
        1,
        1u32 << 16,
        0x0000_FFFF,
        1
    ]));
    // Bad semantic color op with partial clear_mask or upper 16 bits set.
    assert!(!RowPatch::validate(&[
        1,
        key.lo(),
        key.hi(),
        1,
        2u32 << 16,
        0x0000_FFFF,
        1
    ]));
    assert!(!RowPatch::validate(&[
        1,
        key.lo(),
        key.hi(),
        1,
        2u32 << 16,
        u32::MAX,
        (1u32 << 16) | 1
    ]));
    // Bad unknown flag = 3.
    assert!(!RowPatch::validate(&[
        1,
        key.lo(),
        key.hi(),
        1,
        3u32 << 16,
        u32::MAX,
        1
    ]));
    // Duplicate / non-ascending word index.
    assert!(!RowPatch::validate(&[
        1,
        key.lo(),
        key.hi(),
        2,
        1,
        u32::MAX,
        0,
        1,
        u32::MAX,
        0,
    ]));

    // Wire `define_at` rejects undeclared child references at `get::<RowPatch>` and rejects cycles.
    let mut replica = NodeStore::replica();
    let child_bytes = 42u32.to_le_bytes();
    assert!(replica
        .resources
        .define_at(ResourceId(1), ChildBlob::KIND, false, &[], &child_bytes));
    let mut rp = RowPatch::new();
    rp.set_res_id(PatchBox::CHILD_BLOB, ResourceId(1));
    let mut rp_words = Vec::new();
    assert!(rp.write_words(&mut rp_words));
    let rp_bytes = crate::words_as_le_bytes(&rp_words).to_vec();
    // Define RowPatch WITHOUT listing ResourceId(1) in child_ids -> `get::<RowPatch>` MUST reject!
    assert!(replica
        .resources
        .define_at(ResourceId(2), RowPatch::KIND, false, &[], &rp_bytes));
    assert!(
        replica.resource::<RowPatch>(ResourceId(2)).is_none(),
        "wire RowPatch with undeclared child ResourceId must fail validation on get"
    );
    // Redefine WITH ResourceId(1) in child_ids -> `get::<RowPatch>` succeeds!
    assert!(replica.resources.define_at(
        ResourceId(2),
        RowPatch::KIND,
        false,
        &[ResourceId(1)],
        &rp_bytes
    ));
    assert!(replica.resource::<RowPatch>(ResourceId(2)).is_some());

    // Self-cycle and 2-node cycle on `define_at` MUST be rejected.
    assert!(!replica.resources.define_at(
        ResourceId(2),
        RowPatch::KIND,
        false,
        &[ResourceId(2)],
        &rp_bytes
    ));
    assert!(!replica.resources.define_at(
        ResourceId(1),
        ChildBlob::KIND,
        false,
        &[ResourceId(2)],
        &child_bytes
    ));

    // Hostile NV02 DefineResources with non-zero reserved flags or misaligned byte_len rejected.
    let mut body = Vec::new();
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(&ChildBlob::KIND.lo().to_le_bytes());
    body.extend_from_slice(&ChildBlob::KIND.hi().to_le_bytes());
    body.extend_from_slice(&2u32.to_le_bytes()); // invalid flags bit 1!
    body.extend_from_slice(&0u32.to_le_bytes()); // child_count = 0
    body.extend_from_slice(&4u32.to_le_bytes()); // byte_len = 4
    body.extend_from_slice(&1u32.to_le_bytes());
    let mut frame = Vec::new();
    frame.extend_from_slice(&crate::wire::MAGIC.to_le_bytes());
    frame.extend_from_slice(&(crate::wire::VERSION as u32).to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    let total_words = (6 + 2 + body.len() / 4) as u32;
    frame.extend_from_slice(&total_words.to_le_bytes());
    let head = (Op::DefineResources as u32) | (1u32 << 16);
    frame.extend_from_slice(&head.to_le_bytes());
    frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    let mut dec = WireDecoder::default();
    let mut r2 = NodeStore::replica();
    let mut tx = r2.tx();
    assert_eq!(
        dec.apply(&mut tx, &frame),
        Err(WireError::Resource {
            id: 1,
            kind: ChildBlob::KIND.0
        })
    );
}

#[test]
fn wire_resource_validation_is_cached_once_across_repeated_gets() {
    static VALIDATE_CALLS: AtomicUsize = AtomicUsize::new(0);

    #[derive(Debug, Clone)]
    struct CountedBlob(u32);

    impl FlatResource for CountedBlob {
        const KIND: nativeview_abi::Key64 = nativeview_abi::Key64::of("test.patch.counted_blob");
        type View<'a> = u32;

        fn write_words(&self, out: &mut Vec<u32>) -> bool {
            out.push(self.0);
            true
        }
        fn validate(words: &[u32]) -> bool {
            VALIDATE_CALLS.fetch_add(1, Ordering::Relaxed);
            words.len() == 1
        }
        fn view(words: ValidatedWords<'_, Self>) -> u32 {
            words[0]
        }
    }

    let mut replica = NodeStore::replica();
    let payload = 0x1234_5678u32.to_le_bytes();
    assert!(replica
        .resources
        .define_at(ResourceId::new(1, 0), CountedBlob::KIND, false, &[], &payload));
    replica.resources.retain(ResourceId::new(1, 0));

    VALIDATE_CALLS.store(0, Ordering::Relaxed);
    for _ in 0..100 {
        assert_eq!(
            replica.resource::<CountedBlob>(ResourceId::new(1, 0)),
            Some(0x1234_5678)
        );
    }
    assert_eq!(
        VALIDATE_CALLS.load(Ordering::Relaxed),
        1,
        "wire-origin ResourceStore::get must validate at most once and cache via OnceLock"
    );
}

#[test]
fn three_node_indirect_cycle_live_child_swap_and_ephemeral_cycle_fallback() {
    let mut replica = NodeStore::replica();
    let w = 7u32.to_le_bytes();
    let a = ResourceId::new(1, 0);
    let b = ResourceId::new(2, 0);
    let c = ResourceId::new(3, 0);
    assert!(replica.resources.define_at(c, ChildBlob::KIND, false, &[], &w));
    assert!(replica.resources.define_at(b, ChildBlob::KIND, false, &[c], &w));
    assert!(replica.resources.define_at(a, ChildBlob::KIND, false, &[b], &w));
    replica.resources.retain(a);
    assert_eq!(replica.stats().resources_live, 3);

    // 1. Direct `define_at` rejects 3-node indirect cycle C -> A (forming A -> B -> C -> A)
    //    without altering existing store state or refcounts.
    assert!(!replica.resources.define_at(c, ChildBlob::KIND, false, &[a], &w));
    assert_eq!(replica.stats().resources_live, 3);
    assert_eq!(replica.resources().children_of(c), &[]);

    // 2. Crafted NV02 wire frame attempting the same 3-node indirect cycle C -> A MUST fail cleanly.
    let mut body = Vec::new();
    body.extend_from_slice(&c.0.to_le_bytes());
    body.extend_from_slice(&ChildBlob::KIND.lo().to_le_bytes());
    body.extend_from_slice(&ChildBlob::KIND.hi().to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes()); // flags = 0
    body.extend_from_slice(&1u32.to_le_bytes()); // child_count = 1
    body.extend_from_slice(&a.0.to_le_bytes()); // child = A -> cycle!
    body.extend_from_slice(&4u32.to_le_bytes());
    body.extend_from_slice(&w);
    let mut frame = Vec::new();
    frame.extend_from_slice(&crate::wire::MAGIC.to_le_bytes());
    frame.extend_from_slice(&(crate::wire::VERSION as u32).to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&((6 + 2 + body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&((Op::DefineResources as u32) | (1u32 << 16)).to_le_bytes());
    frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    let mut dec = WireDecoder::default();
    {
        let mut rtx = replica.tx();
        assert_eq!(
            dec.apply(&mut rtx, &frame),
            Err(WireError::Resource {
                id: c.0,
                kind: ChildBlob::KIND.0
            })
        );
    }
    assert_eq!(replica.stats().resources_live, 3);
    assert_eq!(replica.resources().children_of(c), &[]);

    // 3. Live wire entry redefinition swapping children: A -> [B] redefined to A -> [D].
    let d = ResourceId::new(4, 0);
    assert!(replica.resources.define_at(d, ChildBlob::KIND, false, &[], &w));
    assert!(replica.resources.define_at(a, ChildBlob::KIND, false, &[d], &w));
    replica.resources.end_frame();
    assert!(replica.resources().is_live(a));
    assert!(replica.resources().is_live(d), "new child D must be retained");
    assert!(!replica.resources().is_live(b), "old child B must be released");
    assert!(!replica.resources().is_live(c), "transitive old grandchild C must be released");

    // 4. Ephemeral `creates_cycle` fresh-slot fallback in `finish_ephemeral_scratch`.
    let mut store = NodeStore::new();
    let eph = store.resources.set_ephemeral(ResourceId::NONE, &RowPatch::new());
    assert!(!eph.is_none());
    let mut self_ref = RowPatch::new();
    self_ref.set_res_id(PatchBox::PATCH_RES, eph);
    let fresh = store.resources.set_ephemeral(eph, &self_ref);
    assert!(!fresh.is_none());
    assert_ne!(
        fresh, eph,
        "ephemeral rewrite referencing `old` must fall back to a fresh slot instead of creating a cycle"
    );
    assert_eq!(store.resources().children_of(fresh), &[eph]);
}

#[test]
fn row_patch_set_registers_unseen_table_before_apply() {
    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.patch.lazy_unseen", storage = "sparse", flags = "publish")]
    struct LazyUnseen {
        #[effect(paint)]
        tint: Rgba,
    }

    // Never call `LazyUnseen::slot()` or `tx.edit::<LazyUnseen>()` first!
    let mut patch = RowPatch::new();
    let expected = Rgba::rgb(12, 34, 56);
    patch.set(LazyUnseen::TINT, expected);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let view = RowPatchView::from_validated_words(&words);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.spawn().id();
    tx.apply_row_patch(n, view);
    commit_tx(tx);

    let row = store
        .try_row::<LazyUnseen>(n)
        .expect("RowPatch::set must register its table slot so tx.apply_row_patch commits it");
    assert_eq!(row.tint(), expected);
}

#[test]
fn const_patch_buf_builds_validated_words_at_compile_time() {
    use crate::{ConstPatchBuf, NvTable, SemanticColorSlot, WordOp, WORD_OP_SEMANTIC_COLOR};

    const BUF: ConstPatchBuf = ConstPatchBuf::new()
        .set_scalar_raw(
            PatchBox::DESC.key,
            PatchBox::WIDTH.word(),
            PatchBox::WIDTH.shift(),
            PatchBox::WIDTH.mask(),
            Length::points(48.0).0,
            PatchBox::WIDTH.explicit_bit(),
        )
        .set_scalar_raw(
            PatchBox::DESC.key,
            PatchBox::ALIGN.word(),
            PatchBox::ALIGN.shift(),
            PatchBox::ALIGN.mask(),
            PatchAlign::Center as u32,
            PatchBox::ALIGN.explicit_bit(),
        )
        .set_scalar_raw(
            PatchBox::DESC.key,
            PatchBox::WRAP.word(),
            PatchBox::WRAP.shift(),
            PatchBox::WRAP.mask(),
            1,
            PatchBox::WRAP.explicit_bit(),
        )
        .set_semantic_color_raw(
            PatchBox::DESC.key,
            PatchBox::BG.word(),
            SemanticColorSlot::role_alpha_u8(2, 128),
            PatchBox::BG.explicit_bit(),
        );
    const LEN: usize = BUF.word_len();
    const WORDS: [u32; LEN] = BUF.write_into::<LEN>();
    const VALID: bool = RowPatch::validate_words(&WORDS);
    const HAS_SEM: bool = RowPatch::words_have_semantic_colors(&WORDS);
    const VIEW: RowPatchView<'static> = RowPatchView::from_validated_words(&WORDS);

    const { assert!(VALID) };
    const { assert!(HAS_SEM) };
    assert_eq!(VIEW.table_count(), 1);
    assert_eq!(VIEW.get_prop(PatchBox::WIDTH), Some(Length::points(48.0)));
    assert_eq!(VIEW.get_prop(PatchBox::ALIGN), Some(PatchAlign::Center));
    assert_eq!(VIEW.get_prop(PatchBox::WRAP), Some(true));
    assert_eq!(
        VIEW.get_semantic_color(PatchBox::BG),
        Some(SemanticColorSlot::role_alpha_u8(2, 128))
    );

    const SEM_OP: WordOp = WordOp::semantic_color(0, SemanticColorSlot::role(1)).unwrap();
    const ENCODED: [u32; 3] = SEM_OP.encode_words();
    assert_eq!((ENCODED[0] >> 16) as u16, WORD_OP_SEMANTIC_COLOR);
    assert_eq!(ENCODED[1], u32::MAX);
    assert_eq!(ENCODED[2], u32::from(SemanticColorSlot::role(1).raw()));
}

#[test]
fn apply_row_patch_binds_unbinds_and_diff_clears_semantic_colors() {
    use crate::{NvTable, SemanticColorSlot, SEMANTIC_COLOR_COUNT};
    use nativeview_abi::ColorRgba;

    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "nv.visual", storage = "dense", flags = "publish")]
    struct TestVisual {
        #[effect(paint)]
        background: Rgba,
        #[effect(paint)]
        border_color: Rgba,
        #[effect(paint)]
        outline_color: Rgba,
        #[effect(paint)]
        #[default(1.0)]
        opacity: f32,
    }

    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "nv.typography", storage = "sparse", flags = "publish", inherited)]
    struct TestTypo {
        #[effect(paint)]
        #[default(Rgba::BLACK)]
        color: Rgba,
        #[effect(measure)]
        #[default(16.0)]
        font_size: f32,
    }

    let _ = TestVisual::slot();
    let _ = TestTypo::slot();

    let mut light = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    light[1] = ColorRgba::rgb(250, 250, 250);
    light[2] = ColorRgba::rgb(20, 20, 20);
    light[3] = ColorRgba::rgb(200, 200, 210);

    let mut dark = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    dark[1] = ColorRgba::rgb(18, 18, 22);
    dark[2] = ColorRgba::rgb(240, 240, 245);
    dark[3] = ColorRgba::rgb(60, 60, 72);

    let mut store = NodeStore::new();
    let n = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light);
        let id = tx.spawn().id();
        commit_tx(tx);
        id
    };

    // Apply semantic patch for bg + border + text color.
    let mut sem_patch = RowPatch::new();
    sem_patch
        .set_semantic_color(TestVisual::BACKGROUND, SemanticColorSlot::role(1))
        .set_semantic_color(TestVisual::BORDER_COLOR, SemanticColorSlot::role(3))
        .set_semantic_color(TestTypo::COLOR, SemanticColorSlot::role(2))
        .set(TestTypo::FONT_SIZE, 14.0);
    let mut sem_words = Vec::new();
    assert!(sem_patch.write_words(&mut sem_words));
    let sem_view = RowPatchView::from_validated_words(&sem_words);

    {
        let mut tx = store.tx();
        tx.apply_row_patch(n, sem_view);
        commit_tx(tx);
    }

    assert_eq!(store.row::<TestVisual>(n).background(), Rgba::from(light[1]));
    assert_eq!(store.row::<TestVisual>(n).border_color(), Rgba::from(light[3]));
    assert_eq!(store.row::<TestTypo>(n).color(), Rgba::from(light[2]));
    assert!(store.row::<TestTypo>(n).is_color_explicit());
    let bindings = store
        .semantic_color_bindings(n)
        .expect("apply_row_patch must register SemanticColorBindings");
    assert_eq!(bindings.background, SemanticColorSlot::role(1));
    assert_eq!(bindings.border_color, SemanticColorSlot::role(3));
    assert_eq!(bindings.text_color, SemanticColorSlot::role(2));

    // Flip palette Light -> Dark: store.resolve_semantic_color reflects dark immediately.
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(dark);
        commit_tx(tx);
    }
    assert_eq!(
        store.resolve_semantic_color(n, store.semantic_color_bindings(n).unwrap().background),
        Some(dark[1])
    );

    // Switch background to concrete scalar color: must unbind background while preserving border/text.
    let red = Rgba::rgb(239, 68, 68);
    let mut red_patch = RowPatch::new();
    red_patch.set(TestVisual::BACKGROUND, red);
    let mut red_words = Vec::new();
    assert!(red_patch.write_words(&mut red_words));
    let red_view = RowPatchView::from_validated_words(&red_words);

    {
        let mut tx = store.tx();
        tx.clear_row_patch_diff(n, sem_view, Some(red_view), None, None);
        tx.apply_row_patch(n, red_view);
        commit_tx(tx);
    }
    assert_eq!(store.row::<TestVisual>(n).background(), red);
    assert_eq!(store.row::<TestVisual>(n).border_color(), Rgba::TRANSPARENT);
    assert!(!store.row::<TestTypo>(n).is_color_explicit());
    assert!(!store.row::<TestTypo>(n).is_font_size_explicit());
    assert!(
        store.semantic_color_bindings(n).is_none(),
        "switching to concrete scalar + diff-clearing dropped channels must unbind all stale semantic colors"
    );
}

