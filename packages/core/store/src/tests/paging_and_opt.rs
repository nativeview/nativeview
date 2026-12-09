use super::*;

#[test]
fn incremental_delta_create_nodes_grows_geometrically_not_quadratically() {
    use crate::wire::{Op, WireDecoder};

    let mut replica = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    let mut prev_cap = replica.nodes_cap();
    let mut reallocs = 0usize;

    for step in 1..=2_000u32 {
        let create = step.to_le_bytes();
        let frame =
            build_wire_frame_num(u64::from(step), &[(Op::CreateNodes as u8, 0, 1, &create)]);
        let mut tx = replica.tx();
        dec.apply(&mut tx, &frame)
            .expect("incremental 1-node delta must succeed");
        tx.commit_into(&mut changes);
        let cur_cap = replica.nodes_cap();
        if cur_cap != prev_cap {
            assert!(cur_cap > prev_cap);
            prev_cap = cur_cap;
            reallocs += 1;
        }
    }
    assert_eq!(replica.capacity(), 2_001);
    assert!(
        reallocs <= 16,
        "2,000 sequential 1-node CreateNodes deltas must grow geometrically (<= 16 reallocs), got {reallocs}"
    );
    assert!(
        replica.nodes_cap() <= 4_096,
        "nodes_cap must stay bounded by geometric doubling, got {}",
        replica.nodes_cap()
    );

    // Deleting and recycling a slot in a subsequent delta must perform ZERO reallocations.
    let cap_before_recycle = replica.nodes_cap();
    let rem_body = 500u32.to_le_bytes();
    let rem_frame = build_wire_frame_num(2_001, &[(Op::RemoveNodes as u8, 0, 1, &rem_body)]);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &rem_frame).expect("remove node 500");
        tx.commit_into(&mut changes);
    }
    let recycled = NodeId::from_index(crate::id::NodeIndex(500), 1);
    let rec_body = recycled.raw().to_le_bytes();
    let rec_frame = build_wire_frame_num(2_002, &[(Op::CreateNodes as u8, 0, 1, &rec_body)]);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &rec_frame)
            .expect("create into recycled slot");
        tx.commit_into(&mut changes);
    }
    assert!(replica.is_live(recycled));
    assert_eq!(
        replica.nodes_cap(),
        cap_before_recycle,
        "recycling an existing free slot must not grow nodes_cap"
    );
}

