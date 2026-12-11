use super::*;

#[test]
fn publish_table_views_and_surface_event_tracker_roundtrip() {
    #[repr(u8)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq, crate::EventEnum)]
    enum WidgetEvent {
        Press = 0,
        Hover = 1,
        Focus = 2,
    }

    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.widget_events", storage = "sparse", flags = "publish", events = WidgetEvent)]
    struct WidgetEvents {
        #[effect(semantics)]
        disabled: bool,
    }

    assert_eq!(WidgetEvents::DESC.events_word, 0);
    assert_ne!(WidgetEvents::DESC.flags & nativeview_abi::table::table_flags::HAS_EVENTS, 0);
    assert_eq!(WidgetEvents::DESC.defaults[0], 0);

    let mut store = NodeStore::new();
    let mut tracker = crate::SurfaceEventTracker::new();
    tracker.track::<WidgetEvents>();
    let mut transitions = Vec::new();

    let (n1, n2) = {
        let mut tx = store.tx();
        let n1 = tx.create();
        let n2 = tx.create();
        tx.set_children(NodeId::ROOT, &[n1, n2]);
        tx.edit::<Visual>(n1).opacity(0.4).bg(Rgba::rgb(1, 2, 3));
        tx.edit::<WidgetEvents>(n1)
            .listen(WidgetEvent::Press)
            .listen(WidgetEvent::Hover);
        tx.edit::<WidgetEvents>(n2).listen(WidgetEvent::Press);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut views = Vec::new();
        let mut dirty = Vec::new();
        store.publish_table_views(&changes, &mut views, &mut dirty);
        let view = views
            .iter()
            .find(|v| v.key_lo == Visual::KEY.lo() && v.key_hi == Visual::KEY.hi())
            .expect("published Visual NvTableView");
        assert_eq!(view.words as usize, Visual::DESC.words());
        assert!(view.row_count as usize > n1.index());
        assert_eq!(view.dirty_count, 1);

        tracker.sync(&store, &changes, |slot, ev, on| {
            transitions.push((slot, ev, on));
        });
        (n1, n2)
    };

    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Press), 2);
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Hover), 1);
    assert_eq!(
        tracker.listeners_of::<WidgetEvents>(n1),
        WidgetEvent::Press | WidgetEvent::Hover
    );
    assert_eq!(
        store.row::<WidgetEvents>(n1).listeners(),
        WidgetEvent::Press | WidgetEvent::Hover
    );
    assert_eq!(
        transitions,
        vec![
            (WidgetEvents::slot(), WidgetEvent::Press.event_id(), true),
            (WidgetEvents::slot(), WidgetEvent::Hover.event_id(), true),
        ]
    );

    // Unlisten Hover on n1 (1 -> 0) and detach WidgetEvents on n2 (Press 2 -> 1).
    transitions.clear();
    {
        let mut tx = store.tx();
        tx.edit::<WidgetEvents>(n1).unlisten(WidgetEvent::Hover);
        tx.detach::<WidgetEvents>(n2);
        let changes = commit_tx(tx);
        tracker.sync(&store, &changes, |slot, ev, on| {
            transitions.push((slot, ev, on));
        });
    }
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Press), 1);
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Hover), 0);
    assert_eq!(
        transitions,
        vec![(WidgetEvents::slot(), WidgetEvent::Hover.event_id(), false)]
    );

    // Removing n1 drops Press from 1 -> 0.
    transitions.clear();
    {
        let mut tx = store.tx();
        tx.remove(n1);
        let changes = commit_tx(tx);
        tracker.sync(&store, &changes, |slot, ev, on| {
            transitions.push((slot, ev, on));
        });
    }
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Press), 0);
    assert_eq!(
        transitions,
        vec![(WidgetEvents::slot(), WidgetEvent::Press.event_id(), false)]
    );

    // Slot reuse: after `n1` is removed and recycled, a new node `n3` reusing `n1.index()` with
    // bumped generation must start with 0 listeners and track exact 0->1 / 1->0 transitions.
    transitions.clear();
    let n3 = {
        let mut tx = store.tx();
        let n3 = tx.create();
        tx.set_children(NodeId::ROOT, &[n2, n3]);
        tx.edit::<WidgetEvents>(n3).listen(WidgetEvent::Press);
        let changes = commit_tx(tx);
        tracker.sync(&store, &changes, |slot, ev, on| {
            transitions.push((slot, ev, on));
        });
        n3
    };
    assert_eq!(n3.index(), n1.index(), "slot index recycled");
    assert_ne!(n3, n1, "generation bumped on slot reuse");
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Press), 1);
    assert_eq!(
        transitions,
        vec![(WidgetEvents::slot(), WidgetEvent::Press.event_id(), true)]
    );
    transitions.clear();
    {
        let mut tx = store.tx();
        tx.remove(n3);
        let changes = commit_tx(tx);
        tracker.sync(&store, &changes, |slot, ev, on| {
            transitions.push((slot, ev, on));
        });
    }
    assert_eq!(tracker.active_count_of::<WidgetEvents>(WidgetEvent::Press), 0);
    assert_eq!(
        transitions,
        vec![(WidgetEvents::slot(), WidgetEvent::Press.event_id(), false)]
    );

    // Uniform 64 B NvEvent batch + wire roundtrip.
    let mut batch = crate::EventBatchBuf::new();
    batch.push_event(nativeview_abi::TableEventInput { table: WidgetEvents::KEY, surface: nativeview_abi::SurfaceId::new(7, 0), node: n2, timestamp: crate::TimestampUs(1234), flags: crate::EventFlags::EMPTY, payload: [10.0f32.to_bits(), 20.0f32.to_bits(), 0, 0, 0, 0] }, WidgetEvent::Press, b"ok");
    let validated = batch.as_validated();
    assert_eq!(validated.len(), 1);
    let ev = validated.get(0).unwrap();
    assert_eq!(ev.table(), WidgetEvents::KEY);
    assert_eq!(ev.event(), WidgetEvent::Press.event_id());
    assert_eq!(ev.bytes(), b"ok");

    let wire = batch.to_wire_bytes();
    let decoded = crate::EventBatchBuf::decode_wire(&wire).unwrap();
    assert_eq!(decoded.events(), batch.events());
    assert_eq!(decoded.bytes(), batch.bytes());
}

