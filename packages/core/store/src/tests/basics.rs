use super::*;

#[test]
fn derive_emits_exact_layout_and_defaults() {
    let d = Visual::DESC;
    assert_eq!(
        d.words(),
        7,
        "bg, opacity, width, packed(align|wrap), label(2), shadows"
    );
    assert_eq!(d.defaults[1], 1.0f32.to_bits());
    assert_eq!(d.defaults[2], Length::AUTO.0);
    assert_eq!(d.defaults[3], 1 << 2, "wrap=true packed after 2-bit align");
    assert_eq!(d.str_words, 1 << 4);
    assert_eq!(d.resource_words, 1 << 6);
    assert_eq!(
        d.word_effects,
        &[
            effect::PAINT,
            effect::COMPOSITE,
            effect::LAYOUT,
            effect::LAYOUT,
            effect::SEMANTICS,
            effect::SEMANTICS,
            effect::PAINT
        ]
    );
    assert_eq!(
        d.flags & nativeview_abi::table::table_flags::AFFECTS_LAYOUT,
        nativeview_abi::table::table_flags::AFFECTS_LAYOUT
    );
    assert_eq!(Visual::KEY, nativeview_abi::Key64::of("test.visual"));
    assert_eq!(Visual::ALIGN.mask, 0b11);
    assert_eq!(Visual::WRAP.mask, 0b100);
    assert_ne!(Visual::DESC.schema_hash, Text::DESC.schema_hash);
    assert_eq!(Visual::slot(), Visual::slot());
    assert_ne!(Visual::slot(), Text::slot());
}

#[test]
fn writes_track_dirty_words_effects_and_skip_noops() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let n = tx.create();
    tx.append_child(NodeId::ROOT, n);
    tx.edit::<Visual>(n)
        .bg(Rgba::rgb(1, 2, 3))
        .align(Align::End);
    let c = {
        let mut c = ChangeSet::default();
        tx.commit_into(&mut c);
        c
    };
    assert_eq!(c.created, vec![NodeId::ROOT, n]);
    assert_eq!(c.children, vec![NodeId::ROOT]);
    let t = c.table(Visual::slot()).unwrap();
    assert_eq!(t.nodes, vec![n]);
    assert_eq!(t.masks, vec![0b111_1111], "attach reports every word");
    let r = s.row::<Visual>(n);
    assert_eq!(
        (r.bg(), r.opacity(), r.align(), r.wrap()),
        (Rgba::rgb(1, 2, 3), 1.0, Align::End, true)
    );
    assert!(r.width().is_auto());

    // Same values: no change at all.
    let mut tx = s.tx();
    tx.edit::<Visual>(n).bg(Rgba::rgb(1, 2, 3)).opacity(1.0);
    tx.set(n, Visual::ALIGN, Align::End);
    let mut c = ChangeSet::default();
    tx.commit_into(&mut c);
    assert!(c.is_empty(), "{c:?}");

    // Composite-only change.
    let mut tx = s.tx();
    tx.set(n, Visual::OPACITY, 0.5);
    tx.set(n, Visual::WRAP, false);
    tx.commit_into(&mut c);
    let t = c.table(Visual::slot()).unwrap();
    assert_eq!(t.masks, vec![0b1010]);
    assert_eq!(c.touched, vec![n]);
    assert_eq!(c.effects, vec![effect::COMPOSITE | effect::LAYOUT]);
    assert!(c.needs_layout());
    assert_eq!(
        s.row::<Visual>(n).align(),
        Align::End,
        "packed neighbour untouched"
    );
}

#[test]
fn strings_compare_bytes_and_recycle_spans() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let a = tx.create();
    tx.edit::<Text>(a).text("abc");
    commit(&mut s);
    let span = s.row::<Text>(a).text_span();
    assert_eq!(s.row::<Text>(a).text(), "abc");
    assert_eq!(s.text(span), "abc");
    let mut tx = s.tx();
    tx.edit::<Text>(a).text("abd");
    let c = {
        let mut c = ChangeSet::default();
        tx.commit_into(&mut c);
        c
    };
    assert_eq!(
        s.row::<Text>(a).text_span(),
        span,
        "same class rewrites in place"
    );
    assert_eq!(
        c.table(Text::slot()).unwrap().masks,
        vec![0b11],
        "in-place content change is still dirty"
    );
    assert_eq!(s.row::<Text>(a).text(), "abd");
    assert_eq!(s.text(span), "abd");
    let mut tx = s.tx();
    tx.edit::<Text>(a).text("abd");
    let mut c = ChangeSet::default();
    tx.commit_into(&mut c);
    assert!(c.is_empty());
    let mut tx = s.tx();
    tx.remove(a);
    tx.commit_into(&mut c);
    assert_eq!(c.removed, vec![a]);
    assert_eq!(s.stats().text_live, 0);
}

