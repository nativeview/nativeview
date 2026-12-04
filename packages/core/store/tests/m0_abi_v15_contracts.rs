//! Slice M0 contract tests:
//! - Declarative `realization_priority: u8` on `TableDesc` and `NV02` v3 `Op::DeclareTables`
//! - Dynamic `cdylib` slots (`96..127`) driving `NvNodeRow::primary_slot` automatically
//! - Swap-remove NOT polluting `NvTableView::dirty_owners`
//! - `NvTableView::detached_owners` firing on table detach from live nodes (and cancelling cleanly
//!   on node removal or detach + re-attach)

use nativeview_abi::table::{table_flags, Storage};
use nativeview_abi::Key64;
use nativeview_store::wire::{Op, WireDecoder, WireEncoder, WireError, MAGIC, VERSION};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, RealizationOrder, TableSlot};

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "m0.test.modifier", storage = "sparse", flags = "publish")]
struct TestModifier {
    #[effect(paint)]
    flag: u32,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "m0.test.text",
    storage = "sparse",
    flags = "publish",
    priority = 10
)]
struct TestText {
    #[effect(paint)]
    val: u32,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "m0.test.image",
    storage = "sparse",
    flags = "publish",
    priority = 50
)]
struct TestImage {
    #[effect(paint)]
    src: u32,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(
    name = "m0.test.canvas",
    storage = "sparse",
    flags = "publish",
    priority = 115
)]
struct TestCanvas {
    #[effect(paint)]
    rev: u32,
}

