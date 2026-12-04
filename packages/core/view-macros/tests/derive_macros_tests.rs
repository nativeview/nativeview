//! Integration tests for `#[derive(FlatState)]` (fixed/variable structs, tuple/unit structs,
//! generics, unit/payload enums, hostile/corrupt word rejection, StateSlab zero-copy snapshot
//! round-trip) and `#[derive(ReactiveStore)]` (fine-grained per-field notification isolation,
//! `#[ephemeral]` / `#[ephemeral(stored)]`, and `#[ephemeral(init = ...)]` cold-restore
//! rehydration).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    create_effect, FlatState, FlatStateOwned, FlushMode, ReactiveRuntime, ReactiveStore, ScopeId,
    Signal, SlabData,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_view::prelude::*;

// ===========================================================================
// #[derive(FlatState)] types
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct UnitMarker;

#[derive(Debug, Clone, Copy, PartialEq, FlatState)]
struct FixedPoint {
    x: f32,
    y: f32,
    active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct TuplePair(i32, String);

#[derive(Debug, Clone, PartialEq, FlatState)]
struct VariableRecord {
    id: u64,
    title: String,
    tags: Vec<String>,
    note: Option<String>,
    point: FixedPoint,
}

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct GenericPair<A, B> {
    left: A,
    right: B,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, FlatState)]
