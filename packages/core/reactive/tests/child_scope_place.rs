//! TDD tests for callsite-derived unkeyed child scope places (`create_child_scope` &
//! `ChildPlace`) across Tier-2 hot-reload rebuilds, including `PlaceRemap` line/column shifts,
//! `Replaced` hunks, `ChildPlace` branch-sharing, and inline/overflow `CallsiteOrdinals`.

use nativeview_abi::codec::NvEncode;
use nativeview_reactive::{
    attach_place_remap, create_child_scope, dispose_scope, dump_scope_subtree, in_scope,
    with_scope_snapshot, ChildPlace, FilePlaceRemap, FlushMode, PlaceHunk, PlaceRemap,
    ReactiveRuntime, ScopeId, Signal, SlabConflictPolicy,
};

#[inline(never)]
fn nested_inner_signal(default: i32) -> Signal<i32> {
    Signal::new(default)
}

#[inline(never)]
fn scope_a(parent: ScopeId) -> Signal<i32> {
    let s = create_child_scope(parent).expect("child scope");
    in_scope(s, || Signal::new(1i32))
}

#[inline(never)]
fn scope_b(parent: ScopeId) -> Signal<i32> {
    let s = create_child_scope(parent).expect("child scope");
    in_scope(s, || Signal::new(2i32))
}

#[inline(never)]
fn scope_c(parent: ScopeId) -> Signal<i32> {
    let s = create_child_scope(parent).expect("child scope");
    in_scope(s, || Signal::new(3i32))
}

#[inline(never)]
fn scope_fresh(parent: ScopeId) -> Signal<i32> {
    let s = create_child_scope(parent).expect("child scope");
    in_scope(s, || Signal::new(99i32))
}

#[inline(never)]
fn scope_loop_item(parent: ScopeId) -> Signal<i32> {
    let s = create_child_scope(parent).expect("child scope");
    in_scope(s, || Signal::new(0i32))
}

#[inline(never)]
fn gen1_child_scope(parent: ScopeId) -> (ScopeId, u32, u32) {
    let l = line!() + 1;
    let s = create_child_scope(parent).expect("child scope");
    (s, l, 13)
}

#[inline(never)]
fn gen1_child_place(parent: ScopeId) -> (ChildPlace, u32, u32) {
    let l = line!() + 1;
    let p = ChildPlace::reserve(parent);
    (p, l, 13)
}

#[inline(never)]
fn gen1_deleted_scope(parent: ScopeId) -> (ScopeId, u32, u32) {
    let l = line!() + 1;
    let s = create_child_scope(parent).expect("child scope");
    (s, l, 13)
}

// Simulated +12 lines inserted between gen1 and gen2.
//
//
//
//
//
//
//
//
//
//
//

#[inline(never)]
fn gen2_child_scope_shifted(parent: ScopeId) -> (ScopeId, u32, u32) {
    let l = line!() + 1;
    let s = create_child_scope(parent).expect("child scope");
    (s, l, 13)
}

#[inline(never)]
fn gen2_child_place_shifted_line_and_col(parent: ScopeId) -> (ChildPlace, u32, u32) {
    let l = line!() + 1;
    let p =         ChildPlace::reserve(parent);
    (p, l, 21)
}

#[inline(never)]
fn gen2_replaced_scope(parent: ScopeId) -> (ScopeId, u32, u32) {
    let l = line!() + 1;
    let s = create_child_scope(parent).expect("child scope");
    (s, l, 13)
}