#[test]
fn node_and_resource_slabs_never_double_past_session_budget_and_account_prereserve() {
    use crate::wire::budget::{SESSION_BASE_SLOT_BYTES, WIRE_SLOT_MULTIPLIER};
    use crate::wire::{Op, WireDecoder, WireError};

    // 1. ResourceStore::entries overshoot guard: Frame 1 at ~97% of the base budget + Frame 2 one
    //    slot further must clamp capacity to SessionBudget (never 2x); ~120% is refused. Ids derive
    //    from `ENTRY_BYTES` so the guard holds whatever an `Entry` weighs.
    let rid1 =
        (SESSION_BASE_SLOT_BYTES / 32 * 31 / crate::resource::ResourceStore::ENTRY_BYTES) as u32;
    let blob = Shadows(vec![1.5]).to_le_bytes();
    let build_res = |fnum: u64, rid: u32| {
        let mut def = Vec::new();
        def.extend_from_slice(&rid.to_le_bytes());
        def.extend_from_slice(&Shadows::KIND.lo().to_le_bytes());
        def.extend_from_slice(&Shadows::KIND.hi().to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes());
        def.extend_from_slice(&0u32.to_le_bytes()); // child_count
        def.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        def.extend_from_slice(&blob);
        build_wire_frame_num(fnum, &[(Op::DefineResources as u8, 0, 1, &def)])
    };
    let rf1 = build_res(1, rid1);
    let rf2 = build_res(2, rid1 + 1);
    let rf3 = build_res(3, rid1 / 5 * 6);
    let mut r_store = NodeStore::replica();
    let mut r_dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    {
        let mut tx = r_store.tx();
        r_dec
            .apply(&mut tx, &rf1)
            .expect("~97% of the budget fits");
        tx.commit_into(&mut changes);
    }
    assert_eq!(r_store.resources.entries_cap(), rid1 as usize + 1);
    {
        let mut tx = r_store.tx();
        r_dec
            .apply(&mut tx, &rf2)
            .expect("one more slot fits under clamped target");
        tx.commit_into(&mut changes);
    }
    let max_res_bytes = SESSION_BASE_SLOT_BYTES + (rf1.len() + rf2.len()) * WIRE_SLOT_MULTIPLIER;
    let res_cap_bytes =
        (r_store.resources.entries_cap() - 1) * crate::resource::ResourceStore::ENTRY_BYTES;
    assert!(
        res_cap_bytes <= max_res_bytes,
        "ResourceStore::entries capacity ({res_cap_bytes} B) must NEVER double past SessionBudget ({max_res_bytes} B)"
    );
    let cap_before_rf3 = r_store.resources.entries_cap();
    {
        let mut tx = r_store.tx();
        assert_eq!(r_dec.apply(&mut tx, &rf3), Err(WireError::Budget));
    }
    assert_eq!(r_store.resources.entries_cap(), cap_before_rf3);

    // 2. NodeStore::nodes overshoot guard: Frame 1 NodeId::new(500_000, 0) (~16.00 MB) + Frame 2
    //    NodeId(500_001) (+1) must clamp nodes_cap to SessionBudget (never 2x to 1_000_002).
    let nf1 = build_wire_frame_num(
        1,
        &[(Op::CreateNodes as u8, 0, 1, &500_000u32.to_le_bytes())],
    );
    let nf2 = build_wire_frame_num(
        2,
        &[(Op::CreateNodes as u8, 0, 1, &500_001u32.to_le_bytes())],
    );
    let nf3 = build_wire_frame_num(
        3,
        &[(Op::CreateNodes as u8, 0, 1, &600_000u32.to_le_bytes())],
    );
    let mut n_store = NodeStore::replica();
    let mut n_dec = WireDecoder::default();
    {
        let mut tx = n_store.tx();
        n_dec.apply(&mut tx, &nf1).expect("NodeId::new(500_000, 0) fits");
        tx.commit_into(&mut changes);
    }
    assert_eq!(n_store.nodes_cap(), 500_001);
    {
        let mut tx = n_store.tx();
        n_dec
            .apply(&mut tx, &nf2)
            .expect("NodeId(500_001) fits under clamped target");
        tx.commit_into(&mut changes);
    }
    let max_node_bytes = SESSION_BASE_SLOT_BYTES + (nf1.len() + nf2.len()) * WIRE_SLOT_MULTIPLIER;
    let node_cap_bytes = (n_store.nodes_cap() - 2) * size_of::<crate::NodeRow>();
    assert!(
        node_cap_bytes <= max_node_bytes,
        "NodeStore::nodes capacity ({node_cap_bytes} B) must NEVER double past SessionBudget ({max_node_bytes} B)"
    );
    let cap_before_nf3 = n_store.nodes_cap();
    {
        let mut tx = n_store.tx();
        assert_eq!(n_dec.apply(&mut tx, &nf3), Err(WireError::Budget));
    }
    assert_eq!(n_store.nodes_cap(), cap_before_nf3);

    // 3. Pre-calling `reserve_for_frame0` before `WireDecoder::apply` must charge pre-reserved
    //    `nodes` capacity so callers cannot bypass `SessionBudget`.
    let mut pre_store = NodeStore::replica();
    pre_store
        .reserve_for_frame0(500_000, 2_000_000)
        .expect("pre-reserve 500k nodes (~16 MB)");
    let res_100k = build_res(1, 100_000); // ~6 MB > ~0.78 MB remaining after 16 MB pre-reserve
    let mut pre_dec = WireDecoder::default();
    let mut tx = pre_store.tx();
    assert_eq!(
        pre_dec.apply(&mut tx, &res_100k),
        Err(WireError::Budget),
        "pre-reserved NodeStore::nodes capacity must be charged against SessionBudget"
    );
}