enum UnitStatus {
    Idle,
    Running,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
enum LoadState {
    Empty,
    Progress(u32),
    Loaded { label: String, items: Vec<i32> },
}

#[test]
fn flat_state_unit_fixed_tuple_generic_and_variable_roundtrips() {
    // 1) Unit struct
    assert_eq!(UnitMarker::FIXED_WORDS, Some(0));
    let mut words = Vec::new();
    UnitMarker.encode_words(&mut words);
    assert!(words.is_empty());
    assert_eq!(UnitMarker::validate_words(&words), Some(0));
    assert_eq!(UnitMarker::decode_words(&words), Some((UnitMarker, 0)));

    // 2) Fixed-width struct: 0 directory words (f32 + f32 + bool = 3 words)
    assert_eq!(FixedPoint::FIXED_WORDS, Some(3));
    let pt = FixedPoint {
        x: 1.5,
        y: -2.25,
        active: true,
    };
    words.clear();
    pt.encode_words(&mut words);
    assert_eq!(words.len(), 3);
    assert_eq!(FixedPoint::validate_words(&words), Some(3));
    let (pt_view, used) = FixedPoint::view_from_words(&words);
    assert_eq!(used, 3);
    assert_eq!(pt_view.x, 1.5);
    assert_eq!(pt_view.y, -2.25);
    assert!(pt_view.active);
    assert_eq!(FixedPoint::decode_words(&words), Some((pt, 3)));

    // 3) Generic struct specializes FIXED_WORDS per monomorphization & distinct TYPE_TAG!
    assert_eq!(GenericPair::<i32, u64>::FIXED_WORDS, Some(3));
    assert_eq!(GenericPair::<i32, String>::FIXED_WORDS, None);
    assert_ne!(
        GenericPair::<i32, u64>::TYPE_TAG,
        GenericPair::<i32, String>::TYPE_TAG
    );

    // 4) Tuple struct
    let tp = TuplePair(7, "seven".into());
    words.clear();
    tp.encode_words(&mut words);
    assert_eq!(TuplePair::validate_words(&words), Some(words.len()));
    let (tp_view, _) = TuplePair::view_from_words(&words);
    assert_eq!(tp_view.0, 7);
    assert_eq!(tp_view.1, "seven");
    assert_eq!(TuplePair::decode_words(&words), Some((tp, words.len())));

    // 5) Variable-width nested struct with String + Vec<String> + Option<String> + FixedPoint
    assert_eq!(VariableRecord::FIXED_WORDS, None);
    let rec = VariableRecord {
        id: 0x1234_5678_9ABC_DEF0,
        title: "Roadmap".into(),
        tags: vec!["core".into(), "macros".into()],
        note: Some("zero-copy".into()),
        point: pt,
    };
    words.clear();
    rec.encode_words(&mut words);
    assert_eq!(VariableRecord::validate_words(&words), Some(words.len()));
    assert!(VariableRecord::validate_slab_bytes(SlabData::Words(&words)));
    assert!(!VariableRecord::validate_slab_bytes(SlabData::Bytes(&[])));

    let (view, used) = VariableRecord::view_from_words(&words);
    assert_eq!(used, words.len());
    assert_eq!(view.id, 0x1234_5678_9ABC_DEF0);
    assert_eq!(view.title, "Roadmap");
    assert_eq!(view.tags.len(), 2);
    assert_eq!(view.tags.get(0), Some("core"));
    assert_eq!(view.tags.get(1), Some("macros"));
    assert_eq!(view.note, Some("zero-copy"));
    assert_eq!(view.point.x, 1.5);

    let (decoded, d_used) = VariableRecord::decode_words(&words).expect("decode record");
    assert_eq!(d_used, words.len());
    assert_eq!(decoded, rec);
}

#[test]
fn flat_state_enums_and_hostile_corrupt_word_rejection() {
    // Unit-only enum: fixed 1 word, View<'a> = Self
    assert_eq!(UnitStatus::FIXED_WORDS, Some(1));
    let mut words = Vec::new();
    UnitStatus::Running.encode_words(&mut words);
    assert_eq!(words, vec![1]);
    assert_eq!(UnitStatus::validate_words(&words), Some(1));
    assert_eq!(UnitStatus::view_from_words(&words), (UnitStatus::Running, 1));
    assert_eq!(UnitStatus::decode_words(&words), Some((UnitStatus::Running, 1)));
    assert_eq!(UnitStatus::validate_words(&[99]), None);
    assert_eq!(UnitStatus::validate_words(&[]), None);

    // Payload enum: unit + tuple + named struct variants
    assert_eq!(LoadState::FIXED_WORDS, None);
    let cases = [
        LoadState::Empty,
        LoadState::Progress(75),
        LoadState::Loaded {
            label: "ok".into(),
            items: vec![10, 20, 30],
        },
    ];
    for case in &cases {
        words.clear();
        case.encode_words(&mut words);
        assert_eq!(LoadState::validate_words(&words), Some(words.len()));
        assert_eq!(LoadState::decode_words(&words), Some((case.clone(), words.len())));
    }

    // Verify zero-copy LoadStateView on Loaded variant
    words.clear();
    cases[2].encode_words(&mut words);
    let (lv, _) = LoadState::view_from_words(&words);
    match lv {
        LoadStateView::Loaded { label, items } => {
            assert_eq!(label, "ok");
            assert_eq!(items.len(), 3);
            assert_eq!(items.get(2), Some(30));
        }
        _ => panic!("expected LoadStateView::Loaded"),
    }

    // Hostile word rejection on FixedPoint (invalid bool == 2, truncated)
    assert_eq!(FixedPoint::validate_words(&[]), None);
    assert_eq!(FixedPoint::validate_words(&[0, 0]), None);
    assert_eq!(FixedPoint::validate_words(&[0, 0, 2]), None);

    // Hostile word rejection on VariableRecord (truncated header, corrupt dir offsets, overflow)
    let rec = VariableRecord {
        id: 1,
        title: "abc".into(),
        tags: vec!["x".into()],
        note: None,
        point: FixedPoint {
            x: 0.0,
            y: 0.0,
            active: false,
        },
    };
    words.clear();
    rec.encode_words(&mut words);

    // Truncate at every prefix length
    for cut in 0..words.len() {
        assert_eq!(
            VariableRecord::validate_words(&words[..cut]),
            None,
            "truncated prefix of len {cut} must be rejected"
        );
    }

    // Corrupt directory offset (non-contiguous gap)
    let mut bad_gap = words.clone();
    bad_gap[0] = bad_gap[0].saturating_add(1);
    assert_eq!(VariableRecord::validate_words(&bad_gap), None);

    // Corrupt directory length overflow (`u32::MAX`)
    let mut bad_ovf = words.clone();
    bad_ovf[1] = u32::MAX;
    assert_eq!(VariableRecord::validate_words(&bad_ovf), None);

    // Corrupt trailing garbage rejected by `validate_slab_bytes`
    let mut with_garbage = words.clone();
    with_garbage.push(0xDEAD_BEEF);
    assert!(!VariableRecord::validate_slab_bytes(SlabData::Words(
        &with_garbage
    )));

    // Corrupt enum discriminant and truncated payload
    assert_eq!(LoadState::validate_words(&[42]), None);
    assert_eq!(LoadState::validate_words(&[1]), None); // Progress missing u32 payload
    assert_eq!(LoadState::validate_words(&[2, 100]), None); // Loaded truncated string
}

#[test]
fn flat_state_state_slab_snapshot_zero_copy_adopt() {
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snap = rt1.run(|| {
        let sig = Signal::persisted(
            "derived_record",
            VariableRecord {
                id: 77,
                title: "Before".into(),
                tags: vec!["a".into()],
                note: None,
                point: FixedPoint {
                    x: 1.0,
                    y: 2.0,
                    active: true,
                },
            },
        );
        sig.set(VariableRecord {
            id: 88,
            title: "Persisted".into(),
            tags: vec!["alpha".into(), "beta".into()],
            note: Some("adopted".into()),
            point: FixedPoint {
                x: 3.5,
                y: 4.5,
                active: false,
            },
        });
        rt1.dump_persisted_state()
    });

    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snap).expect("load snapshot");
    rt2.run(|| {
        let restored = Signal::persisted(
            "derived_record",
            VariableRecord {
                id: 0,
                title: "Default".into(),
                tags: Vec::new(),
                note: None,
                point: FixedPoint {
                    x: 0.0,
                    y: 0.0,
                    active: false,
                },
            },
        );
        restored.with_view(|v| {
            assert_eq!(v.id, 88);
            assert_eq!(v.title, "Persisted");
            assert_eq!(v.tags.get(0), Some("alpha"));
            assert_eq!(v.tags.get(1), Some("beta"));
            assert_eq!(v.note, Some("adopted"));
            assert_eq!(v.point.x, 3.5);
            assert!(!v.point.active);
        });
    });
}