#[test]
fn replica_define_at_preserves_in_free_and_dedups_pending_free() {
    let mut store = NodeStore::replica();
    let encoded = Shadows(vec![1.0, 2.0]).to_le_bytes();

    // Repeatedly defining + reclaiming the same unreferenced resource id across many frames must
    // preserve `RES_IN_FREE` and never grow `free` unboundedly.
    for _ in 0..20 {
        assert!(store
            .resources
            .define_at(crate::ResourceId(1), Shadows::KIND, false, &[], &encoded));
        // Duplicate define_at in the same frame must not push a duplicate into `pending_free`.
        assert!(store
            .resources
            .define_at(crate::ResourceId(1), Shadows::KIND, false, &[], &encoded));
        assert_eq!(
            store.resources.pending_free_len(),
            1,
            "duplicate define_at in same frame must not duplicate pending_free"
        );
        store.resources.end_frame();
        assert_eq!(store.stats().resources_live, 0);
        assert_eq!(store.resources.words_live(), 0);
        assert!(
            store.resources.free_len() <= 1,
            "free list must not grow on repeated replica recycle: len={}",
            store.resources.free_len()
        );
    }
}

#[test]
fn replica_mirrors_unknown_resource_kinds_as_exact_words() {
    let mut store = NodeStore::replica();
    let kind = nativeview_abi::Key64::of("nv.res.test_unlinked_module_kind");
    let bytes = [7u8, 0, 1, 2, 3, 4, 5, 6];
    for (id, ephemeral) in [(1, false), (2, true)] {
        let rid = crate::ResourceId(id);
        assert!(store.resources.define_at(rid, kind, ephemeral, &[], &bytes), "unknown kind is kept, not rejected");
        store.resources.retain(rid);
        assert_eq!(store.resources.kind(rid), Some(kind));
        assert!(store.resources.is_defined(rid));
        assert_eq!(store.resource::<Shadows>(rid), None, "foreign kind never views as another type");
        assert_eq!(store.resources.payload_bytes(rid), Some(&bytes[..]), "exact words kept");
    }
    assert!(!store.resources.define_at(crate::ResourceId(0), kind, false, &[], &bytes), "id 0 stays reserved");
    assert!(!store.resources.define_at(crate::ResourceId(3), kind, false, &[], &bytes[..5]), "payload must be whole words");

    // Live (`refs > 0`) in-place kind mutation MUST be rejected without altering kind or payload.
    let enc = Shadows(vec![4.0]).to_le_bytes();
    assert!(
        !store.resources.define_at(crate::ResourceId(1), Shadows::KIND, false, &[], &enc),
        "live refs > 0 resource must reject in-place kind mutation"
    );
    assert_eq!(store.resources.kind(crate::ResourceId(1)), Some(kind));
    assert_eq!(store.resources.payload_bytes(crate::ResourceId(1)), Some(&bytes[..]));

    // After releasing and completing the frame (`end_frame`), slot 1 is recycled (gen bumped to 1)
    // and can cleanly be redefined with a different kind.
    store.resources.release(crate::ResourceId(1));
    store.resources.end_frame();
    let reused = crate::ResourceId::new(1, 1);
    assert!(store.resources.define_at(reused, Shadows::KIND, false, &[], &enc));
    assert_eq!(store.resource::<Shadows>(reused), Some(vec![4.0]));
}

