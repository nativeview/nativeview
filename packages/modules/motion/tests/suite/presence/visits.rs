//! A visit belongs to an actual mount or an opening edge.

use std::{cell::Cell, rc::Rc};

use nativeview_motion::{
    FadeIn, FadeOut, MemoryVisitStore, MotionPreference, NodeMotionExt, Presence, PresenceMode, VisitCounterStore,
    VisitDecayContext, VisitDecayPolicy, provide_visit_decay, read_presence_motion, use_visit_decay,
};
use nativeview_reactive::Signal;
use nativeview_test_support::count_allocs;
use nativeview_view::Node;

use super::view::Harness;

#[test]
fn one_visit_per_mounted_surface_including_reconciliation_and_exit_reversal() {
    let store = MemoryVisitStore::default();
    let context = VisitDecayContext::new(store.clone(), VisitDecayPolicy::new(1, 2));
    let out = Rc::new(Cell::new(None));
    let capture = out.clone();
    let mut h = Harness::new(MotionPreference::Full, move || {
        provide_visit_decay(context);
        let open = Signal::new(false);
        capture.set(Some(open));
        Node::new().child(
            Presence::show(PresenceMode::Sync, open, || {
                Node::new()
                    .entering(FadeIn::new().duration_ms(300))
                    .exiting(FadeOut::new())
                    .child(Node::new().entering(FadeIn::new()))
            })
            .visit_decay("sheet", MotionPreference::Full),
        )
    });
    let open = out.get().unwrap();
    assert_eq!(store.load("sheet"), Some(0));
    h.set(open, true);
    let first = h.items()[0];
    let timing = |h: &Harness| {
        read_presence_motion(h.store(), h.items()[0])
            .and_then(|p| p.enter)
            .map(|p| p.duration_ms.0)
    };
    assert_eq!(timing(&h), Some(300));
    h.frames(6);
    h.set(open, false);
    h.set(open, true);
    assert_eq!(h.items(), [first]);
    assert_eq!(store.load("sheet"), Some(1));
    h.frames(30);
    for expected in [2, 3] {
        h.set(open, false);
        h.frames(30);
        assert!(h.items().is_empty());
        h.set(open, true);
        assert_eq!(store.load("sheet"), Some(expected));
        if expected == 2 {
            assert!(matches!(timing(&h), Some(1..300)));
        } else {
            assert_eq!(timing(&h), None);
            assert_eq!(h.published_opacity(h.items()[0]), None);
        }
        h.frames(30);
    }
}

#[test]
fn open_edges_survive_rerenders_and_preference_changes_without_allocating() {
    let h = Harness::new(MotionPreference::Full, || {
        provide_visit_decay(VisitDecayContext::new(
            MemoryVisitStore::default(),
            VisitDecayPolicy::default(),
        ));
        Node::new()
    });
    h.surface.in_root_scope(|| {
        let read = |open, pref| use_visit_decay("sheet", open, pref);
        let full = MotionPreference::Full;
        assert_eq!(read(true, full).count(), 1);
        assert_eq!(read(true, MotionPreference::Reduce).duration_ms(300), 0);
        assert_eq!(read(true, full).count(), 1);
        let (_, allocs) = count_allocs(|| {
            for n in 2..=128 {
                read(false, full);
                let visit = read(true, full);
                assert_eq!(visit.count(), n);
                assert_eq!(visit, read(true, full));
            }
        });
        assert_eq!(allocs, 0);
        assert_eq!(use_visit_decay("dialog", true, full).count(), 1);
    });
}

#[test]
fn fallback_and_reduced_intros_never_publish_an_entry_pose() {
    let store = MemoryVisitStore::default();
    let context = VisitDecayContext::new(store.clone(), VisitDecayPolicy::default());
    let out = Rc::new(Cell::new(None));
    let capture = out.clone();
    let mut h = Harness::new(MotionPreference::Full, move || {
        provide_visit_decay(context);
        let open = Signal::new(false);
        capture.set(Some(open));
        Node::new().child(
            Presence::show(PresenceMode::Sync, open, || {
                Node::new().entering(FadeIn::new().reduced_motion_instant(false))
            })
            .visit_decay("dialog", MotionPreference::Reduce)
            .fallback(Node::new),
        )
    });
    assert_eq!(store.load("dialog"), Some(0));
    h.set(out.get().unwrap(), true);
    assert_eq!(store.load("dialog"), Some(1));
    assert!(read_presence_motion(h.store(), h.items()[0]).is_none());
    assert_eq!(h.published_opacity(h.items()[0]), None);
}

#[test]
fn visit_during_cleanup_never_writes_to_an_ancestor_store() {
    use nativeview_reactive::{ReactiveRuntime, create_child_scope, current_scope_id, dispose_scope, in_scope, on_cleanup};

    let store = MemoryVisitStore::default();
    let seen = Rc::new(Cell::new(None));
    ReactiveRuntime::new().run(|| {
        let policy = VisitDecayPolicy::new(0, 0);
        provide_visit_decay(VisitDecayContext::new(store.clone(), policy));
        let scope = create_child_scope(current_scope_id()).unwrap();
        let record = seen.clone();
        in_scope(scope, || {
            on_cleanup(move || record.set(Some(use_visit_decay("sheet", true, MotionPreference::Full))));
            dispose_scope(scope);
        });
        assert_eq!(seen.get(), Some(policy.resolve(1, MotionPreference::Full)));
    });
    assert_eq!(store.load("sheet"), Some(0));
}

#[test]
fn visit_store_auto_flush_cannot_count_the_same_open_twice() {
    use nativeview_reactive::{FlushMode, ReactiveRuntime, create_effect};

    ReactiveRuntime::with_flush_mode(FlushMode::Auto).run(|| {
        let persisted = Signal::new(0u32);
        let store = (
            move |_: &str| Some(persisted.get()),
            move |_: &str, count: u32| {
                persisted.set(count);
                true
            },
        );
        provide_visit_decay(VisitDecayContext::new(store, VisitDecayPolicy::default()));
        let seen = Rc::new(Cell::new(None));
        let nested = seen.clone();
        create_effect(move || {
            if persisted.get() == 1 {
                nested.set(Some(use_visit_decay("sheet", true, MotionPreference::Full).count()));
            }
        });
        assert_eq!(use_visit_decay("sheet", true, MotionPreference::Full).count(), 1);
        assert_eq!(seen.get(), Some(1));
        assert_eq!(persisted.get(), 1);
        use_visit_decay("sheet", false, MotionPreference::Full);
        assert_eq!(use_visit_decay("sheet", true, MotionPreference::Full).count(), 2);
    });
}

#[test]
fn visit_explicit_instant_entry_suppresses_only_the_matching_variant() {
    let h = Harness::new(MotionPreference::Full, || {
        provide_visit_decay(VisitDecayContext::new(MemoryVisitStore::default(), VisitDecayPolicy::default()));
        Node::new().child(
            Presence::show(PresenceMode::Sync, Signal::new(true), || {
                Node::new().entering(FadeIn::new().duration_ms(0))
            })
            .visit_decay("sheet", MotionPreference::Full)
            .variants(FadeIn::new(), FadeOut::new()),
        )
    });
    let node = h.items()[0];
    let timing = read_presence_motion(h.store(), node).unwrap();
    assert!(timing.enter.is_none());
    assert!(timing.exit.is_some());
    assert_eq!(h.published_opacity(node), None);
}