// ===========================================================================
// #[derive(ReactiveStore)] tests
// ===========================================================================

#[derive(ReactiveStore)]
struct AppStoreData {
    count: i32,
    title: String,
    #[ephemeral]
    scratch: RefCell<Vec<usize>>,
    #[ephemeral(stored)]
    non_reactive_note: String,
    #[ephemeral(init = |view| format!("{}#{}", view.title, view.count))]
    cached_summary: String,
}

#[test]
fn reactive_store_fine_grained_per_field_notifications_and_view_interpolation() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store: AppStoreDataStore = AppStoreData {
            count: 1,
            title: "alpha".into(),
            scratch: RefCell::new(vec![10]),
            non_reactive_note: "stored".into(),
            cached_summary: String::new(),
        }
        .into_store();

        assert_eq!(store.store_scope(), ScopeId::ROOT);
        // `#[ephemeral(init = ...)]` runs automatically on store construction!
        assert_eq!(store.cached_summary().get(), "alpha#1");
        assert_eq!(store.non_reactive_note().get(), "stored");

        let count_runs = Rc::new(Cell::new(0usize));
        let title_runs = Rc::new(Cell::new(0usize));
        let cr = Rc::clone(&count_runs);
        let tr = Rc::clone(&title_runs);

        create_effect(move || {
            let _ = store.count().get();
            cr.set(cr.get() + 1);
        });
        create_effect(move || {
            let _ = store.title().with(String::len);
            tr.set(tr.get() + 1);
        });
        assert_eq!((count_runs.get(), title_runs.get()), (1, 1));

        // Update `count`: ONLY count effect runs (`title` effect runs 0 additional times!).
        assert!(store.set_count(2));
        assert_eq!((count_runs.get(), title_runs.get()), (2, 1));

        // No-op write with same value: 0 effects run!
        assert!(!store.set_count(2));
        assert_eq!((count_runs.get(), title_runs.get()), (2, 1));

        // Update `title`: ONLY title effect runs (`count` effect runs 0 additional times!).
        store.update_title(|s| s.push_str("-beta"));
        assert_eq!((count_runs.get(), title_runs.get()), (2, 2));
        assert_eq!(store.title().get(), "alpha-beta");

        // Mutate ephemeral `RefCell` (non-FlatState, non-Clone!)
        store.scratch().with(|cell| cell.borrow_mut().push(20));
        assert_eq!(store.scratch().with(|cell| cell.borrow().len()), 2);

        // `with_flat_view` zero-copy read across all flat fields
        let flat_check = store.with_flat_view(|v| format!("{}:{}", v.title, v.count));
        assert_eq!(flat_check, "alpha-beta:2");
    });

    // Verify `FieldSignal` works directly inside `view!` string interpolation!
    let store_h = Rc::new(RefCell::new(None::<AppStoreDataHandle>));
    let sh = Rc::clone(&store_h);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let store = AppStoreData {
            count: 5,
            title: "hello".into(),
            scratch: RefCell::new(Vec::new()),
            non_reactive_note: String::new(),
            cached_summary: String::new(),
        }
        .into_store();
        *sh.borrow_mut() = Some(store);

        view! {
            Node {
                "Store: {store.title()} ({store.count()})"
            }
        }
    });
    surface.reconcile(nativeview_abi::FrameId(1));
    let root = surface.store().children(NodeId::ROOT)[0];
    let text_node = surface.store().children(root)[0];
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "Store: hello (5)"
    );

    surface.run_in_runtime(|| {
        store_h.borrow().expect("store").set_count(99);
    });
    surface.reconcile(nativeview_abi::FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "Store: hello (99)"
    );
}