#[test]
fn resources_dedup_refcount_and_ephemeral_in_place() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let a = tx.create();
    let b = tx.create();
    tx.edit::<Visual>(a).shadows(Some(&Shadows(vec![1.0, 2.0])));
    tx.edit::<Visual>(b).shadows(Some(&Shadows(vec![1.0, 2.0])));
    let c = commit_tx(tx);
    let (ra, rb) = (s.row::<Visual>(a).shadows(), s.row::<Visual>(b).shadows());
    assert_eq!(ra, rb, "deduplicated");
    assert_eq!(c.resources_defined, vec![ra]);
    assert_eq!(s.resource::<Shadows>(ra), Some(vec![1.0, 2.0]));

    let mut tx = s.tx();
    tx.edit::<Visual>(a).shadows(None);
    let c = commit_tx(tx);
    assert!(c.resources_released.is_empty(), "b still holds it");
    let mut tx = s.tx();
    tx.remove(b);
    let c = commit_tx(tx);
    assert_eq!(c.resources_released, vec![ra]);
    assert_eq!(s.stats().resources_live, 0);

    let mut tx = s.tx();
    tx.edit::<Visual>(a).shadows_ephemeral(&Shadows(vec![1.0]));
    commit_tx(tx);
    let id = s.row::<Visual>(a).shadows();
    let mut tx = s.tx();
    tx.edit::<Visual>(a).shadows_ephemeral(&Shadows(vec![2.0]));
    let c = commit_tx(tx);
    assert_eq!(s.row::<Visual>(a).shadows(), id, "rewritten in place");
    assert_eq!(c.resources_defined, vec![id]);
    assert_eq!(c.table(Visual::slot()).unwrap().masks, vec![1 << 6]);
    assert_eq!(s.resource::<Shadows>(id), Some(vec![2.0]));
}

#[test]
fn payload_bytes_borrows_canonical_bytes_and_tracks_in_place_rewrites() {
    let bytes = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    let mut s = NodeStore::new();
    assert_eq!(s.resources().payload_bytes(crate::ResourceId::NONE), None);
    assert_eq!(s.resources().payload_bytes(crate::ResourceId(99)), None, "out of range");

    let mut tx = s.tx();
    let a = tx.create();
    tx.edit::<Visual>(a).shadows(Some(&Shadows(vec![1.0, 2.0])));
    commit_tx(tx);
    let interned = s.row::<Visual>(a).shadows();
    let first = s.resources().payload_bytes(interned).unwrap();
    assert_eq!(first, bytes(&[1.0, 2.0]).as_slice());
    assert_eq!(first.as_ptr(), s.resources().payload_bytes(interned).unwrap().as_ptr(), "zero-copy cache");

    let mut tx = s.tx();
    tx.edit::<Visual>(a).shadows_ephemeral(&Shadows(vec![3.0]));
    commit_tx(tx);
    let eph = s.row::<Visual>(a).shadows();
    assert_eq!(s.resources().payload_bytes(eph).unwrap(), bytes(&[3.0]).as_slice(), "lazy ephemeral");
    let mut tx = s.tx();
    tx.edit::<Visual>(a).shadows_ephemeral(&Shadows(vec![4.0, 5.0]));
    commit_tx(tx);
    assert_eq!(s.row::<Visual>(a).shadows(), eph, "rewritten in place");
    assert_eq!(s.resources().payload_bytes(eph).unwrap(), bytes(&[4.0, 5.0]).as_slice(), "cache reset");

    let mut tx = s.tx();
    tx.remove(a);
    commit_tx(tx);
    commit(&mut s);
    assert_eq!(s.resources().payload_bytes(eph), None, "released ids are stale");
    assert_eq!(s.resources().payload_bytes(interned), None);

    let mut replica = NodeStore::replica();
    let id = crate::ResourceId(1);
    assert!(replica.resources.define_at(id, Shadows::KIND, true, &[], &bytes(&[6.0])));
    replica.resources.retain(id);
    assert_eq!(replica.resources().payload_bytes(id).unwrap(), bytes(&[6.0]).as_slice());
}