fn build_nv02_frame(frame: u64, ops: &[(u8, u8, u32, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for &(tag, slot, count, body) in ops {
        let head = (tag as u32) | ((slot as u32) << 8) | (count.min(0xFFFF) << 16);
        let extra = usize::from(count >= 0xFFFF) * 4;
        let padded = (body.len() + extra).div_ceil(4) * 4;
        out.extend_from_slice(&head.to_le_bytes());
        out.extend_from_slice(&((padded / 4) as u32).to_le_bytes());
        if count >= 0xFFFF {
            out.extend_from_slice(&count.to_le_bytes());
        }
        out.extend_from_slice(body);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let words = (out.len() / 4) as u32;
    out[20..24].copy_from_slice(&words.to_le_bytes());
    out
}

fn build_dynamic_decl(wire_slot: u8, name: &str, priority_word: u32) -> Vec<u8> {
    let mut b = Vec::new();
    nativeview_store::wire::DeclareTableWire {
        key: Key64::of(name),
        schema_hash: Key64::of(&format!("{name}.schema")).0,
        wire_slot: nativeview_store::TableSlot(wire_slot),
        storage: Storage::Sparse as u8,
        flags: table_flags::PUBLISH_TO_SCENE,
        words: 1,
        str_words: 0,
        resource_words: 0,
        realization_priority: priority_word,
        defaults: &[0],
        word_effects: &[nativeview_abi::table::effect::PAINT],
        name,
    }
    .encode(&mut b);
    b
}

#[test]
fn declarative_priority_and_dynamic_cdylib_slot_drive_primary_slot() {
    assert_eq!(TestModifier::DESC.realization_priority, 0);
    assert_eq!(TestText::DESC.realization_priority, 10);
    assert_eq!(TestImage::DESC.realization_priority, 50);
    assert_eq!(TestCanvas::DESC.realization_priority, 115);

    // 1. Automatic realization ordering works on a fresh store with NO explicit `set_realization_order`.
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.edit::<TestModifier>(n).flag(1);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(
        src.primary_slot(n),
        TableSlot::NONE,
        "priority-0 modifier must never claim primary_slot"
    );

    {
        let mut tx = src.tx();
        tx.edit::<TestText>(n).val(1);
        tx.commit_into(&mut changes);
    }
    assert_eq!(src.primary_slot(n), TestText::slot());

    {
        let mut tx = src.tx();
        tx.edit::<TestImage>(n).src(7);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        src.primary_slot(n),
        TestImage::slot(),
        "Image(50) must outrank Text(10)"
    );

    {
        let mut tx = src.tx();
        tx.edit::<TestCanvas>(n).rev(2);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        src.primary_slot(n),
        TestCanvas::slot(),
        "Canvas(115) must outrank Image(50)"
    );

    // 2. Dynamic cdylib table (wire-declared into dynamic slots `96..127`) drives `primary_slot`
    //    identically to static tables — including overriding static Image(50) and falling back on detach.
    let mut replica = NodeStore::replica();
    replica.set_realization_order(RealizationOrder::new().with::<TestImage>().with::<TestText>());
    let mut dec = WireDecoder::default();

    // First send static Image(50) on node 2 from a sender store.
    let mut sender = NodeStore::new();
    let mut enc = WireEncoder::default();
    let mut wire = Vec::new();
    let n2 = {
        let mut tx = sender.tx();
        let n2 = tx.create();
        tx.set_children(NodeId::ROOT, &[n2]);
        tx.edit::<TestImage>(n2).src(9);
        tx.commit_into(&mut changes);
        n2
    };
    enc.encode(&sender, &changes, &mut wire);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &wire).expect("apply static frame");
        tx.commit_into(&mut changes);
    }
    assert_eq!(replica.primary_slot(n2), TestImage::slot());

    // Now mid-session, declare a dynamic cdylib component table with priority 120 (> Image 50)
    // and patch node 2 with it.
    let dyn_decl = build_dynamic_decl(80, "cdylib.m0.video", 120);
    let mut patch_body = Vec::new();
    patch_body.extend_from_slice(&n2.raw().to_le_bytes());
    patch_body.extend_from_slice(&1u32.to_le_bytes()); // word 0 mask
    patch_body.extend_from_slice(&42u32.to_le_bytes());
    let f2 = build_nv02_frame(
        2,
        &[
            (Op::DeclareTables as u8, 0, 1, &dyn_decl),
            (Op::Patch as u8, 80, 1, &patch_body),
        ],
    );
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f2).expect("apply dynamic table frame");
        tx.commit_into(&mut changes);
    }
    let dyn_slot = replica.primary_slot(n2);
    assert!(
        (96..128).contains(&dyn_slot.0),
        "dynamic cdylib table must occupy slot 96..127 and claim primary_slot, got {:?}",
        dyn_slot
    );

    // A priority-0 dynamic modifier declared mid-session must NOT displace the realizing dynamic slot.
    let dyn_mod = build_dynamic_decl(81, "cdylib.m0.blur_mod", 0);
    let f3 = build_nv02_frame(
        3,
        &[
            (Op::DeclareTables as u8, 0, 1, &dyn_mod),
            (Op::Patch as u8, 81, 1, &patch_body),
        ],
    );
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f3).expect("apply priority-0 dynamic modifier");
        tx.commit_into(&mut changes);
    }
    assert_eq!(replica.primary_slot(n2), dyn_slot);

    // Detaching the dynamic cdylib table falls back cleanly to static TestImage(50).
    let detach_body = n2.raw().to_le_bytes();
    let f4 = build_nv02_frame(4, &[(Op::Detach as u8, 80, 1, &detach_body)]);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f4).expect("detach dynamic table");
        tx.commit_into(&mut changes);
    }
    assert_eq!(replica.primary_slot(n2), TestImage::slot());

    // 3. NV02 v7 packs u8 priority [0..8] + u8 flags_hi [8..16], rejects non-zero upper bits [16..32],
    //    and rejects re-declaring an existing table with wrong priority.
    let bad_prio_key = Key64::of("cdylib.m0.bad_prio").0;
    let bad_prio_decl = build_dynamic_decl(82, "cdylib.m0.bad_prio", 1 << 16);
    let f_bad = build_nv02_frame(5, &[(Op::DeclareTables as u8, 0, 1, &bad_prio_decl)]);
    {
        let mut tx = replica.tx();
        assert_eq!(
            dec.apply(&mut tx, &f_bad),
            Err(WireError::SchemaMismatch { key: bad_prio_key })
        );
    }
    let wrong_prio_key = Key64::of("cdylib.m0.video").0;
    let wrong_prio_decl = build_dynamic_decl(83, "cdylib.m0.video", 99);
    let f_wrong = build_nv02_frame(5, &[(Op::DeclareTables as u8, 0, 1, &wrong_prio_decl)]);
    {
        let mut tx = replica.tx();
        assert_eq!(
            dec.apply(&mut tx, &f_wrong),
            Err(WireError::SchemaMismatch { key: wrong_prio_key })
        );
    }
}

