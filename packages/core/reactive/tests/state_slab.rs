//! StateSlab tests: FlatState codecs (primitives, Option, tuples, String/FlatStr, Vec/FlatVec,
//! FlatRes<R>), verbatim dump + compaction >25%, schema evolution, 3-way hot-reload merge,
//! StateFile integration, and use_local_from / Rehydrate.

use nativeview_abi::{xxh64, Key64};
use nativeview_engine::StateFile;
use nativeview_reactive::{
    create_child_scope, dispose_scope, flush, slot_key, use_local_from, use_rehydrated,
    FlatRes, FlatSlice, FlatState, FlatStr, FlatVec, ReactiveRuntime, Rehydrate, SlabConflictPolicy,
    ScopeId, Signal, SlotHeader, SnapshotError, MAX_ZST_VEC_LEN, SLOT_LIVE, SLOT_PERSIST,
    SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_VERSION,
};
use nativeview_store::{FlatResource, ValidatedWords};

#[derive(Debug, Clone, PartialEq, Eq)]
struct DummyResource {
    a: u32,
    b: u32,
}

impl FlatResource for DummyResource {
    const KIND: Key64 = Key64(0xABCD_1234_5678_9001);
    type View<'a> = (u32, u32);

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.push(self.a);
        out.push(self.b);
        true
    }

    fn validate(words: &[u32]) -> bool {
        words.len() == 2
    }

    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        (words[0], words[1])
    }
}

struct RehydratedSum {
    total: i64,
}

impl Rehydrate for RehydratedSum {
    type Source = Vec<i32>;

    fn rehydrate(view: FlatSlice<'_, i32>) -> Self {
        let mut total = 0i64;
        for x in view.iter() {
            total += i64::from(x);
        }
        Self { total }
    }
}

#[test]
fn flat_state_all_types_and_in_place_string_vec_ops() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let b = Signal::new(true);
        let n = Signal::new(-42i64);
        let f = Signal::new(3.25f64);
        let ch = Signal::new('🦀');
        let opt = Signal::new(Some(String::from("opt-hello")));
        let tup2 = Signal::new((12u16, String::from("pair")));
        let tup3 = Signal::new((true, 99u32, Some(-7i16)));

        assert!(b.get());
        assert_eq!(n.get(), -42);
        assert_eq!(f.get(), 3.25);
        assert_eq!(ch.get(), '🦀');
        assert_eq!(opt.get(), Some(String::from("opt-hello")));
        opt.with_view(|v| assert_eq!(v, Some("opt-hello")));
        assert_eq!(tup2.get(), (12, String::from("pair")));
        assert_eq!(tup3.get(), (true, 99, Some(-7)));

        // String / FlatStr in-place SpanPool<u8> operations
        let s: Signal<FlatStr> = Signal::new(String::from("hello"));
        s.with_view(|view: &str| assert_eq!(view, "hello"));
        assert!(s.push_str(" world"));
        s.with_view(|view| assert_eq!(view, "hello world"));
        assert!(s.set_str("native"));
        assert!(!s.set_str("native"), "identical write must return false");
        s.with_view(|view| assert_eq!(view, "native"));
        assert!(s.clear());
        s.with_view(|view| assert_eq!(view, ""));

        // Fixed-width Vec<i32> / FlatVec<i32>
        let nums: Signal<FlatVec<i32>> = Signal::new(vec![10, 20, 30]);
        nums.push(40);
        assert!(nums.set_at(1, 25));
        nums.with_view(|slice: FlatSlice<'_, i32>| {
            assert_eq!(slice.len(), 4);
            assert_eq!(slice.get(0), Some(10));
            assert_eq!(slice.get(1), Some(25));
            assert_eq!(slice.get(3), Some(40));
            assert_eq!(slice.iter().collect::<Vec<_>>(), vec![10, 25, 30, 40]);
        });
        assert_eq!(nums.pop(), Some(40));
        assert_eq!(nums.get(), vec![10, 25, 30]);
        assert!(nums.clear());
        assert!(nums.is_empty());

        // Variable-width Vec<String>
        let words: Signal<Vec<String>> = Signal::new(vec![String::from("a"), String::from("bb")]);
        words.push(String::from("ccc"));
        assert!(words.set_at(0, String::from("alpha")));
        words.with_view(|slice| {
            assert_eq!(slice.len(), 3);
            assert_eq!(slice.get(0), Some("alpha"));
            assert_eq!(slice.get(1), Some("bb"));
            assert_eq!(slice.get(2), Some("ccc"));
        });
        assert_eq!(words.pop(), Some(String::from("ccc")));

        // FlatRes<R: FlatResource>
        let res = Signal::new_flat(FlatRes::new(DummyResource { a: 7, b: 13 }));
        res.with_view(|(x, y)| assert_eq!((x, y), (7, 13)));
        res.set(FlatRes::new(DummyResource { a: 100, b: 200 }));
        res.with_view(|(x, y)| assert_eq!((x, y), (100, 200)));
    });
}