#[test]
fn inserting_deleting_or_reordering_unkeyed_child_scopes_preserves_surviving_siblings() {
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let a = scope_a(ScopeId::ROOT);
        let b = scope_b(ScopeId::ROOT);
        let c = scope_c(ScopeId::ROOT);
        let l0 = scope_loop_item(ScopeId::ROOT);
        let l1 = scope_loop_item(ScopeId::ROOT);
        let l2 = scope_loop_item(ScopeId::ROOT);
        a.set(10);
        b.set(20);
        c.set(30);
        l0.set(100);
        l1.set(200);
        l2.set(300);
        rt1.dump_all_state()
    });

    // 1. Insert a brand-new unkeyed child scope BEFORE A, B, C, and the loop.
    let rt_insert = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_insert.load_state_snapshot(&snap).unwrap();
    rt_insert.run(|| {
        let fresh = scope_fresh(ScopeId::ROOT);
        let a = scope_a(ScopeId::ROOT);
        let b = scope_b(ScopeId::ROOT);
        let c = scope_c(ScopeId::ROOT);
        let l0 = scope_loop_item(ScopeId::ROOT);
        let l1 = scope_loop_item(ScopeId::ROOT);
        let l2 = scope_loop_item(ScopeId::ROOT);
        assert_eq!(fresh.get(), 99);
        assert_eq!((a.get(), b.get(), c.get()), (10, 20, 30));
        assert_eq!((l0.get(), l1.get(), l2.get()), (100, 200, 300));
    });

    // 2. Delete A -> B, C, and loop keep their exact values.
    let rt_delete = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_delete.load_state_snapshot(&snap).unwrap();
    rt_delete.run(|| {
        let b = scope_b(ScopeId::ROOT);
        let c = scope_c(ScopeId::ROOT);
        let l0 = scope_loop_item(ScopeId::ROOT);
        let l1 = scope_loop_item(ScopeId::ROOT);
        assert_eq!((b.get(), c.get()), (20, 30));
        assert_eq!((l0.get(), l1.get()), (100, 200));
    });

    // 3. Reorder C, B, A -> every surviving sibling keeps its own path_hash and state.
    let rt_reorder = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_reorder.load_state_snapshot(&snap).unwrap();
    rt_reorder.run(|| {
        let c = scope_c(ScopeId::ROOT);
        let b = scope_b(ScopeId::ROOT);
        let a = scope_a(ScopeId::ROOT);
        assert_eq!((a.get(), b.get(), c.get()), (10, 20, 30));
    });
}

#[test]
fn child_place_shares_branch_path_hash_across_sibling_insert_delete_and_reorder() {
    #[inline(never)]
    fn mount_branch_place(parent: ScopeId) -> ChildPlace {
        ChildPlace::reserve(parent)
    }

    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let a = scope_a(ScopeId::ROOT);
        a.set(11);
        let place = mount_branch_place(ScopeId::ROOT);

        // First branch mounted, then disposed; second branch reuses the exact same ChildPlace.
        let b1 = place.create_scope().unwrap();
        in_scope(b1, || {
            let _ = Signal::new(0i32);
        });
        dispose_scope(b1);

        let b2 = place.create_scope().unwrap();
        let kept = in_scope(b2, || nested_inner_signal(0));
        kept.set(42);
        rt1.dump_all_state()
    });

    // Rebuild with `scope_fresh` inserted before and `scope_a` deleted: the ChildPlace mounts
    // the second branch directly as its first branch and still finds `42`.
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snap).unwrap();
    rt2.run(|| {
        let fresh = scope_fresh(ScopeId::ROOT);
        assert_eq!(fresh.get(), 99);
        let place = mount_branch_place(ScopeId::ROOT);
        let b_first = place.create_scope().unwrap();
        let kept = in_scope(b_first, || nested_inner_signal(0));
        assert_eq!(kept.get(), 42);
    });
}

