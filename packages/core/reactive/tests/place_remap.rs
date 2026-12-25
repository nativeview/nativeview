//! TDD tests for `PlaceRemap` state preservation across line- and column-shifting Tier-2
//! rebuilds in `StateSlab`.

use nativeview_abi::codec::NvEncode;
use nativeview_reactive::{
    attach_place_remap, FilePlaceRemap, FlushMode, PlaceHunk, PlaceRemap, ReactiveRuntime,
    Signal, SlabConflictPolicy,
};

// Each helper below places `Signal::new(...)` at an exact, measurable `file!():line!():column!()`.
// `Signal::new` is `#[track_caller]`, so its recorded location is the exact `file!()`, `line!()`,
// and 1-based start column of `Signal::new(...)` on that line.

#[inline(never)]
fn gen1_above() -> Signal<i32> {
    Signal::new(0i32)
}

#[inline(never)]
fn gen1_counter() -> (Signal<i32>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(0i32);
    (s, l, 13)
}

#[inline(never)]
fn gen1_label() -> (Signal<String>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(String::from("init"));
    (s, l, 13)
}

#[inline(never)]
fn gen1_deleted_signal() -> (Signal<i32>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(0i32);
    (s, l, 13)
}

// Simulated +15 lines of inserted code (e.g., inserting a `recipe!`) between gen1 and gen2!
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
//
//
//

#[inline(never)]
fn gen2_counter_shifted_lines() -> (Signal<i32>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(0i32);
    (s, l, 13)
}

#[inline(never)]
fn gen2_label_shifted_lines_and_col() -> (Signal<String>, u32, u32) {
    let l = line!() + 1;
    let s =         Signal::new(String::from("init"));
    (s, l, 21)
}

#[inline(never)]
fn gen2_replacement_at_replaced_range() -> (Signal<i32>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(999i32);
    (s, l, 13)
}

// Another +10 lines for Generation 3 (verifying Gen 2 persisted under Gen 2's NEW key!).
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
fn gen3_counter_shifted_again() -> (Signal<i32>, u32, u32) {
    let l = line!() + 1;
    let s = Signal::new(0i32);
    (s, l, 13)
}