#[test]
fn dump_restore_roundtrip_compaction_and_checksum_validation() {
    let rt1 = ReactiveRuntime::new();
    let k_num = slot_key("counter");
    let k_str = slot_key("title");
    let k_vol = slot_key("hover_flag");

    let snap_all = rt1.run(|| {
        let c = Signal::new_keyed(k_num, 10i32).persist("counter");
        let t = Signal::new_keyed(k_str, String::from("initial")).persist("title");
        let v = Signal::new_keyed(k_vol, true).volatile();
        c.set(42);
        t.set_str("restored-title");
        assert!(v.get());

        // Allocate and dispose many temporary slots to push fragmentation > 25%.
        let temp = create_child_scope(ScopeId::ROOT).expect("temp");
        for i in 0..40u32 {
            let _ = Signal::new_in_scope(temp, format!("ephemeral-string-{i}-padding-padding"));
        }
        dispose_scope(temp);
        rt1.dump_all_state()
    });

    assert!(snap_all.len() > SNAPSHOT_HEADER_BYTES);
    assert!(
        rt1.with_state_slab(|s| s.compaction_count()) >= 1,
        "compaction must trigger when dead spans exceed 25%"
    );

    // Corrupt a payload byte -> ChecksumMismatch!
    let mut corrupt = snap_all.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xFF;
    let rt_bad = ReactiveRuntime::new();
    assert_eq!(
        rt_bad.load_state_snapshot(&corrupt),
        Err(SnapshotError::ChecksumMismatch)
    );
    assert_eq!(
        rt_bad.load_state_snapshot(&[0u8; 4]),
        Err(SnapshotError::TooShort)
    );

    // Cold persistence via StateFile skips `.volatile()` slot!
    let mut state_file = StateFile::new_in_memory(1);
    rt1.with_state_slab_mut(|s| s.save_to_state_file(&mut state_file))
        .expect("save state file");

    let rt2 = ReactiveRuntime::new();
    assert!(rt2
        .with_state_slab_mut(|s| s.load_from_state_file(&state_file))
        .expect("load state file"));
    rt2.run(|| {
        let c = Signal::new_keyed(k_num, 0i32);
        let t = Signal::new_keyed(k_str, String::from("default"));
        let v = Signal::new_keyed(k_vol, false);
        assert_eq!(c.get(), 42);
        t.with_view(|s| assert_eq!(s, "restored-title"));
        assert!(!v.get(), "volatile slot must NOT be restored from persisted dump");
    });
}

#[test]
fn schema_evolution_handles_added_removed_and_type_mismatched_slots() {
    let rt1 = ReactiveRuntime::new();
    let k_keep = slot_key("keep");
    let k_mismatch = slot_key("evolved");
    let k_removed = slot_key("removed");
    let k_added = slot_key("added");

    let snap = rt1.run(|| {
        let _ = Signal::new_keyed(k_keep, 55i32);
        let _ = Signal::new_keyed(k_mismatch, 123u32);
        let _ = Signal::new_keyed(k_removed, String::from("gone"));
        rt1.dump_all_state()
    });

    let rt2 = ReactiveRuntime::new();
    rt2.load_state_snapshot(&snap).expect("valid snapshot");
    let report = rt2.run(|| {
        let keep = Signal::new_keyed(k_keep, 0i32);
        // Same key `k_mismatch`, but schema evolved from `u32` -> `String`!
        let evolved = Signal::new_keyed(k_mismatch, String::from("new-schema"));
        let added = Signal::new_keyed(k_added, 777i64);

        assert_eq!(keep.get(), 55);
        assert_eq!(evolved.get(), "new-schema");
        assert_eq!(added.get(), 777);
        flush();
        rt2.with_state_slab(|s| s.hydration_report())
    });

    assert_eq!(report.adopted, 1);
    assert_eq!(report.type_mismatches, 1);
    assert_eq!(report.defaults_used, 1);
    assert_eq!(report.unclaimed_snapshot_slots, 1);
}