#[test]
fn place_remap_remaps_shifted_child_scopes_and_child_places_across_generations() {
    let this_file = file!().replace('\\', "/");

    // Gen 1: mount a child scope, a ChildPlace, and a soon-to-be-replaced child scope.
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (snap1, old_scope_line, old_place_line, old_place_col, old_del_line) = rt1.run(|| {
        let (s1, sl, _) = gen1_child_scope(ScopeId::ROOT);
        let v1 = in_scope(s1, || nested_inner_signal(0));
        v1.set(123);

        let (p1, pl, pc) = gen1_child_place(ScopeId::ROOT);
        let pb = p1.create_scope().unwrap();
        let v2 = in_scope(pb, || nested_inner_signal(0));
        v2.set(456);

        let (del, dl, _) = gen1_deleted_scope(ScopeId::ROOT);
        let v_del = in_scope(del, || nested_inner_signal(0));
        v_del.set(789);
        let persisted = in_scope(del, || Signal::persisted("explicit_in_replaced", 0i32));
        persisted.set(555);

        (rt1.dump_all_state(), sl, pl, pc, dl)
    });

    // Measure Gen 2 locations dynamically.
    let probe = ReactiveRuntime::new();
    let (new_scope_line, new_place_line, new_place_col, new_rep_line) = probe.run(|| {
        let (_, sl, _) = gen2_child_scope_shifted(ScopeId::ROOT);
        let (_, pl, pc) = gen2_child_place_shifted_line_and_col(ScopeId::ROOT);
        let (_, rl, _) = gen2_replaced_scope(ScopeId::ROOT);
        (sl, pl, pc, rl)
    });
    assert!(new_scope_line > old_scope_line + 8);
    assert!(new_place_col > old_place_col);

    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file,
            hunks: vec![
                PlaceHunk {
                    new_start_line: old_scope_line,
                    new_start_col: 1,
                    new_end_line: new_scope_line,
                    new_end_col: 1,
                    old_start_line: old_scope_line,
                    old_start_col: 1,
                    old_end_line: old_scope_line,
                    old_end_col: 1,
                },
                PlaceHunk {
                    new_start_line: new_place_line,
                    new_start_col: old_place_col,
                    new_end_line: new_place_line,
                    new_end_col: new_place_col,
                    old_start_line: old_place_line,
                    old_start_col: old_place_col,
                    old_end_line: old_place_line,
                    old_end_col: old_place_col,
                },
                PlaceHunk {
                    new_start_line: new_rep_line,
                    new_start_col: 1,
                    new_end_line: new_rep_line + 1,
                    new_end_col: 1,
                    old_start_line: old_del_line,
                    old_start_col: 1,
                    old_end_line: old_del_line + 1,
                    old_end_col: 1,
                },
            ],
            moves: Vec::new(),
            ambiguous: false,
        }],
    };
    let remapped_snap1 =
        attach_place_remap(&snap1, &remap.encode_to_vec().unwrap()).expect("attach remap");

    // Gen 2 via 3-way hot reload: shifted scope & shifted ChildPlace hydrate cleanly, while the
    // brand-new replaced scope gets defaults (except explicitly `.persisted` signals).
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.stage_hot_reload(None, &remapped_snap1, SlabConflictPolicy::PreferLocal)
        .expect("stage hot reload");
    let snap2 = rt2.run(|| {
        let (s2, _, _) = gen2_child_scope_shifted(ScopeId::ROOT);
        let v1 = in_scope(s2, || nested_inner_signal(0));
        assert_eq!(v1.get(), 123, "shifted child scope must preserve inner signal");

        let (p2, _, _) = gen2_child_place_shifted_line_and_col(ScopeId::ROOT);
        let pb = p2.create_scope().unwrap();
        let v2 = in_scope(pb, || nested_inner_signal(0));
        assert_eq!(v2.get(), 456, "line+col shifted ChildPlace must preserve inner signal");

        let (rep, _, _) = gen2_replaced_scope(ScopeId::ROOT);
        let v_rep = in_scope(rep, || nested_inner_signal(888));
        assert_eq!(v_rep.get(), 888, "replaced child scope must not adopt deleted scope state");
        let persisted = in_scope(rep, || Signal::persisted("explicit_in_replaced", 0i32));
        assert_eq!(persisted.get(), 555, "explicit persisted signal survives replaced scope");

        rt2.finish_frame_zero();
        v1.set(321);
        v2.set(654);
        rt2.dump_all_state()
    });

    // Gen 3 (same positions as Gen 2, no remap): proves Gen 2 stored slots under Gen 2's NEW keys.
    let rt3 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt3.load_state_snapshot(&snap2).unwrap();
    rt3.run(|| {
        let (s3, _, _) = gen2_child_scope_shifted(ScopeId::ROOT);
        let v1 = in_scope(s3, || nested_inner_signal(0));
        let (p3, _, _) = gen2_child_place_shifted_line_and_col(ScopeId::ROOT);
        let pb = p3.create_scope().unwrap();
        let v2 = in_scope(pb, || nested_inner_signal(0));
        assert_eq!(v1.get(), 321);
        assert_eq!(v2.get(), 654);
    });
}

