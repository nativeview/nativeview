//! Regression tests for `#[derive(ReactiveStore)]` (#1, #9) and `#[derive(FlatState)]` (#13).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect, dispose_scope, on_cleanup, FlatState, FlushMode,
    LocalSignal, ReactiveRuntime, ScopeId, Signal,
};
use nativeview_view::prelude::*;

// ===========================================================================
// Finding #1: ReactiveStore unified Signal / FieldSignal tracking
// ===========================================================================

#[derive(ReactiveStore)]
struct UnifiedStore {
    count: i32,
    title: String,
}

#[test]
fn finding1_reactive_store_field_signal_updates_when_written_via_raw_signal() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = UnifiedStore {
            count: 1,
            title: "init".into(),
        }
        .into_store();

        let observed = Rc::new(RefCell::new(Vec::<i32>::new()));
        let title_runs = Rc::new(Cell::new(0usize));
        let obs = Rc::clone(&observed);
        let tr = Rc::clone(&title_runs);

        create_effect(move || {
            obs.borrow_mut().push(store.count().get());
        });
        create_effect(move || {
            let _ = store.title().with(String::len);
            tr.set(tr.get() + 1);
        });
        assert_eq!(*observed.borrow(), vec![1]);
        assert_eq!(title_runs.get(), 1);

        // Write via raw `count_signal().set(...)`: MUST notify `store.count()` exactly once!
        store.count_signal().set(99);
        assert_eq!(*observed.borrow(), vec![1, 99]);
        assert_eq!(title_runs.get(), 1);

        // Write via raw `count_signal().update(...)`: MUST notify `store.count()` exactly once!
        store.count_signal().update(|v| *v += 1);
        assert_eq!(*observed.borrow(), vec![1, 99, 100]);
        assert_eq!(title_runs.get(), 1);

        // Write via `store.set_count(...)`: MUST notify exactly once (no double notification)!
        assert!(store.set_count(101));
        assert_eq!(*observed.borrow(), vec![1, 99, 100, 101]);
        assert!(!store.set_count(101));
        assert_eq!(*observed.borrow(), vec![1, 99, 100, 101]);
        assert_eq!(title_runs.get(), 1);
    });
}

// ===========================================================================
// Finding #9: #[ephemeral(init = |view| ...)] scope & StateSlab borrow safety
// ===========================================================================

struct InitBundle {
    local: LocalSignal<String>,
    flat_sig: Signal<i32>,
}

#[derive(ReactiveStore)]
struct ScopedInitStore {
    base: i32,
    label: String,
    #[ephemeral(init = |view| {
        let local = LocalSignal::new(format!("{}:{}", view.label, view.base));
        let flat_sig = Signal::new(view.base * 10);
        Some(InitBundle { local, flat_sig })
    })]
    bundle: Option<InitBundle>,
}

use std::sync::atomic::{AtomicBool, Ordering};

static INIT_CLEANUP_FIRED: AtomicBool = AtomicBool::new(false);

#[derive(ReactiveStore)]
struct CleanupInitStore {
    seed: i32,
    #[ephemeral(init = |view| {
        let local = LocalSignal::new(view.seed);
        let flat_sig = Signal::new(view.seed + 1);
        on_cleanup(|| {
            INIT_CLEANUP_FIRED.store(true, Ordering::SeqCst);
        });
        (local, flat_sig)
    })]
    pair: (LocalSignal<i32>, Signal<i32>),
}