#[test]
fn replica_keeps_unknown_kinds_as_exact_words() {
    let mut replica = NodeStore::replica();
    let kind = nativeview_abi::Key64::of("test.module_only_kind");
    let id = crate::ResourceId(2);
    let payload = [9u8, 8, 7, 6, 5, 4, 3, 2];
    assert!(replica.resources.define_at(id, kind, false, &[], &payload));
    replica.resources.retain(id);
    assert!(replica.resources.is_defined(id), "unknown kinds satisfy Patch validation");
    assert_eq!(replica.resources().kind(id), Some(kind));
    assert_eq!(replica.resource::<Shadows>(id), None, "no typed view for a foreign kind");
    assert_eq!(replica.resources().payload_bytes(id), Some(&payload[..]));
    // Ephemeral payloads keep their words too.
    assert!(replica.resources.define_at(crate::ResourceId(4), kind, true, &[], &payload));
    replica.resources.retain(crate::ResourceId(4));
    assert_eq!(replica.resources().payload_bytes(crate::ResourceId(4)), Some(&payload[..]));
}


#[test]
fn removal_is_recursive_deferred_and_generational() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let p = tx.create();
    let c1 = tx.create();
    let c2 = tx.create();
    tx.set_children(NodeId::ROOT, &[p]);
    tx.set_children(p, &[c1, c2]);
    tx.edit::<Text>(c2).text("x");
    commit_tx(tx);
    assert_eq!(s.parent(c1), Some(p));

    let mut tx = s.tx();
    tx.remove(p);
    let fresh = tx.create();
    assert_ne!(fresh.index(), p.index(), "no intra-frame index reuse");
    let c = commit_tx(tx);
    let mut removed = c.removed.clone();
    removed.sort();
    assert_eq!(removed, vec![p, c1, c2]);
    assert_eq!(c.children, vec![NodeId::ROOT]);
    assert!(s.children(NodeId::ROOT).is_empty());
    assert!(!s.is_live(p));

    let mut tx = s.tx();
    let reused = tx.create();
    commit_tx(tx);
    assert!(
        reused.index() == p.index() || reused.index() == c1.index() || reused.index() == c2.index()
    );
    assert_ne!(reused.generation(), 0);
    assert!(!s.is_live(p) || reused == p);
    assert_eq!(s.stats().text_live, 0);
    assert_eq!(s.stats().children_live, 0);
}

#[test]
fn create_and_remove_in_one_frame_is_invisible() {
    let mut s = NodeStore::new();
    commit(&mut s);
    let mut tx = s.tx();
    let n = tx.create();
    tx.edit::<Visual>(n).opacity(0.3);
    tx.remove(n);
    let c = commit_tx(tx);
    assert!(c.is_empty(), "{c:?}");
}

#[test]
fn detach_reports_and_children_move_between_parents() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let (a, b, x) = (tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[a, b]);
    tx.append_child(a, x);
    tx.edit::<Text>(x).text("t");
    commit_tx(tx);
    let mut tx = s.tx();
    tx.append_child(b, x);
    tx.detach::<Text>(x);
    let c = commit_tx(tx);
    assert_eq!(s.children(a), &[] as &[NodeId]);
    assert_eq!(s.children(b), &[x]);
    let mut kids = c.children.clone();
    kids.sort();
    assert_eq!(kids, vec![a, b]);
    assert_eq!(c.table(Text::slot()).unwrap().detached, vec![x]);
    assert!(!s.has::<Text>(x));
    assert_eq!(
        s.row::<Text>(x).color(),
        Rgba::BLACK,
        "absent rows read as defaults"
    );
    let mut tx = s.tx();
    tx.insert_child(b, 0, a);
    commit_tx(tx);
    assert_eq!(s.children(b), &[a, x]);
    assert_eq!(s.children(NodeId::ROOT), &[b]);
}

#[test]
fn primary_slot_is_derived_from_realization_order_at_commit() {
    let mut s = NodeStore::new();
    s.set_realization_order(RealizationOrder::new().with::<Text>());
    let mut tx = s.tx();
    let n = tx.create();
    tx.edit::<Visual>(n).opacity(0.5);
    commit_tx(tx);
    assert_eq!(s.primary_slot(n), TableSlot::NONE);
    let mut tx = s.tx();
    tx.edit::<Text>(n).text("hi");
    commit_tx(tx);
    assert_eq!(s.primary_slot(n), Text::slot());
    let mut tx = s.tx();
    tx.detach::<Text>(n);
    commit_tx(tx);
    assert_eq!(s.primary_slot(n), TableSlot::NONE);
}

