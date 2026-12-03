//! Slice M0 contract tests:
//! - Declarative `realization_priority: u8` on `TableDesc` and `NVE2` v3 `Op::DeclareTables`
//! - Dynamic `cdylib` slots (`96..127`) driving `NveNodeRow::primary_slot` automatically
//! - Swap-remove NOT polluting `NveTableView::dirty_owners`
//! - `NveTableView::detached_owners` firing on table detach from live nodes (and cancelling cleanly
//!   on node removal or detach + re-attach)

use nve_abi::table::{table_flags, Storage};
use nve_abi::Key64;
use nve_store::wire::{Op, WireDecoder, WireEncoder, WireError, MAGIC, VERSION};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable, RealizationOrder, TableSlot};

#[allow(dead_code)]
#[derive(NveTable)]
#[nve_table(name = "m0.test.modifier", storage = "sparse", flags = "publish")]
struct TestModifier {
    #[effect(paint)]
    flag: u32,
}

#[allow(dead_code)]
#[derive(NveTable)]
#[nve_table(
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
#[derive(NveTable)]
#[nve_table(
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
#[derive(NveTable)]
#[nve_table(
    name = "m0.test.canvas",
    storage = "sparse",
    flags = "publish",
    priority = 115
)]
struct TestCanvas {
    #[effect(paint)]
    rev: u32,
}

fn build_nve2_frame(frame: u64, ops: &[(u8, u8, u32, &[u8])]) -> Vec<u8> {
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
    let key = Key64::of(name);
    let schema_hash = Key64::of(&format!("{name}.schema")).0;
    let mut b = Vec::new();
    b.extend_from_slice(&key.lo().to_le_bytes());
    b.extend_from_slice(&key.hi().to_le_bytes());
    b.extend_from_slice(&(schema_hash as u32).to_le_bytes());
    b.extend_from_slice(&((schema_hash >> 32) as u32).to_le_bytes());
    let packed = (wire_slot as u32)
        | ((Storage::Sparse as u32) << 8)
        | ((table_flags::PUBLISH_TO_SCENE as u32) << 16)
        | (1u32 << 24);
    b.extend_from_slice(&packed.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // str_words
    b.extend_from_slice(&0u32.to_le_bytes()); // resource_words
    b.extend_from_slice(&priority_word.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // default[0]
    b.extend_from_slice(&[nve_abi::table::effect::PAINT, 0, 0, 0]);
    b.extend_from_slice(&(name.len() as u32).to_le_bytes());
    b.extend_from_slice(name.as_bytes());
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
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
    let f2 = build_nve2_frame(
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
    let f3 = build_nve2_frame(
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
    let f4 = build_nve2_frame(4, &[(Op::Detach as u8, 80, 1, &detach_body)]);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &f4).expect("detach dynamic table");
        tx.commit_into(&mut changes);
    }
    assert_eq!(replica.primary_slot(n2), TestImage::slot());

    // 3. NVE2 v3 rejects priority > 255 and rejects re-declaring an existing table with wrong priority.
    let bad_prio_key = Key64::of("cdylib.m0.bad_prio").0;
    let bad_prio_decl = build_dynamic_decl(82, "cdylib.m0.bad_prio", 256);
    let f_bad = build_nve2_frame(5, &[(Op::DeclareTables as u8, 0, 1, &bad_prio_decl)]);
    {
        let mut tx = replica.tx();
        assert_eq!(
            dec.apply(&mut tx, &f_bad),
            Err(WireError::SchemaMismatch { key: bad_prio_key })
        );
    }
    let wrong_prio_key = Key64::of("cdylib.m0.video").0;
    let wrong_prio_decl = build_dynamic_decl(83, "cdylib.m0.video", 99);
    let f_wrong = build_nve2_frame(5, &[(Op::DeclareTables as u8, 0, 1, &wrong_prio_decl)]);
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
}