#[test]
fn child_scope_callsite_ordinals_spill_past_inline_capacity_and_preserve_all_siblings() {
    #[inline(never)] fn c0(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c1(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c2(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c3(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c4(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c5(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }
    #[inline(never)] fn c6(p: ScopeId) -> Signal<i32> { let s = create_child_scope(p).unwrap(); in_scope(s, || Signal::new(0)) }

    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let sigs = [
            c0(ScopeId::ROOT),
            c0(ScopeId::ROOT),
            c1(ScopeId::ROOT),
            c2(ScopeId::ROOT),
            c3(ScopeId::ROOT),
            c4(ScopeId::ROOT),
            c5(ScopeId::ROOT),
            c6(ScopeId::ROOT),
            c6(ScopeId::ROOT),
        ];
        for (i, s) in sigs.iter().enumerate() {
            s.set(200 + i as i32);
        }
        rt1.dump_all_state()
    });

    // Reorder across inline & overflow boundary on restore.
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snap).unwrap();
    rt2.run(|| {
        let v6a = c6(ScopeId::ROOT).get();
        let v6b = c6(ScopeId::ROOT).get();
        let v5 = c5(ScopeId::ROOT).get();
        let v4 = c4(ScopeId::ROOT).get();
        let v3 = c3(ScopeId::ROOT).get();
        let v2 = c2(ScopeId::ROOT).get();
        let v1 = c1(ScopeId::ROOT).get();
        let v0a = c0(ScopeId::ROOT).get();
        let v0b = c0(ScopeId::ROOT).get();
        assert_eq!(
            [v0a, v0b, v1, v2, v3, v4, v5, v6a, v6b],
            [200, 201, 202, 203, 204, 205, 206, 207, 208]
        );
    });
}

#[test]
fn with_scope_snapshot_works_inside_moved_and_replaced_scopes_after_frame_zero() {
    let this_file = file!().replace('\\', "/");

    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (snap1, old_scope_line, old_del_line) = rt1.run(|| {
        let (s1, sl, _) = gen1_child_scope(ScopeId::ROOT);
        in_scope(s1, || nested_inner_signal(0)).set(123);
        let (del, dl, _) = gen1_deleted_scope(ScopeId::ROOT);
        in_scope(del, || nested_inner_signal(0)).set(789);
        (rt1.dump_all_state(), sl, dl)
    });

    let probe = ReactiveRuntime::new();
    let (new_scope_line, new_rep_line) = probe.run(|| {
        let (_, sl, _) = gen2_child_scope_shifted(ScopeId::ROOT);
        let (_, rl, _) = gen2_replaced_scope(ScopeId::ROOT);
        (sl, rl)
    });

    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file,
            hunks: vec![
                PlaceHunk {
                    new_start_line: old_scope_line,
                    new_start_col: 1,
                    new_end_line: new_scope_line,
                    new_end_col: 1,
                    old_start_line: old_scope_line,
                    old_start_col: 1,
                    old_end_line: old_scope_line,
                    old_end_col: 1,
                },
                PlaceHunk {
                    new_start_line: new_rep_line,
                    new_start_col: 1,
                    new_end_line: new_rep_line + 1,
                    new_end_col: 1,
                    old_start_line: old_del_line,
                    old_start_col: 1,
                    old_end_line: old_del_line + 1,
                    old_end_col: 1,
                },
            ],
            moves: Vec::new(),
            ambiguous: false,
        }],
    };
    let remapped_snap1 =
        attach_place_remap(&snap1, &remap.encode_to_vec().unwrap()).expect("attach remap");

    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.stage_hot_reload(None, &remapped_snap1, SlabConflictPolicy::PreferLocal)
        .expect("stage hot reload");
    rt2.run(|| {
        let (moved_scope, _, _) = gen2_child_scope_shifted(ScopeId::ROOT);
        let moved_sig = in_scope(moved_scope, || nested_inner_signal(0));
        assert_eq!(moved_sig.get(), 123);

        let (replaced_scope, _, _) = gen2_replaced_scope(ScopeId::ROOT);
        let rep_sig = in_scope(replaced_scope, || nested_inner_signal(77));
        assert_eq!(rep_sig.get(), 77);

        let moved_place = ChildPlace::reserve(moved_scope);
        let rep_place = ChildPlace::reserve(replaced_scope);

        rt2.finish_frame_zero();

        // Post-Frame-0: dump & rehydrate subtrees inside BOTH the `Moved` and `Replaced` scopes
        // via `with_scope_snapshot` (non-remap snapshot adoption) AND via `ChildPlace` branch reuse.
        let m_branch1 = moved_place.create_scope().unwrap();
        in_scope(m_branch1, || nested_inner_signal(0)).set(501);
        let m_snap = dump_scope_subtree(m_branch1);
        dispose_scope(m_branch1);

        let m_branch2 = moved_place.create_scope().unwrap();
        let m_restored = with_scope_snapshot(m_branch2, &m_snap, || nested_inner_signal(0))
            .expect("rehydrate inside Moved scope");
        assert_eq!(
            m_restored.get(),
            501,
            "with_scope_snapshot inside Moved scope after Frame 0 must adopt live key"
        );

        let r_branch1 = rep_place.create_scope().unwrap();
        in_scope(r_branch1, || nested_inner_signal(0)).set(602);
        let r_snap = dump_scope_subtree(r_branch1);
        dispose_scope(r_branch1);

        let r_branch2 = rep_place.create_scope().unwrap();
        let r_restored = with_scope_snapshot(r_branch2, &r_snap, || nested_inner_signal(0))
            .expect("rehydrate inside Replaced scope");
        assert_eq!(
            r_restored.get(),
            602,
            "with_scope_snapshot inside Replaced scope after Frame 0 must adopt live key"
        );
    });
}