#[test]
#[should_panic(expected = "RowRef::str_at")]
fn row_ref_str_at_panics_on_non_str_word() {
    let words = [0xDEAD_BEEFu32, 4u32];
    let arena = crate::StrArena::default();
    let row = crate::RowRef::new(&words, &arena, 0);
    let _ = row.str_at(0);
}

#[test]
fn sparse_swap_remove_keeps_rows_consistent() {
    let mut s = NodeStore::new();
    let mut tx = s.tx();
    let ids: Vec<NodeId> = (0..600).map(|_| tx.create()).collect();
    for (i, &n) in ids.iter().enumerate() {
        tx.edit::<Text>(n)
            .text(&format!("n{i}"))
            .color(Rgba(i as u32));
    }
    commit_tx(tx);
    let mut tx = s.tx();
    for &n in ids.iter().step_by(3) {
        tx.detach::<Text>(n);
    }
    commit_tx(tx);
    for (i, &n) in ids.iter().enumerate() {
        if i % 3 == 0 {
            assert!(!s.has::<Text>(n));
        } else {
            let r = s.row::<Text>(n);
            assert_eq!(r.text(), format!("n{i}"));
            assert_eq!(r.color(), Rgba(i as u32));
        }
    }
    let t = s.table_storage(Text::slot()).unwrap();
    assert_eq!(t.row_count, 400);
    assert_eq!(t.owners.len(), 400);
}


#[test]
fn published_row_index_tracks_swap_remove_compaction_and_slot_reuse() {
    let mut s = NodeStore::new();
    let mut live: Vec<NodeId> = Vec::new();
    let mut seed = 0x9E37_79B9_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let (mut views, mut dirty) = (Vec::new(), Vec::new());
    for round in 0..60 {
        let mut tx = s.tx();
        for _ in 0..40 {
            match next() % 5 {
                // Create (reusing freed slots) with a row, or attach a row to a live node.
                0 | 1 => {
                    let n = tx.create();
                    tx.edit::<Badge>(n).color(Rgba(round));
                    live.push(n);
                }
                2 if !live.is_empty() => {
                    let n = live[next() as usize % live.len()];
                    tx.edit::<Badge>(n).color(Rgba(round));
                }
                // Detach a row from the middle (swap-remove moves the last row into its place).
                3 if !live.is_empty() => tx.detach::<Badge>(live[next() as usize % live.len()]),
                // Remove a node (its slot is reused by a later create).
                4 if !live.is_empty() => {
                    let n = live.swap_remove(next() as usize % live.len());
                    tx.remove(n);
                }
                _ => {}
            }
        }
        let changes = commit_tx(tx);
        s.publish_table_views(&changes, &mut views, &mut dirty);
        let v = views
            .iter()
            .find(|v| v.slot == Badge::slot().0 as u32)
            .expect("Badge published");
        assert!(!v.owners.is_null() || v.row_count == 0);
        // SAFETY: `owners` spans `row_count` raw ids of the live store.
        let owners = unsafe { core::slice::from_raw_parts(v.owners, v.row_count as usize) };
        for index in 0..(s.capacity() as u32 + 2 * nativeview_abi::table::NV_ROW_INDEX_PAGE_LEN) {
            let expected = owners
                .iter()
                .position(|&raw| raw.node_index().0 == index)
                .map(|r| r as u32);
            assert_eq!(published_row_of(v, index), expected, "round {round}, node slot {index}");
        }
        for &n in &live {
            assert_eq!(
                published_row_of(v, n.index() as u32).map(|r| owners[r as usize]),
                s.has::<Badge>(n).then_some(n),
                "round {round}: {n:?}"
            );
        }
    }
}

#[test]
fn word_values_are_total() {
    assert_eq!(Align::from_bits(3), Align::Start);
    assert!(<bool as WordValue>::from_bits(3));
}