#[test]
fn paged_index_try_set_dir_doubling_never_starves_required_pool_growth() {
    use crate::column::PagedIndex;
    use crate::id::NodeIndex;
    use crate::wire::WireError;
    use crate::wire::budget::SessionBudget;

    // Case A: dir.cap == 500, pool.cap == 100, remaining == 2,000 B.
    // `min_dir = 4 B`, `min_pool = 1,024 B`, `double_dir = 2,000 B`.
    // Speculative `dir` doubling must reserve `min_pool` (1,024 B) first, clamping `dir` to
    // `500 + 976/4 = 744` so `pool` still gets its required 1,024 B page.
    let mut idx = PagedIndex::with_exact_caps(500, 100);
    let mut budget = SessionBudget::with_limit(2_000);
    let target_node = NodeIndex(500 * 256);
    idx.try_set(target_node, 7, &mut budget)
        .expect("dir doubling must not starve required pool page");
    assert_eq!(idx.get(target_node), Some(6));
    assert_eq!(idx.dir_cap(), 744);
    assert_eq!(idx.pool_cap(), 101);
    assert_eq!(budget.remaining(), 0);

    // Case B: Exact minimum fit (4 B dir + 1,024 B pool = 1,028 B) succeeds cleanly.
    let mut exact = PagedIndex::with_exact_caps(500, 100);
    let mut exact_budget = SessionBudget::with_limit(1_028);
    exact
        .try_set(target_node, 9, &mut exact_budget)
        .expect("exact 1,028 B budget must succeed");
    assert_eq!(exact.get(target_node), Some(8));
    assert_eq!(exact.dir_cap(), 501);
    assert_eq!(exact.pool_cap(), 101);
    assert_eq!(exact_budget.remaining(), 0);

    // Case C: 1 byte short (1,027 B) fails with WireError::Budget and performs ZERO allocations.
    let mut short = PagedIndex::with_exact_caps(500, 100);
    let mut short_budget = SessionBudget::with_limit(1_027);
    assert_eq!(
        short.try_set(target_node, 9, &mut short_budget),
        Err(WireError::Budget)
    );
    assert_eq!(short.dir_cap(), 500);
    assert_eq!(short.pool_cap(), 100);
    assert_eq!(short_budget.remaining(), 1_027);
}