#[test]
fn finding9_ephemeral_init_runs_in_store_scope_without_state_slab_borrow_conflict() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        INIT_CLEANUP_FIRED.store(false, Ordering::SeqCst);
        let child_scope = create_child_scope(ScopeId::ROOT).expect("child scope");

        // Construct stores anchored to `child_scope` while current scope is `ScopeId::ROOT`,
        // allocating a `LocalSignal`, registering `on_cleanup`, AND allocating a flat `Signal`
        // directly inside `#[ephemeral(init = ...)]`.
        let store = ScopedInitStoreStore::new_in_scope(
            child_scope,
            ScopedInitStore {
                base: 4,
                label: "ok".into(),
                bundle: None,
            },
        );
        let pair_store = CleanupInitStoreStore::new_in_scope(
            child_scope,
            CleanupInitStore {
                seed: 7,
                pair: (LocalSignal::new(0), Signal::new(0)),
            },
        );

        let (local_sig, flat_sig) = store.bundle().with(|opt| {
            let b = opt.as_ref().expect("bundle initialized");
            (b.local, b.flat_sig)
        });
        assert_eq!(local_sig.get(), "ok:4");
        assert_eq!(flat_sig.get(), 40);
        assert!(local_sig.is_alive());
        assert!(flat_sig.is_alive());
        assert!(!INIT_CLEANUP_FIRED.load(Ordering::SeqCst));

        let (p_local, p_flat) = pair_store.pair().get();
        assert_eq!(p_local.get(), 7);
        assert_eq!(p_flat.get(), 8);

        // Disposing `child_scope` MUST fire the `on_cleanup` registered inside `#[ephemeral(init = ...)]`
        // and dispose both the `LocalSignal` and flat `Signal` (proving `init` ran inside `child_scope`!).
        dispose_scope(child_scope);
        assert!(INIT_CLEANUP_FIRED.load(Ordering::SeqCst));
        assert!(!local_sig.is_alive());
        assert!(!flat_sig.is_alive());
        assert!(!p_local.is_alive());
        assert!(!p_flat.is_alive());
    });
}

// ===========================================================================
// Finding #13: FlatState const generics TYPE_TAG, payload enum View Clone/Copy, trailing where
// ===========================================================================

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct ConstGrid<const N: usize> {
    cells: Vec<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, FlatState)]
struct ConstUnit<const N: usize>;

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
enum ConstPayloadEnum<const TAG: u64> {
    Empty,
    Val(u32),
    Named { label: String },
}

#[derive(Debug, Clone, PartialEq, Eq, FlatState)]
struct TrailingWhereStruct<T>
where
    T: core::fmt::Debug,
{
    val: T,
}

#[test]
fn finding13_flat_state_const_generics_enum_view_clone_copy_and_trailing_where_comma() {
    assert_ne!(ConstGrid::<2>::TYPE_TAG, ConstGrid::<4>::TYPE_TAG);
    assert_ne!(ConstUnit::<1>::TYPE_TAG, ConstUnit::<2>::TYPE_TAG);
    assert_ne!(
        ConstPayloadEnum::<1>::TYPE_TAG,
        ConstPayloadEnum::<2>::TYPE_TAG
    );

    let sample = ConstPayloadEnum::<1>::Named {
        label: "copyable-view".into(),
    };
    let mut words = Vec::new();
    sample.encode_words(&mut words);
    let (v1, _) = ConstPayloadEnum::<1>::view_from_words(&words);
    #[allow(clippy::clone_on_copy)]
    fn assert_copy_clone<T: Copy + Clone>(v: T) -> (T, T) {
        (v, Clone::clone(&v))
    }
    let (v2, v3) = assert_copy_clone(v1);
    match (v2, v3) {
        (
            ConstPayloadEnumView::Named { label: l1 },
            ConstPayloadEnumView::Named { label: l2 },
        ) => {
            assert_eq!(l1, "copyable-view");
            assert_eq!(l2, "copyable-view");
        }
        _ => panic!("expected Named view"),
    }

    let tw = TrailingWhereStruct { val: 55i32 };
    words.clear();
    tw.encode_words(&mut words);
    let (tw_v, _) = TrailingWhereStruct::<i32>::view_from_words(&words);
    let tw_v2 = tw_v;
    assert_eq!(tw_v2.val, 55);
}

// ===========================================================================
// Raw-identifier fields: generated accessors strip `r#` (`set_type`, `type_signal`).
// ===========================================================================

#[derive(ReactiveStore)]
struct RawIdentStore {
    r#type: i32,
}

#[test]
fn reactive_store_raw_identifier_field() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let store = RawIdentStore { r#type: 1 }.into_store();
        assert_eq!(store.r#type().get(), 1);
        assert!(store.set_type(2));
        store.type_signal().update(|v| *v += 1);
        assert_eq!(store.r#type().get(), 3);
    });
}
