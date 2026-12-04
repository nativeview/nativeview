//! StateSlab tests: FlatState codecs (primitives, Option, tuples, String/FlatStr, Vec/FlatVec,
//! FlatRes<R>), verbatim dump + compaction >25%, schema evolution, 3-way hot-reload merge,
//! StateFile integration, and use_local_from / Rehydrate.

use nativeview_abi::Key64;
use nativeview_engine::StateFile;
use nativeview_reactive::{
    create_child_scope, dispose_scope, flush, slot_key, use_local_from, use_rehydrated,
    ConflictPolicy, FlatRes, FlatSlice, FlatStr, FlatVec, ReactiveRuntime, Rehydrate, ScopeId,
    Signal, SnapshotError, SNAPSHOT_HEADER_BYTES,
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

    // New code version remounts with `ConflictPolicy::PreferLocal`:
    let rt_new = ReactiveRuntime::new();
    rt_new
        .stage_hot_reload(Some(&base_snap), &archived_snap, ConflictPolicy::PreferLocal)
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