#[test]
fn pre_mount_three_way_hot_reload_merge_and_frame_zero_clear() {
    let k_untouched_code_changed = slot_key("a_code_changed");
    let k_user_edited = slot_key("b_user_edited");
    let k_conflict = slot_key("c_conflict");
    let k_late_dynamic = slot_key("d_late_dynamic");

    // Frame-0 base defaults from old code version:
    let rt_old = ReactiveRuntime::new();
    let (base_snap, archived_snap) = rt_old.run(|| {
        let a = Signal::new_keyed(k_untouched_code_changed, 1i32);
        let b = Signal::new_keyed(k_user_edited, 10i32);
        let c = Signal::new_keyed(k_conflict, String::from("base"));
        let d = Signal::new_keyed(k_late_dynamic, 999i32);
        let base = rt_old.dump_all_state();

        // User mutates `b`, `c`, and `d`; leaves `a` untouched!
        b.set(20);
        c.set_str("user-edit");
        d.set(1000);
        let _ = a.peek();
        let archived = rt_old.dump_all_state();
        (base, archived)
    });

    // New code version remounts with `SlabConflictPolicy::PreferLocal`:
    let rt_new = ReactiveRuntime::new();
    rt_new
        .stage_hot_reload(Some(&base_snap), &archived_snap, SlabConflictPolicy::PreferLocal)
        .expect("stage hot reload");
    assert!(rt_new.with_state_slab(|s| s.has_pending_hot_reload()));

    rt_new.run(|| {
        // `a`: user untouched, code changed 1 -> 2 => IncomingOnly (adopt 2!)
        let a = Signal::new_keyed(k_untouched_code_changed, 2i32);
        // `b`: user edited 10 -> 20, code kept 10 => LocalOnlyDirty (keep 20!)
        let b = Signal::new_keyed(k_user_edited, 10i32);
        // `c`: user edited "base" -> "user-edit", code changed "base" -> "code-edit" => PreferLocal ("user-edit")!
        let c = Signal::new_keyed(k_conflict, String::from("code-edit"));

        assert_eq!(a.get(), 2);
        assert_eq!(b.get(), 20);
        c.with_view(|s| assert_eq!(s, "user-edit"));

        // Frame-0 flush MUST strictly clear `pending_hot_reload`!
        flush();
        assert!(!rt_new.with_state_slab(|s| s.has_pending_hot_reload()));

        // A late dynamic signal created AFTER Frame-0 flush must NOT adopt stale archive!
        let d = Signal::new_keyed(k_late_dynamic, 42i32);
        assert_eq!(d.get(), 42);
    });

    let report = rt_new.with_state_slab(|s| s.hydration_report());
    assert_eq!(report.adopted_incoming, 1);
    assert_eq!(report.adopted, 1);
    assert_eq!(report.conflicts_local, 1);
    assert_eq!(report.unclaimed_snapshot_slots, 1);
}

#[test]
fn use_local_from_and_rehydrate_reconstruct_ephemeral_handles_from_restored_slab() {
    let k_heights = slot_key("row_heights");
    let rt1 = ReactiveRuntime::new();
    let snap = rt1.run(|| {
        let heights = Signal::new_keyed(k_heights, vec![10i32, 20, 30]);
        heights.push(40);
        rt1.dump_all_state()
    });

    let rt2 = ReactiveRuntime::new();
    rt2.load_state_snapshot(&snap).expect("load");
    rt2.run(|| {
        let heights = Signal::new_keyed(k_heights, Vec::<i32>::new());
        let sum_handle = use_rehydrated::<RehydratedSum>(heights);
        let len_handle = use_local_from(heights, |slice| slice.len() * 2);

        assert_eq!(sum_handle.with(|s| s.total), 100);
        assert_eq!(len_handle.get(), 8);
    });
}