#[test]
fn reactive_store_ephemeral_init_cold_restore_rehydration() {
    // Session 1: persist flat fields (`count` + `title`), mutate ephemeral `scratch` (must NOT
    // appear in flat slab snapshot).
    let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    let snapshot = rt1.run(|| {
        let store = AppStoreDataStore::persisted(
            "session_app",
            AppStoreData {
                count: 0,
                title: "initial".into(),
                scratch: RefCell::new(vec![1, 2, 3]),
                non_reactive_note: "ephemeral-old".into(),
                cached_summary: String::new(),
            },
        );
        store.set_count(42);
        store.set_title("restored-title".into());
        store.set_cached_summary("stale-ephemeral".into());

        // Only the 2 flat fields live in StateSlab (the 3 #[ephemeral] fields are skipped!).
        rt1.with_state_slab(|slab| {
            assert_eq!(slab.live_slot_count(), 2);
        });
        rt1.dump_persisted_state()
    });

    // Session 2: cold restore into a brand new runtime!
    let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt2.load_state_snapshot(&snapshot).expect("load snapshot");
    rt2.run(|| {
        let restored = AppStoreDataStore::persisted(
            "session_app",
            AppStoreData {
                count: 0,
                title: "default".into(),
                scratch: RefCell::new(Vec::new()),
                non_reactive_note: "fresh-default".into(),
                cached_summary: String::new(),
            },
        );

        // Flat fields adopted verbatim from StateSlab snapshot!
        assert_eq!(restored.count().get(), 42);
        assert_eq!(restored.title().get(), "restored-title");

        // Plain `#[ephemeral]` fields started fresh (skipped from snapshot).
        assert!(restored.scratch().with(|c| c.borrow().is_empty()));
        assert_eq!(restored.non_reactive_note().get(), "fresh-default");

        // `#[ephemeral(init = |view| ...)]` rehydrated automatically from the RESTORED flat fields!
        assert_eq!(restored.cached_summary().get(), "restored-title#42");
    });
}