#[test]
fn prop_word_mask_covers_wide64_wide_opt_and_inherited_explicit_word() {
    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.wide64_table", storage = "sparse")]
    struct Wide64Table {
        #[effect(paint)]
        pub flag: bool,
        #[effect(paint)]
        pub wide_u64: u64,
        #[effect(paint)]
        pub wide_f64: f64,
        #[effect(paint)]
        pub opt_f32: Option<f32>,
    }

    #[allow(dead_code)]
    #[derive(crate::NvTable)]
    #[nv_table(name = "test.inherited_word_mask", storage = "sparse", inherited)]
    struct InheritedMaskTable {
        #[effect(paint)]
        pub count: u32,
        #[effect(paint)]
        pub big: i64,
        #[effect(paint)]
        pub label: Str,
        #[effect(paint)]
        pub shadows: Res<Shadows>,
    }

    // Wide64 occupies two consecutive words: `word` and `word + 1`.
    let u64_w = Wide64Table::WIDE_U64.word();
    assert_eq!(
        Wide64Table::WIDE_U64.word_mask(),
        (1u32 << u64_w) | (1u32 << (u64_w + 1)),
        "Wide64 u64 prop must include both word and word + 1"
    );
    let f64_w = Wide64Table::WIDE_F64.word();
    assert_eq!(
        Wide64Table::WIDE_F64.word_mask(),
        (1u32 << f64_w) | (1u32 << (f64_w + 1)),
        "Wide64 f64 prop must include both word and word + 1"
    );
    // WideOpt occupies `word` (presence bit) and `val_word` (payload).
    assert_eq!(
        Wide64Table::OPT_F32.word_mask(),
        (1u32 << Wide64Table::OPT_F32.word()) | (1u32 << Wide64Table::OPT_F32.val_word()),
    );

    // Every field on an `#[nv_table(inherited)]` table also touches word 0 (`__explicit`).
    assert_eq!(
        InheritedMaskTable::COUNT.word_mask(),
        1u32 | (1u32 << InheritedMaskTable::COUNT.word()),
        "inherited scalar prop must include word 0 (__explicit)"
    );
    let big_w = InheritedMaskTable::BIG.word();
    assert_eq!(
        InheritedMaskTable::BIG.word_mask(),
        1u32 | (1u32 << big_w) | (1u32 << (big_w + 1)),
        "inherited Wide64 prop must include word 0, word, and word + 1"
    );
    let str_w = InheritedMaskTable::LABEL.word();
    assert_eq!(
        InheritedMaskTable::LABEL.word_mask(),
        1u32 | (1u32 << str_w) | (1u32 << (str_w + 1)),
        "inherited StrProp must include word 0, word, and word + 1"
    );
    assert_eq!(
        InheritedMaskTable::SHADOWS.word_mask(),
        1u32 | (1u32 << InheritedMaskTable::SHADOWS.word()),
        "inherited ResProp must include word 0 and resource word"
    );
}

#[test]
fn a_transaction_knows_what_no_commit_has_shown() {
    let mut s = NodeStore::new();
    let mut c = ChangeSet::default();
    let mut tx = s.tx();
    let (n, other) = (tx.create(), tx.create());
    tx.append_child(NodeId::ROOT, n);
    tx.append_child(NodeId::ROOT, other);
    assert!(!tx.is_uncommitted(n, Visual::OPACITY), "there is no row");
    tx.edit::<Visual>(n).opacity(0.5);
    tx.edit::<Visual>(other).opacity(0.5);
    assert!(tx.is_uncommitted(n, Visual::OPACITY));
    assert!(tx.is_uncommitted(n, Visual::BG), "nobody has seen the row");
    assert!(!tx.is_uncommitted(n, Text::COLOR), "another table");
    tx.commit_into(&mut c);

    let mut tx = s.tx();
    assert!(!tx.is_uncommitted(n, Visual::OPACITY), "the commit has shown it");
    tx.edit::<Visual>(n).opacity(0.5);
    assert!(!tx.is_uncommitted(n, Visual::OPACITY), "the same value again is no write");
    tx.edit::<Visual>(n).opacity(0.25);
    assert!(tx.is_uncommitted(n, Visual::OPACITY));
    assert!(!tx.is_uncommitted(n, Visual::BG), "only the column that was written");
    assert!(!tx.is_uncommitted(other, Visual::OPACITY), "only the node that was written");
    tx.edit::<Visual>(n).align(Align::End);
    assert!(tx.is_uncommitted(n, Visual::ALIGN));
    tx.commit_into(&mut c);
    assert!(!s.tx().is_uncommitted(n, Visual::ALIGN));

    let mut tx = s.tx();
    tx.edit::<Visual>(n).opacity(1.0);
    tx.remove(n);
    assert!(!tx.is_uncommitted(n, Visual::OPACITY), "the node is gone");
}