#[test]
fn place_move_preserves_child_place_and_signals_over_overlapping_replaced_hunk() {
    use nativeview_abi::PlaceMove;

    #[inline(never)]
    fn build1_branch(parent: ScopeId) -> (ChildPlace, u32, u32, Signal<i32>, u32, u32, Signal<i32>, u32, u32) {
        let loc_p = core::panic::Location::caller();
        let place = ChildPlace::reserve_at(parent, loc_p);
        let branch = place.create_scope().unwrap();
        let (s1, l1, c1, s2, l2, c2) = in_scope(branch, || {
            let l1 = line!(); let c1 = column!(); let s1 = Signal::new(0i32);
            let l2 = line!(); let c2 = column!(); let s2 = Signal::new(0i32);
            (s1, l1, c1, s2, l2, c2)
        });
        (place, loc_p.line(), loc_p.column(), s1, l1, c1, s2, l2, c2)
    }

    // Build 2: moved to a different line range with DIFFERENT first-line vs body-line col_delta,
    // plus an overlapping `PlaceHunk` that would otherwise classify the whole region as `Replaced`.
    #[inline(never)]
    fn build2_branch(parent: ScopeId) -> (ChildPlace, u32, u32, Signal<i32>, u32, u32, Signal<i32>, u32, u32) {
        let loc_p = core::panic::Location::caller();
        let place = ChildPlace::reserve_at(parent, loc_p);
        let branch = place.create_scope().unwrap();
        let (s1, l1, c1, s2, l2, c2) = in_scope(branch, || {
            // Extra indentation on line 1, different indent on line 2 (simulating first-line vs raw/body line).
                let l1 = line!(); let c1 = column!(); let s1 = Signal::new(0i32);
        let l2 = line!(); let c2 = column!(); let s2 = Signal::new(0i32);
            (s1, l1, c1, s2, l2, c2)
        });
        (place, loc_p.line(), loc_p.column(), s1, l1, c1, s2, l2, c2)
    }

    let this_file = file!().replace('\\', "/");
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (snap1, old_p_line, old_p_col, old_l1, old_c1, old_l2, old_c2) = rt1.run(|| {
        let (_, pl, pc, s1, l1, c1, s2, l2, c2) = build1_branch(ScopeId::ROOT);
        s1.set(777);
        s2.set(888);
        (rt1.dump_all_state(), pl, pc, l1, c1, l2, c2)
    });

    let probe = ReactiveRuntime::new();
    let (new_p_line, new_p_col, new_l1, new_c1, new_l2, new_c2) = probe.run(|| {
        let (_, pl, pc, _, l1, c1, _, l2, c2) = build2_branch(ScopeId::ROOT);
        (pl, pc, l1, c1, l2, c2)
    });
    assert_ne!(new_c1 as i32 - old_c1 as i32, new_c2 as i32 - old_c2 as i32);

    // Wide replacement hunk covering the entire new block — `moves` MUST win over it!
    let min_new = new_p_line.min(new_l1).min(new_l2);
    let max_new = new_p_line.max(new_l1).max(new_l2) + 1;
    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file,
            hunks: vec![PlaceHunk {
                new_start_line: min_new,
                new_start_col: 1,
                new_end_line: max_new,
                new_end_col: 1,
                old_start_line: old_p_line,
                old_start_col: 1,
                old_end_line: old_l2 + 1,
                old_end_col: 1,
            }],
            moves: vec![
                PlaceMove {
                    new_line: new_p_line,
                    new_col_from: 1,
                    new_col_to: 200,
                    old_line: old_p_line,
                    col_delta: new_p_col as i32 - old_p_col as i32,
                },
                PlaceMove {
                    new_line: new_l1,
                    new_col_from: 1,
                    new_col_to: 200,
                    old_line: old_l1,
                    col_delta: new_c1 as i32 - old_c1 as i32,
                },
                PlaceMove {
                    new_line: new_l2,
                    new_col_from: 1,
                    new_col_to: 200,
                    old_line: old_l2,
                    col_delta: new_c2 as i32 - old_c2 as i32,
                },
            ],
            ambiguous: false,
        }],
    };
    let remapped =
        attach_place_remap(&snap1, &remap.encode_to_vec().unwrap()).expect("attach PlaceMove remap");

    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&remapped).unwrap();
    rt2.run(|| {
        let (_, _, _, s1, _, _, s2, _, _) = build2_branch(ScopeId::ROOT);
        assert_eq!(s1.get(), 777, "Signal::new inside ChildPlace must survive via PlaceMove over Replaced hunk");
        assert_eq!(s2.get(), 888, "second line with distinct col_delta must survive via PlaceMove");
    });
}