#[test]
fn wire_define_resources_rejects_live_in_place_kind_mutation() {
    use crate::wire::{Op, WireDecoder, WireError, MAGIC, VERSION};

    let mut replica = NodeStore::replica();
    let rid = crate::ResourceId::new(1, 0);
    let orig_enc = Shadows(vec![3.5]).to_le_bytes();
    assert!(replica
        .resources
        .define_at(rid, Shadows::KIND, false, &[], &orig_enc));
    replica.resources.retain(rid);
    assert_eq!(replica.resource::<Shadows>(rid), Some(vec![3.5]));

    // Craft an NV02 wire frame attempting to overwrite live slot 1 with a different resource kind.
    let foreign_kind = nativeview_abi::Key64::of("nv.res.test_mutated_kind");
    let mut body = Vec::new();
    body.extend_from_slice(&rid.0.to_le_bytes());
    body.extend_from_slice(&foreign_kind.lo().to_le_bytes());
    body.extend_from_slice(&foreign_kind.hi().to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes()); // flags
    body.extend_from_slice(&0u32.to_le_bytes()); // child_count
    body.extend_from_slice(&4u32.to_le_bytes()); // byte_len
    body.extend_from_slice(&99u32.to_le_bytes()); // payload

    let mut frame = Vec::new();
    frame.extend_from_slice(&MAGIC.to_le_bytes());
    frame.extend_from_slice(&(VERSION as u32).to_le_bytes());
    frame.extend_from_slice(&1u64.to_le_bytes());
    frame.extend_from_slice(&1u32.to_le_bytes());
    frame.extend_from_slice(&((6 + 2 + body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&((Op::DefineResources as u32) | (1u32 << 16)).to_le_bytes());
    frame.extend_from_slice(&((body.len() / 4) as u32).to_le_bytes());
    frame.extend_from_slice(&body);

    let mut dec = WireDecoder::default();
    {
        let mut tx = replica.tx();
        assert_eq!(
            dec.apply(&mut tx, &frame),
            Err(WireError::Resource {
                id: rid.0,
                kind: foreign_kind.0,
            })
        );
    }

    // Original kind and payload remain intact.
    assert_eq!(replica.resources.kind(rid), Some(Shadows::KIND));
    assert_eq!(replica.resource::<Shadows>(rid), Some(vec![3.5]));
}

#[test]
fn replica_define_at_retain_not_clobbered_by_intern() {
    let mut store = NodeStore::replica();
    let enc_a = Shadows(vec![1.0, 2.0]).to_le_bytes();

    // Frame 1: define unreferenced id=1 -> end_frame moves it onto `free` with `RES_IN_FREE`.
    assert!(store
        .resources
        .define_at(crate::ResourceId(1), Shadows::KIND, false, &[], &enc_a));
    store.resources.end_frame();

    // Frame 2: wire redefines id=1 AND retains it (still carries `RES_IN_FREE` until popped).
    assert!(store
        .resources
        .define_at(crate::ResourceId(1), Shadows::KIND, false, &[], &enc_a));
    store.resources.retain(crate::ResourceId(1));
    store.resources.end_frame();
    assert_eq!(store.resource::<Shadows>(crate::ResourceId(1)), Some(vec![1.0, 2.0]));

    // Local `intern` pops id=1 from `free`, must see it is live and skip it instead of clobbering!
    let local_id = store.resources.intern(&Shadows(vec![9.0, 8.0]));
    assert_ne!(local_id, crate::ResourceId(1), "live replica resource slot must not be clobbered");
    assert_eq!(store.resource::<Shadows>(crate::ResourceId(1)), Some(vec![1.0, 2.0]));
    assert_eq!(store.resource::<Shadows>(local_id), Some(vec![9.0, 8.0]));
}

#[test]
fn install_dynamic_table_rejects_static_slot_and_schema_mismatch() {
    use crate::table::{MAX_STATIC_TABLE_SLOTS, OwnedTableDesc};
    use nativeview_abi::table::{Storage, table_flags};
    use std::sync::Arc;

    let mut store = NodeStore::new();
    let make_desc = |schema_hash: u64| {
        Arc::new(OwnedTableDesc {
            key: nativeview_hash::Key64(0xDEAD_BEEF_0000_0001),
            name: "dyn.check".into(),
            schema_hash,
            storage: Storage::Sparse,
            flags: table_flags::HOST_SLOT,
            realization_priority: 0,
            defaults: vec![0u32].into_boxed_slice(),
            word_effects: vec![1u8].into_boxed_slice(),
            str_words: 0,
            resource_words: 0,
        })
    };

    // Static partition slot (< MAX_STATIC_TABLE_SLOTS) must be rejected.
    assert!(
        !store.install_dynamic_table(TableSlot((MAX_STATIC_TABLE_SLOTS - 1) as u8), make_desc(1))
    );
    // Dynamic partition slot succeeds on first install and on exact match, rejects schema mismatch.
    let dyn_slot = TableSlot(MAX_STATIC_TABLE_SLOTS as u8);
    assert!(store.install_dynamic_table(dyn_slot, make_desc(1)));
    assert!(store.install_dynamic_table(dyn_slot, make_desc(1)));
    assert!(!store.install_dynamic_table(dyn_slot, make_desc(2)));
}

#[test]
fn intern_distinct_rust_types_with_same_kind_do_not_alias() {
    #[derive(Debug, PartialEq)]
    struct CollideA(u32);
    #[derive(Debug, PartialEq)]
    struct CollideB(u32);
    const SHARED_KIND: nativeview_hash::Key64 = nativeview_hash::Key64(nativeview_hash::const_id("test.collide.kind"));
    impl FlatResource for CollideA {
        const KIND: nativeview_hash::Key64 = SHARED_KIND;
        type View<'a> = u32;
        fn write_words(&self, out: &mut Vec<u32>) -> bool { out.push(self.0); true }
        fn validate(w: &[u32]) -> bool { w.len() == 1 }
        fn view(w: crate::ValidatedWords<'_, Self>) -> u32 { w[0] }
    }
    impl FlatResource for CollideB {
        const KIND: nativeview_hash::Key64 = SHARED_KIND;
        type View<'a> = u32;
        fn write_words(&self, out: &mut Vec<u32>) -> bool { out.push(self.0); true }
        fn validate(w: &[u32]) -> bool { w.len() == 1 }
        fn view(w: crate::ValidatedWords<'_, Self>) -> u32 { w[0] }
    }

    let mut store = NodeStore::new();
    let id_a = store.resources.intern(&CollideA(42));
    // Identical words + identical KIND, different Rust type -> must NOT alias and must keep type isolation.
    let id_b = store.resources.intern(&CollideB(42));
    assert_ne!(id_a, id_b);
    assert_eq!(store.resource::<CollideA>(id_a), Some(42));
    assert_eq!(store.resource::<CollideB>(id_a), None);
    assert_eq!(store.resource::<CollideB>(id_b), Some(42));
    assert_eq!(store.resource::<CollideA>(id_b), None);
}

#[test]
fn define_at_retain_redefine_release_same_frame_does_not_duplicate_pending_free() {
    let mut store = NodeStore::replica();
    let enc_a = Shadows(vec![1.0, 2.0]).to_le_bytes();
    let enc_b = Shadows(vec![3.0, 4.0]).to_le_bytes();

    let id = crate::ResourceId(1);
    // Same-frame define_at -> retain -> define_at -> release must preserve RES_PENDING_FREE.
    assert!(store
        .resources
        .define_at(id, Shadows::KIND, false, &[], &enc_a));
    assert_eq!(store.resources.pending_free_len(), 1);
    store.resources.retain(id);
    assert!(store
        .resources
        .define_at(id, Shadows::KIND, false, &[], &enc_b));
    store.resources.release(id);
    assert_eq!(
        store.resources.pending_free_len(),
        1,
        "redefine while retained must preserve RES_PENDING_FREE so release does not double-push"
    );

    store.resources.end_frame();
    assert_eq!(store.resources.pending_free_len(), 0);
    assert_eq!(store.stats().resources_live, 0);
    assert_eq!(store.resources.words_live(), 0);
    assert_eq!(
        store.resources.free_len(),
        1,
        "reclaimed slot must push exactly one free-list entry"
    );
    assert_eq!(store.resource::<Shadows>(id), None);
}

#[test]
fn tables_schema_hash_is_order_and_duplicate_invariant_and_detects_schema_diff() {
    let h_ab = crate::tables_schema_hash(&[&Visual::DESC, &Text::DESC]);
    let h_ba = crate::tables_schema_hash(&[&Text::DESC, &Visual::DESC]);
    let h_dup = crate::tables_schema_hash(&[&Visual::DESC, &Text::DESC, &Visual::DESC]);
    let h_a = crate::tables_schema_hash(&[&Visual::DESC]);
    assert_eq!(h_ab, h_ba);
    assert_eq!(h_ab, h_dup);
    assert_ne!(h_ab, h_a);

    // Same TableKey with a conflicting schema_hash must NOT be deduplicated away.
    static CONFLICT_DESC: nativeview_abi::table::TableDesc = nativeview_abi::table::TableDesc {
        schema_hash: Visual::DESC.schema_hash ^ 1,
        ..Visual::DESC
    };
    let h_conflict = crate::tables_schema_hash(&[&Visual::DESC, &CONFLICT_DESC]);
    assert_ne!(h_conflict, h_a);
}

#[test]
fn sparse_column_reserve_bulk_does_not_double_on_repeated_patches() {
    use crate::wire::{WireDecoder, WireEncoder};

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut replica = NodeStore::replica();

    let mut ids = Vec::new();
    {
        let mut tx = src.tx();
        for _ in 0..64 {
            let n = tx.create();
            tx.edit::<Text>(n).color(Rgba(1));
            ids.push(n);
        }
        tx.commit_into(&mut changes);
    }
    let mut buf = Vec::new();
    enc.encode(&src, &changes, &mut buf);
    {
        let mut tx = replica.tx();
        dec.apply(&mut tx, &buf).expect("apply frame 1");
        tx.commit_into(&mut changes);
    }
    let slot = Text::slot();
    let cap_after_f1 = replica.columns[slot.0 as usize]
        .as_ref()
        .expect("sparse Text column")
        .owners
        .capacity();

    // 10 repeated full-table sparse patches must NOT double owners/rows capacity.
    for round in 2..=11u32 {
        {
            let mut tx = src.tx();
            for &id in &ids {
                tx.edit::<Text>(id).color(Rgba(round));
            }
            tx.commit_into(&mut changes);
        }
        buf.clear();
        enc.encode(&src, &changes, &mut buf);
        let mut tx = replica.tx();
        dec.apply(&mut tx, &buf).expect("apply delta patch");
        tx.commit_into(&mut changes);
    }
    let cap_after_deltas = replica.columns[slot.0 as usize]
        .as_ref()
        .expect("sparse Text column")
        .owners
        .capacity();
    assert_eq!(
        cap_after_deltas, cap_after_f1,
        "repeated sparse patches must not double owners capacity"
    );
}

#[test]
fn wire_replica_live_non_ephemeral_resource_redefinition_bumps_epoch() {
    let mut store = NodeStore::replica();
    let mut changes = ChangeSet::default();
    let id = crate::ResourceId(1);
    let enc_a = Shadows(vec![1.0, 2.0]).to_le_bytes();
    let enc_b = Shadows(vec![9.0, 10.0]).to_le_bytes();

    // Frame 1: define non-ephemeral resource while unreferenced (`prev_refs == 0`), then retain
    // it so it stays live across the frame boundary.
    assert!(store
        .resources
        .define_at(id, Shadows::KIND, false, &[], &enc_a));
    store.resources.retain(id);
    store.tx().commit_into(&mut changes);
    let ep_after_initial = store.ephemeral_resource_epoch();
    assert_eq!(
        ep_after_initial, 0,
        "initial non-ephemeral define (prev_refs == 0) must not bump ephemeral_resource_epoch"
    );

    // Frame 2: empty commit leaves epoch unchanged.
    store.tx().commit_into(&mut changes);
    assert_eq!(store.ephemeral_resource_epoch(), ep_after_initial);

    // Frame 3: redefine the live non-ephemeral resource in place (`prev_refs > 0`) without
    // modifying any table word; commit MUST bump `ephemeral_resource_epoch`.
    assert!(store
        .resources
        .define_at(id, Shadows::KIND, false, &[], &enc_b));
    store.tx().commit_into(&mut changes);
    let ep_after_redefine = store.ephemeral_resource_epoch();
    assert!(
        ep_after_redefine > ep_after_initial,
        "in-place redefinition of a live non-ephemeral resource must bump ephemeral_resource_epoch"
    );
    assert_eq!(store.resource::<Shadows>(id), Some(vec![9.0, 10.0]));

    // Frame 4: subsequent empty commit must not keep bumping the epoch (flag was drained).
    store.tx().commit_into(&mut changes);
    assert_eq!(store.ephemeral_resource_epoch(), ep_after_redefine);
}