#[test]
fn opt_word_wide_option_64bit_flags_and_grid_line_roundtrip_and_wire() {
    use crate::wire::{WireDecoder, WireEncoder};
    use crate::{word_flags, GridLine};

    word_flags! {
        pub struct SampleFlags(u8) {
            const A = 1 << 0;
            const B = 1 << 1;
            const C = 1 << 2;
        }
    }

    #[derive(crate::NvTable)]
    #[nv_table(name = "test.c2_all", storage = "sparse", flags = "publish")]
    #[allow(dead_code)]
    pub struct C2All {
        #[effect(paint)]
        pub opt_bool: Option<bool>,
        #[effect(paint)]
        pub opt_u8: Option<u8>,
        #[effect(paint)]
        pub opt_i8: Option<i8>,
        #[effect(paint)]
        pub opt_u16: Option<u16>,
        #[effect(paint)]
        pub opt_i16: Option<i16>,
        #[effect(paint)]
        pub opt_align: Option<Align>,
        #[effect(paint)]
        pub opt_flags: Option<SampleFlags>,
        #[effect(layout)]
        pub opt_len: Option<Length>,
        #[effect(layout)]
        pub opt_grid: Option<GridLine>,
        #[effect(semantics)]
        pub opt_node: Option<NodeId>,
        #[effect(semantics)]
        pub opt_surf: Option<nativeview_abi::SurfaceId>,
        #[effect(paint)]
        pub wide_f32: Option<f32>,
        #[effect(paint)]
        pub wide_u32: Option<u32>,
        #[effect(paint)]
        pub wide_i32: Option<i32>,
        #[effect(paint)]
        pub wide_rgba: Option<Rgba>,
        #[effect(paint)]
        pub wide_u64: u64,
        #[effect(paint)]
        pub wide_i64: i64,
        #[effect(paint)]
        pub wide_f64: f64,
    }

    let mut src = NodeStore::new();
    let mut tx = src.tx();
    let def_n = tx.create();
    let full_n = tx.create();
    tx.set_children(NodeId::ROOT, &[def_n, full_n]);
    let _ = tx.edit::<C2All>(def_n);
    tx.edit::<C2All>(full_n)
        .opt_bool(Some(false))
        .opt_u8(Some(u8::MAX))
        .opt_i8(Some(i8::MIN))
        .opt_u16(Some(u16::MAX))
        .opt_i16(Some(i16::MIN))
        .opt_align(Some(Align::Start))
        .opt_flags(Some(SampleFlags::A | SampleFlags::C))
        .opt_len(Some(Length::points(0.0)))
        .opt_grid(Some(GridLine::Span(3)))
        .opt_node(Some(NodeId::ROOT))
        .opt_surf(Some(nativeview_abi::SurfaceId::ROOT))
        .wide_f32(Some(0.0))
        .wide_u32(Some(u32::MAX))
        .wide_i32(Some(i32::MIN))
        .wide_rgba(Some(Rgba::TRANSPARENT))
        .wide_u64(0x1234_5678_9ABC_DEF0)
        .wide_i64(-0x1234_5678_9ABC_DEF0)
        .wide_f64(core::f64::consts::PI);

    // Typed `tx.set` via generated `Prop` handles (including wide & 64-bit).
    tx.set(def_n, C2All::WIDE_F32, Some(2.5));
    tx.set(def_n, C2All::WIDE_U64, 99u64);
    let changes = commit_tx(tx);

    // Wire roundtrip into a replica store.
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    enc.encode(&src, &changes, &mut wire);

    let mut dst = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut dst_tx = dst.tx();
    dec.apply(&mut dst_tx, &wire).expect("NV02 decode C2All");
    commit_tx(dst_tx);

    let d = dst.try_row::<C2All>(def_n).unwrap();
    assert_eq!(d.opt_bool(), None);
    assert_eq!(d.opt_u8(), None);
    assert_eq!(d.opt_i16(), None);
    assert_eq!(d.opt_align(), None);
    assert_eq!(d.opt_flags(), None);
    assert_eq!(d.opt_len(), None);
    assert_eq!(d.opt_grid(), None);
    assert_eq!(d.opt_node(), None);
    assert_eq!(d.wide_f32(), Some(2.5));
    assert_eq!(d.wide_u32(), None);
    assert_eq!(d.wide_rgba(), None);
    assert_eq!(d.wide_u64(), 99);
    assert_eq!(d.wide_i64(), 0);
    assert_eq!(d.wide_f64(), 0.0);

    // Sentinel boundary values must roundtrip as `Some(...)` (never conflated with `None`).
    let f = dst.try_row::<C2All>(full_n).unwrap();
    assert_eq!(f.opt_bool(), Some(false));
    assert_eq!(f.opt_u8(), Some(u8::MAX));
    assert_eq!(f.opt_i8(), Some(i8::MIN));
    assert_eq!(f.opt_u16(), Some(u16::MAX));
    assert_eq!(f.opt_i16(), Some(i16::MIN));
    assert_eq!(f.opt_align(), Some(Align::Start));
    assert_eq!(f.opt_flags(), Some(SampleFlags::A | SampleFlags::C));
    assert_eq!(f.opt_len(), Some(Length::points(0.0)));
    assert_eq!(f.opt_grid(), Some(GridLine::Span(3)));
    assert_eq!(f.opt_node(), Some(NodeId::ROOT));
    assert_eq!(f.opt_surf(), Some(nativeview_abi::SurfaceId::ROOT));
    assert_eq!(f.wide_f32(), Some(0.0));
    assert_eq!(f.wide_u32(), Some(u32::MAX));
    assert_eq!(f.wide_i32(), Some(i32::MIN));
    assert_eq!(f.wide_rgba(), Some(Rgba::TRANSPARENT));
    assert_eq!(f.wide_u64(), 0x1234_5678_9ABC_DEF0);
    assert_eq!(f.wide_i64(), -0x1234_5678_9ABC_DEF0);
    assert_eq!(f.wide_f64(), core::f64::consts::PI);

    // Clearing a wide Option back to None works cleanly.
    let mut tx2 = dst.tx();
    tx2.edit::<C2All>(full_n).wide_f32(None).wide_rgba(None);
    commit_tx(tx2);
    let f2 = dst.try_row::<C2All>(full_n).unwrap();
    assert_eq!(f2.wide_f32(), None);
    assert_eq!(f2.wide_rgba(), None);
    assert_eq!(f2.wide_u32(), Some(u32::MAX));
}