#[test]
fn keyed_and_unkeyed_callsite_child_scopes_coexist_across_sibling_edits() {
    use nativeview_reactive::create_keyed_child_scope;

    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let a = scope_a(ScopeId::ROOT);
        let k1 = create_keyed_child_scope(ScopeId::ROOT, 1001).expect("keyed child scope");
        let k1_sig = in_scope(k1, || nested_inner_signal(0));
        let l0 = scope_loop_item(ScopeId::ROOT);
        let k2 = create_keyed_child_scope(ScopeId::ROOT, 2002).expect("keyed child scope");
        let k2_sig = in_scope(k2, || nested_inner_signal(0));
        let l1 = scope_loop_item(ScopeId::ROOT);
        let b = scope_b(ScopeId::ROOT);
        a.set(11);
        k1_sig.set(101);
        l0.set(301);
        k2_sig.set(202);
        l1.set(302);
        b.set(22);
        rt1.dump_all_state()
    });

    // Rebuild with a new unkeyed sibling inserted first, keyed scopes reordered around repeated
    // unkeyed callsites (`scope_loop_item`), and `scope_a` deleted: keyed scopes, loop callsites,
    // and surviving unkeyed callsite scopes all keep their exact state.
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snap).unwrap();
    rt2.run(|| {
        let fresh = scope_fresh(ScopeId::ROOT);
        let k2 = create_keyed_child_scope(ScopeId::ROOT, 2002).expect("keyed child scope");
        let k2_sig = in_scope(k2, || nested_inner_signal(0));
        let l0 = scope_loop_item(ScopeId::ROOT);
        let b = scope_b(ScopeId::ROOT);
        let k1 = create_keyed_child_scope(ScopeId::ROOT, 1001).expect("keyed child scope");
        let k1_sig = in_scope(k1, || nested_inner_signal(0));
        let l1 = scope_loop_item(ScopeId::ROOT);
        assert_eq!(fresh.get(), 99);
        assert_eq!(k2_sig.get(), 202);
        assert_eq!(l0.get(), 301);
        assert_eq!(b.get(), 22);
        assert_eq!(k1_sig.get(), 101);
        assert_eq!(l1.get(), 302);
    });
}