#[test]
fn persisted_and_chained_persist_hydrate_from_snapshots_and_hot_reload() {
    let rt_src = ReactiveRuntime::new();
    let (base_snap, archived_snap) = rt_src.run(|| {
        let c = Signal::persisted("counter", 1i32);
        let g = Signal::new(String::from("base-greeting")).persist("greeting");
        let base = rt_src.dump_all_state();
        c.set(42);
        g.set_str("saved-greeting");
        let archived = rt_src.dump_all_state();
        (base, archived)
    });

    // 1. Cold snapshot hydration via `Signal::persisted` and `Signal::persisted_in_scope`.
    let rt_cold1 = ReactiveRuntime::new();
    rt_cold1.load_state_snapshot(&archived_snap).expect("load");
    let rep1 = rt_cold1.run(|| {
        let child = create_child_scope(ScopeId::ROOT).expect("child");
        let c = Signal::persisted("counter", 0i32);
        let g = Signal::persisted_in_scope(child, "greeting", String::from("default"));
        assert_eq!(c.get(), 42);
        g.with_view(|s| assert_eq!(s, "saved-greeting"));
        flush();
        rt_cold1.with_state_slab(|s| s.hydration_report())
    });
    assert_eq!(rep1.adopted, 2);
    assert_eq!(rep1.defaults_used, 0);

    // 2. Cold snapshot hydration via chained `Signal::new(...).persist(...)` rolls back spurious defaults_used.
    let rt_cold2 = ReactiveRuntime::new();
    rt_cold2.load_state_snapshot(&archived_snap).expect("load");
    let rep2 = rt_cold2.run(|| {
        let c = Signal::new(0i32).persist("counter");
        let g = Signal::new(String::from("default")).persist("greeting");
        assert_eq!(c.get(), 42);
        g.with_view(|s| assert_eq!(s, "saved-greeting"));
        flush();
        rt_cold2.with_state_slab(|s| s.hydration_report())
    });
    assert_eq!(rep2.adopted, 2);
    assert_eq!(rep2.defaults_used, 0);

    // 3. Hot-reload 3-way merge works identically for both constructors.
    let rt_hr = ReactiveRuntime::new();
    rt_hr
        .stage_hot_reload(Some(&base_snap), &archived_snap, SlabConflictPolicy::PreferLocal)
        .expect("stage");
    let rep_hr = rt_hr.run(|| {
        let c = Signal::persisted("counter", 1i32);
        let g = Signal::new(String::from("code-conflict")).persist("greeting");
        assert_eq!(c.get(), 42);
        g.with_view(|s| assert_eq!(s, "saved-greeting"));
        flush();
        rt_hr.with_state_slab(|s| s.hydration_report())
    });
    assert_eq!(rep_hr.adopted, 1);
    assert_eq!(rep_hr.conflicts_local, 1);
    assert_eq!(rep_hr.defaults_used, 0);
}

#[test]
fn dump_all_skips_compaction_for_unfragmented_small_signals_and_compacts_real_fragmentation() {
    let rt = ReactiveRuntime::new();
    rt.run(|| {
        let mut live = Vec::new();
        for i in 0..16i32 {
            live.push(Signal::new(i));
        }
        let _ = rt.dump_all_state();
        let _ = rt.dump_all_state();
        assert_eq!(
            rt.with_state_slab(|s| s.compaction_count()),
            0,
            "unfragmented small fixed-width signals must never trigger spurious compaction"
        );

        let temp = create_child_scope(ScopeId::ROOT).expect("temp");
        for i in 0..12i32 {
            let _ = Signal::new_in_scope(temp, i);
        }
        dispose_scope(temp);
        // 12 / 28 (~43%) allocated span capacity is dead -> must compact once!
        let _ = rt.dump_all_state();
        assert_eq!(rt.with_state_slab(|s| s.compaction_count()), 1);
        // Subsequent dump_all must NOT compact again!
        let _ = rt.dump_all_state();
        assert_eq!(rt.with_state_slab(|s| s.compaction_count()), 1);
        assert_eq!(live[15].get(), 15);
    });
}