#[test]
fn swap_remove_does_not_pollute_dirty_owners_and_detached_owners_fires_only_for_live_detaches() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (a, b, c) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.edit::<TestCanvas>(a).rev(1);
        tx.edit::<TestCanvas>(b).rev(2);
        tx.edit::<TestCanvas>(c).rev(3);
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    // Frame 2: detach `a` (swap-removes `c` into row 0) and remove `b` (dead node must NOT enter detached_owners).
    {
        let mut tx = store.tx();
        tx.detach::<TestCanvas>(a);
        tx.remove(b);
        tx.commit_into(&mut changes);
    }
    let mut views = Vec::new();
    let mut owners_buf = Vec::new();
    store.publish_table_views(&changes, &mut views, &mut owners_buf);
    let view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("TestCanvas published");
    assert_eq!(view.row_count, 1);
    assert_eq!(
        view.dirty_count, 0,
        "swap-remove relocation of unmodified `c` must NOT populate dirty_owners"
    );
    assert!(view.dirty_owners.is_null());
    assert_eq!(
        view.detached_count, 1,
        "live detach `a` must populate detached_owners, while removed node `b` must not"
    );
    // SAFETY: `view.detached_owners` borrows `owners_buf` for `view.detached_count` entries.
    let detached = unsafe { core::slice::from_raw_parts(view.detached_owners, view.detached_count as usize) };
    assert_eq!(detached, &[a]);

    // Frame 3: edit `c` + detach then re-attach `c` across merged ChangeSets -> dirty only, never detached.
    let mut c1 = ChangeSet::default();
    let mut c2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<TestCanvas>(c);
        tx.commit_into(&mut c1);
    }
    {
        let mut tx = store.tx();
        tx.edit::<TestCanvas>(c).rev(99);
        tx.commit_into(&mut c2);
    }
    c1.merge_from(&c2);
    store.publish_table_views(&c1, &mut views, &mut owners_buf);
    let view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("TestCanvas published");
    assert_eq!(view.dirty_count, 1);
    assert_eq!(view.detached_count, 0, "re-attached owner must not appear in detached_owners");
    // SAFETY: `view.dirty_owners` borrows `owners_buf` for `view.dirty_count` entries.
    let dirty = unsafe { core::slice::from_raw_parts(view.dirty_owners, view.dirty_count as usize) };
    assert_eq!(dirty, &[c]);

    // Frame 4: unrelated empty/other-table commit resets dirty_owners and detached_owners to null/0.
    {
        let mut tx = store.tx();
        tx.edit::<TestModifier>(a).flag(7);
        tx.commit_into(&mut changes);
    }
    store.publish_table_views(&changes, &mut views, &mut owners_buf);
    let view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("TestCanvas published");
    assert_eq!(view.dirty_count, 0);
    assert!(view.dirty_owners.is_null());
    assert_eq!(view.detached_count, 0);
    assert!(view.detached_owners.is_null());

    // Frame 5: detach the last remaining row -> empty published table (`row_count == 0`).
    {
        let mut tx = store.tx();
        tx.detach::<TestCanvas>(c);
        tx.commit_into(&mut changes);
    }
    // Follow up with an unrelated frame so detached_owners also resets to 0 on the empty table.
    {
        let mut tx = store.tx();
        tx.edit::<TestModifier>(a).flag(8);
        tx.commit_into(&mut changes);
    }
    store.publish_table_views(&changes, &mut views, &mut owners_buf);
    let view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("empty TestCanvas remains published");
    assert_eq!(view.row_count, 0);
    assert!(view.rows.is_null());
    assert!(view.owners.is_null());
    assert_eq!(view.dirty_count, 0);
    assert!(view.dirty_owners.is_null());
    assert_eq!(view.detached_count, 0);
    assert!(view.detached_owners.is_null());
}