#[test]
fn line_and_column_shifted_signals_preserve_state_across_rebuilds_without_collisions() {
    let this_file = file!().replace('\\', "/");

    // Generation 1: mount signals and mutate them to live user values.
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (snap1, old_counter_line, old_counter_col, old_label_line, old_label_col, old_del_line, old_del_col) =
        rt1.run(|| {
            let above = gen1_above();
            let (counter, cl, cc) = gen1_counter();
            let (label, ll, lc) = gen1_label();
            let (deleted, dl, dc) = gen1_deleted_signal();
            let persisted = Signal::persisted("explicit_name", 10i32);

            above.set(111);
            counter.set(42);
            label.set(String::from("preserved-across-shift"));
            deleted.set(777);
            persisted.set(555);
            (rt1.dump_all_state(), cl, cc, ll, lc, dl, dc)
        });

    // Measure Gen 2 locations dynamically so formatting tweaks can never drift line numbers.
    let probe = ReactiveRuntime::new();
    let (_, new_counter_line, new_counter_col, new_label_line, new_label_col, new_rep_line, new_rep_col) =
        probe.run(|| {
            let (c, cl, cc) = gen2_counter_shifted_lines();
            let (_, ll, lc) = gen2_label_shifted_lines_and_col();
            let (_, rl, rc) = gen2_replacement_at_replaced_range();
            (c, cl, cc, ll, lc, rl, rc)
        });
    assert!(new_counter_line > old_counter_line + 10);
    assert!(new_label_col > old_label_col);

    // Construct the exact PlaceRemap with 3 sorted hunks:
    // 1. Multi-line insertion between `gen1_above` and `gen2_counter_shifted_lines` (shifts lines).
    // 2. Same-line indentation insertion on `gen2_label_shifted_lines_and_col` (shifts column).
    // 3. Replacement hunk covering `gen2_replacement_at_replaced_range` (deleted signal -> Replaced).
    let remap_1_to_2 = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file.clone(),
            hunks: vec![
                PlaceHunk {
                    new_start_line: old_counter_line,
                    new_start_col: 1,
                    new_end_line: new_counter_line,
                    new_end_col: 1,
                    old_start_line: old_counter_line,
                    old_start_col: 1,
                    old_end_line: old_counter_line,
                    old_end_col: 1,
                },
                PlaceHunk {
                    new_start_line: new_label_line,
                    new_start_col: old_label_col,
                    new_end_line: new_label_line,
                    new_end_col: new_label_col,
                    old_start_line: old_label_line,
                    old_start_col: old_label_col,
                    old_end_line: old_label_line,
                    old_end_col: old_label_col,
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
            fallback_unmapped: false,
        }],
    };
    let _ = (old_counter_col, new_counter_col, old_del_col, new_rep_col);

    // Sanity check: WITHOUT remap, line-shifted signals lose their state.
    let rt_no_remap = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_no_remap.load_state_snapshot(&snap1).expect("load raw");
    rt_no_remap.run(|| {
        let _above = gen1_above();
        let (counter, _, _) = gen2_counter_shifted_lines();
        assert_eq!(counter.get(), 0, "without PlaceRemap shifted line misses snapshot");
    });

    // Generation 2 WITH PlaceRemap attached to the NVSS snapshot!
    let remap_bytes = remap_1_to_2.encode_to_vec().expect("encode remap");
    let snap1_with_remap = attach_place_remap(&snap1, &remap_bytes).expect("attach remap");

    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snap1_with_remap).expect("load remapped snapshot");
    let snap2 = rt2.run(|| {
        let above = gen1_above();
        let (counter, _, _) = gen2_counter_shifted_lines();
        let (label, _, _) = gen2_label_shifted_lines_and_col();
        let (replaced, _, _) = gen2_replacement_at_replaced_range();
        let persisted = Signal::persisted("explicit_name", 10i32);

        assert_eq!(above.get(), 111, "unrelated signal above edit still restores");
        assert_eq!(counter.get(), 42, "signal shifted down by +15 lines must preserve its value");
        assert_eq!(
            label.get(),
            "preserved-across-shift",
            "signal shifted in both line and column must preserve its value"
        );
        assert_eq!(
            replaced.get(),
            999,
            "brand-new signal inside replaced hunk must initialize to its default, never collide"
        );
        assert_eq!(persisted.get(), 555, "explicitly named persisted signal restores unaffected");

        rt2.finish_frame_zero();
        // Mutate counter in Gen 2 and dump snapshot for Gen 3.
        counter.set(84);
        rt2.dump_all_state()
    });

    // Generation 3: shift counter AGAIN to prove Gen 2 stored the live slot under Gen 2's NEW key!
    let probe3 = ReactiveRuntime::new();
    let new_counter_line_3 = probe3.run(|| gen3_counter_shifted_again().1);
    let remap_2_to_3 = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file,
            hunks: vec![PlaceHunk {
                new_start_line: new_counter_line,
                new_start_col: 1,
                new_end_line: new_counter_line_3,
                new_end_col: 1,
                old_start_line: new_counter_line,
                old_start_col: 1,
                old_end_line: new_counter_line,
                old_end_col: 1,
            }],
            fallback_unmapped: false,
        }],
    };
    let snap2_with_remap =
        attach_place_remap(&snap2, &remap_2_to_3.encode_to_vec().unwrap()).expect("attach remap 2->3");

    let rt3 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt3.load_state_snapshot(&snap2_with_remap).expect("load snap2");
    rt3.run(|| {
        let _above = gen1_above();
        let (counter3, _, _) = gen3_counter_shifted_again();
        assert_eq!(counter3.get(), 84, "Gen 3 must hydrate from Gen 2's new callsite key");
    });
}

#[test]
fn three_way_hot_reload_merge_also_respects_place_remap() {
    let this_file = file!().replace('\\', "/");
    let rt0 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (base, archived, old_line) = rt0.run(|| {
        let (c, l, _) = gen1_counter();
        let base = rt0.dump_all_state();
        c.set(123);
        let archived = rt0.dump_all_state();
        (base, archived, l)
    });
    let probe = ReactiveRuntime::new();
    let new_line = probe.run(|| gen2_counter_shifted_lines().1);
    let remap = PlaceRemap {
        files: vec![FilePlaceRemap {
            file: this_file,
            hunks: vec![PlaceHunk {
                new_start_line: old_line,
                new_start_col: 1,
                new_end_line: new_line,
                new_end_col: 1,
                old_start_line: old_line,
                old_start_col: 1,
                old_end_line: old_line,
                old_end_col: 1,
            }],
            fallback_unmapped: false,
        }],
    };
    let archived_remapped =
        attach_place_remap(&archived, &remap.encode_to_vec().unwrap()).expect("attach");

    let rt_next = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_next
        .stage_hot_reload(Some(&base), &archived_remapped, SlabConflictPolicy::PreferLocal)
        .expect("stage hot reload");
    rt_next.run(|| {
        let (c, _, _) = gen2_counter_shifted_lines();
        assert_eq!(c.get(), 123);
    });
}

#[test]
fn corrupt_place_remap_metadata_is_ignored_and_preserves_state() {
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let s = gen1_above();
        s.set(9);
        rt1.dump_all_state()
    });
    let bad = attach_place_remap(&snap, &[0xFF, 0xFF, 0xFF, 0xFF]).expect("wraps valid NVSS");
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&bad)
        .expect("corrupt place_remap metadata must be ignored rather than wiping snapshot state");
    rt2.run(|| {
        let s = gen1_above();
        assert_eq!(s.get(), 9, "surviving unshifted signal must restore despite corrupt remap");
    });
}