fn build_crafted_word_snapshot(key: u64, type_tag: u64, words: &[u32]) -> Vec<u8> {
    let hdr = SlotHeader {
        key,
        type_tag,
        offset: 0,
        len: words.len() as u32,
        flags: SLOT_LIVE | SLOT_PERSIST,
    };
    let mut payload = Vec::new();
    payload.extend_from_slice(&hdr.key.to_le_bytes());
    payload.extend_from_slice(&hdr.type_tag.to_le_bytes());
    payload.extend_from_slice(&hdr.offset.to_le_bytes());
    payload.extend_from_slice(&hdr.len.to_le_bytes());
    payload.extend_from_slice(&hdr.flags.to_le_bytes());
    for &w in words {
        payload.extend_from_slice(&w.to_le_bytes());
    }
    let checksum = xxh64(&payload, 0);
    let mut out = Vec::with_capacity(SNAPSHOT_HEADER_BYTES + payload.len());
    out.extend_from_slice(&SNAPSHOT_MAGIC);
    out.extend_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&(words.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

#[test]
fn crafted_snapshot_rejects_zst_vec_dos_and_aliased_var_width_vec_directories() {
    // 1. ZST Vec<()>: count = u32::MAX (and MAX_ZST_VEC_LEN + 1) must be rejected without OOM!
    for bad_count in [u32::MAX, (MAX_ZST_VEC_LEN as u32) + 1] {
        let snap = build_crafted_word_snapshot(
            slot_key("zst"),
            <Vec<()> as FlatState>::TYPE_TAG,
            &[bad_count],
        );
        let rt = ReactiveRuntime::new();
        rt.load_state_snapshot(&snap).expect("valid checksum");
        let report = rt.run(|| {
            let sig = Signal::persisted("zst", vec![(), ()]);
            assert_eq!(sig.len(), 2, "must fall back to default on ZST DoS payload");
            flush();
            rt.with_state_slab(|s| s.hydration_report())
        });
        assert_eq!(report.validation_failures, 1);
    }

    // 2. Variable-width Vec<String> with aliased directory entries all pointing to the same offset!
    let mut one_str = Vec::new();
    String::from("boom").encode_words(&mut one_str);
    let count = 8u32;
    let header_end = 1 + count * 2;
    let mut aliased = vec![count];
    for _ in 0..count {
        aliased.push(header_end);
        aliased.push(one_str.len() as u32);
    }
    aliased.extend_from_slice(&one_str);

    let snap_aliased = build_crafted_word_snapshot(
        slot_key("aliased"),
        <Vec<String> as FlatState>::TYPE_TAG,
        &aliased,
    );
    let rt2 = ReactiveRuntime::new();
    rt2.load_state_snapshot(&snap_aliased)
        .expect("valid checksum");
    let rep2 = rt2.run(|| {
        let sig = Signal::persisted("aliased", vec![String::from("safe")]);
        assert_eq!(sig.get(), vec![String::from("safe")]);
        flush();
        rt2.with_state_slab(|s| s.hydration_report())
    });
    assert_eq!(rep2.validation_failures, 1);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FailingResource {
    should_fail: bool,
    val: u32,
}

impl FlatResource for FailingResource {
    const KIND: Key64 = Key64(0xABCD_1234_5678_9002);
    type View<'a> = u32;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.should_fail {
            out.push(0xDEAD_BEEF);
            return false;
        }
        out.push(self.val);
        true
    }

    fn validate(words: &[u32]) -> bool {
        words.len() == 1
    }

    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        words[0]
    }
}

#[test]
fn failing_flat_res_encode_panics_without_corrupting_existing_slot() {
    #[cfg(panic = "unwind")]
    {
        let rt = ReactiveRuntime::new();
        rt.run(|| {
            let sig = Signal::new_flat(FlatRes::new(FailingResource {
                should_fail: false,
                val: 77,
            }));
            sig.with_view(|v| assert_eq!(v, 77));

            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                sig.set(FlatRes::new(FailingResource {
                    should_fail: true,
                    val: 99,
                }));
            }));
            assert!(res.is_err(), "failed FlatRes::write_words must not silently succeed");
            sig.with_view(|v| assert_eq!(v, 77, "existing slab slot must remain uncorrupted"));

            let vec_sig = Signal::new_flat(vec![FlatRes::new(FailingResource {
                should_fail: false,
                val: 11,
            })]);
            let res_vec = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                vec_sig.push(FlatRes::new(FailingResource {
                    should_fail: true,
                    val: 22,
                }));
            }));
            assert!(res_vec.is_err());
            vec_sig.with_view(|s| assert_eq!(s.get(0), Some(11)));
        });
    }
}