#[test]
fn equal_priority_tie_breaks_by_ascending_table_key_and_custom_order_stays_intact() {
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "m0.test.tie.alpha", storage = "sparse", flags = "publish", priority = 50)]
    struct TieAlpha {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "m0.test.tie.beta", storage = "sparse", flags = "publish", priority = 50)]
    struct TieBeta {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "m0.test.custom.mid", storage = "sparse", flags = "publish", priority = 30)]
    struct CustomMid {
        #[effect(paint)]
        v: u32,
    }

    let expected_winner = if TieAlpha::DESC.key.0 < TieBeta::DESC.key.0 {
        TieAlpha::slot()
    } else {
        TieBeta::slot()
    };

    // Order A: install Alpha first, then Beta.
    let mut store_a = NodeStore::new();
    let mut changes = ChangeSet::default();
    let na = {
        let mut tx = store_a.tx();
        let n = tx.create();
        tx.edit::<TieAlpha>(n).v(1);
        tx.edit::<TieBeta>(n).v(2);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(store_a.primary_slot(na), expected_winner);

    // Order B: install Beta first, then Alpha — tie-break must be identical.
    let mut store_b = NodeStore::new();
    let nb = {
        let mut tx = store_b.tx();
        let n = tx.create();
        tx.edit::<TieBeta>(n).v(2);
        tx.edit::<TieAlpha>(n).v(1);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(store_b.primary_slot(nb), expected_winner);

    // Custom inverted RealizationOrder `[TestText(10), TestImage(50)]` + lazy `CustomMid(30)`:
    // `CustomMid(30)` MUST NOT jump ahead of higher-priority `TestImage(50)` (nor disrupt
    // `TestText(10)` > `TestImage(50)`), whereas higher-priority `TestCanvas(115)` still wins.
    let mut custom = NodeStore::new();
    custom.set_realization_order(RealizationOrder::new().with::<TestText>().with::<TestImage>());
    let (n_text_img, n_img_mid, n_all) = {
        let mut tx = custom.tx();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        tx.edit::<TestText>(a).val(1);
        tx.edit::<TestImage>(a).src(1);
        tx.edit::<TestImage>(b).src(2);
        tx.edit::<CustomMid>(b).v(3);
        tx.edit::<TestText>(c).val(1);
        tx.edit::<TestImage>(c).src(2);
        tx.edit::<CustomMid>(c).v(3);
        tx.edit::<TestCanvas>(c).rev(4);
        tx.commit_into(&mut changes);
        (a, b, c)
    };
    assert_eq!(
        custom.primary_slot(n_text_img),
        TestText::slot(),
        "custom inverted order must keep TestText ahead of TestImage"
    );
    assert_eq!(
        custom.primary_slot(n_img_mid),
        TestImage::slot(),
        "lazy CustomMid(30) must NOT jump ahead of TestImage(50) in a custom RealizationOrder"
    );
    assert_eq!(
        custom.primary_slot(n_all),
        TestCanvas::slot(),
        "higher-priority TestCanvas(115) outranks all lower entries"
    );

    // Custom RealizationOrder with a priority-0 modifier first `[TestModifier(0), TestImage(50)]`:
    // lazy `CustomMid(30)` must NOT jump ahead of `TestModifier(0)` or `TestImage(50)`.
    let mut mod_first = NodeStore::new();
    mod_first.set_realization_order(
        RealizationOrder::new()
            .with::<TestModifier>()
            .with::<TestImage>(),
    );
    let nm = {
        let mut tx = mod_first.tx();
        let n = tx.create();
        tx.edit::<TestModifier>(n).flag(1);
        tx.edit::<CustomMid>(n).v(2);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(
        mod_first.primary_slot(nm),
        TestModifier::slot(),
        "lazy CustomMid(30) must NOT jump ahead of explicit [TestModifier(0), TestImage(50)]"
    );
}

#[test]
fn same_frame_attach_then_detach_on_existing_node_direct_and_nv02_replica() {
    let mut src = NodeStore::new();
    let mut replica = NodeStore::replica();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    let mut rep_changes = ChangeSet::default();
    let mut wire = Vec::new();

    // Frame 1: create live node `n` WITHOUT `TestCanvas` and sibling `keep` WITH `TestCanvas`
    // (so `TestCanvas` is already published on both direct store and replica).
    let (n, keep) = {
        let mut tx = src.tx();
        let n = tx.create();
        let keep = tx.create();
        tx.edit::<TestCanvas>(keep).rev(10);
        tx.set_children(NodeId::ROOT, &[n, keep]);
        tx.commit_into(&mut changes);
        (n, keep)
    };
    enc.encode(&src, &changes, &mut wire);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &wire).expect("frame 1");
        tx.commit_into(&mut rep_changes);
    }

    // Frame 2: attach then immediately detach `TestCanvas` on existing node `n` in the same tx.
    {
        let mut tx = src.tx();
        tx.edit::<TestCanvas>(n).rev(1);
        tx.detach::<TestCanvas>(n);
        tx.commit_into(&mut changes);
    }
    wire.clear();
    enc.encode(&src, &changes, &mut wire);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &wire).expect("frame 2");
        tx.commit_into(&mut rep_changes);
    }

    // Both stores end with `TestCanvas` unattached on `n`, live on `keep`, and zero dirty owners.
    assert!(!src.has::<TestCanvas>(n) && src.has::<TestCanvas>(keep));
    assert!(!replica.has::<TestCanvas>(n) && replica.has::<TestCanvas>(keep));
    let mut views = Vec::new();
    let mut owners = Vec::new();
    src.publish_table_views(&changes, &mut views, &mut owners);
    let src_view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("TestCanvas published on direct store");
    assert_eq!(src_view.row_count, 1);
    assert_eq!(src_view.dirty_count, 0);
    assert!(src_view.dirty_owners.is_null());
    // Direct store emits idempotent teardown signal `[n]`.
    assert_eq!(src_view.detached_count, 1);
    // SAFETY: `src_view.detached_owners` borrows `owners` for `src_view.detached_count` entries.
    let src_detached = unsafe {
        core::slice::from_raw_parts(src_view.detached_owners, src_view.detached_count as usize)
    };
    assert_eq!(src_detached, &[n]);

    // NV02 replica never observed the transient attach, so its Op::Detach is a clean no-op.
    replica.publish_table_views(&rep_changes, &mut views, &mut owners);
    let rep_view = views
        .iter()
        .find(|v| v.slot == TestCanvas::slot().0 as u32)
        .expect("TestCanvas published on replica");
    assert_eq!(rep_view.row_count, 1);
    assert_eq!(rep_view.dirty_count, 0);
    assert!(rep_view.dirty_owners.is_null());
    assert_eq!(rep_view.detached_count, 0);
    assert!(rep_view.detached_owners.is_null());
}