#[test]
fn inserting_deleting_or_reordering_signals_in_same_scope_preserves_surviving_signals() {
    #[inline(never)]
    fn sig_a() -> Signal<i32> {
        Signal::new(1i32)
    }
    #[inline(never)]
    fn sig_b() -> Signal<i32> {
        Signal::new(2i32)
    }
    #[inline(never)]
    fn sig_c() -> Signal<i32> {
        Signal::new(3i32)
    }
    #[inline(never)]
    fn sig_fresh() -> Signal<i32> {
        Signal::new(99i32)
    }
    #[inline(never)]
    fn sig_loop_item() -> Signal<i32> {
        Signal::new(0i32)
    }

    // Gen 1: create A, B, C, and 3 loop signals from one callsite inside the SAME root scope.
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let a = sig_a();
        let b = sig_b();
        let c = sig_c();
        let l0 = sig_loop_item();
        let l1 = sig_loop_item();
        let l2 = sig_loop_item();
        a.set(10);
        b.set(20);
        c.set(30);
        l0.set(100);
        l1.set(200);
        l2.set(300);
        rt1.dump_all_state()
    });

    // Case 1: Insert `sig_fresh` BEFORE A, B, C, and the loop -> every surviving signal keeps its value!
    let rt_insert = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_insert.load_state_snapshot(&snap).unwrap();
    rt_insert.run(|| {
        let fresh = sig_fresh();
        let a = sig_a();
        let b = sig_b();
        let c = sig_c();
        let l0 = sig_loop_item();
        let l1 = sig_loop_item();
        let l2 = sig_loop_item();
        assert_eq!(fresh.get(), 99);
        assert_eq!((a.get(), b.get(), c.get()), (10, 20, 30));
        assert_eq!((l0.get(), l1.get(), l2.get()), (100, 200, 300));
    });

    // Case 2: Delete `sig_a` (the first signal) -> B, C, and loop keep exact values!
    let rt_delete = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_delete.load_state_snapshot(&snap).unwrap();
    rt_delete.run(|| {
        let b = sig_b();
        let c = sig_c();
        let l0 = sig_loop_item();
        let l1 = sig_loop_item();
        assert_eq!((b.get(), c.get()), (20, 30));
        assert_eq!((l0.get(), l1.get()), (100, 200));
    });

    // Case 3: Reorder C before B before A -> all three keep exact values!
    let rt_reorder = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_reorder.load_state_snapshot(&snap).unwrap();
    rt_reorder.run(|| {
        let c = sig_c();
        let b = sig_b();
        let a = sig_a();
        assert_eq!((a.get(), b.get(), c.get()), (10, 20, 30));
    });
}

#[test]
fn unsure_file_fallback_unmapped_preserves_state_when_build_already_has_new_lines() {
    let this_file = file!().replace('\\', "/");
    // Simulate a build that ALREADY compiled the shifted (Gen 2) lines because the file was saved
    // mid-build (`unsure`): its snapshot contains the Gen 2 line key, while the remap maps Gen 2 -> Gen 1.
    let rt_already_new = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let (snap_new_lines, new_line) = rt_already_new.run(|| {
        let (c, l, _) = gen2_counter_shifted_lines();
        c.set(321);
        (rt_already_new.dump_all_state(), l)
    });
    let old_line = ReactiveRuntime::new().run(|| gen1_counter().1);

    let make_remap = |fallback_unmapped: bool| {
        PlaceRemap {
            files: vec![FilePlaceRemap {
                file: this_file.clone(),
                hunks: vec![PlaceHunk {
                    new_start_line: old_line,
                    new_start_col: 1,
                    new_end_line: new_line,
                    new_end_col: 1,
                    old_start_line: old_line,
                    old_start_col: 1,
                    old_end_line: old_line,
                    old_end_col: 1,
                }],
                fallback_unmapped,
            }],
        }
        .encode_to_vec()
        .unwrap()
    };

    // With fallback_unmapped = true (unsure file), miss on old_key falls back to new_key -> 321!
    let snap_unsure = attach_place_remap(&snap_new_lines, &make_remap(true)).unwrap();
    let rt_ok = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_ok.load_state_snapshot(&snap_unsure).unwrap();
    rt_ok.run(|| {
        let (c, _, _) = gen2_counter_shifted_lines();
        assert_eq!(c.get(), 321, "unsure file must fall back to unmapped key on remapped miss");
    });

    // With fallback_unmapped = false, miss on old_key initializes to default (0).
    let snap_strict = attach_place_remap(&snap_new_lines, &make_remap(false)).unwrap();
    let rt_strict = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt_strict.load_state_snapshot(&snap_strict).unwrap();
    rt_strict.run(|| {
        let (c, _, _) = gen2_counter_shifted_lines();
        assert_eq!(c.get(), 0);
    });
}
