//! Unit tests for `ScopeActivity`, `set_scope_activity`, `is_scope_active`, `on_activate`,
//! `on_deactivate`, and `use_is_active`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_reactive::{
    create_child_scope, create_effect, current_scope_id, dispose_scope, flush, in_scope,
    is_scope_active, on_activate, on_deactivate, set_scope_activity, use_is_active, FlushMode,
    ReactiveRuntime, ScopeActivity, ScopeId, Signal,
};

#[test]
fn suspended_scope_runs_zero_effects_and_coalesces_on_reactivate() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let count = Signal::new(0i32);
        let child = create_child_scope(ScopeId::ROOT).unwrap();
        let runs = Rc::new(Cell::new(0usize));
        let last_seen = Rc::new(Cell::new(-1i32));

        in_scope(child, || {
            let runs = Rc::clone(&runs);
            let last_seen = Rc::clone(&last_seen);
            create_effect(move || {
                runs.set(runs.get() + 1);
                last_seen.set(count.get());
            });
        });

        assert_eq!(runs.get(), 1);
        assert_eq!(last_seen.get(), 0);
        assert!(is_scope_active(child));

        // Suspend child scope.
        set_scope_activity(child, ScopeActivity::Suspended);
        assert!(!is_scope_active(child));

        // Mutate dependency multiple times while suspended: 0 effect runs!
        count.set(1);
        count.set(2);
        count.set(3);
        assert_eq!(runs.get(), 1);
        assert_eq!(last_seen.get(), 0);

        // Reactivate: single coalesced flush wave sees latest value (3) in 1 run.
        set_scope_activity(child, ScopeActivity::Active);
        assert!(is_scope_active(child));
        assert_eq!(runs.get(), 2);
        assert_eq!(last_seen.get(), 3);
    });
}

#[test]
fn manual_flush_mode_skips_queued_effects_when_suspended_and_runs_on_reactivate() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let count = Signal::new(0i32);
        let child = create_child_scope(ScopeId::ROOT).unwrap();
        let runs = Rc::new(Cell::new(0usize));
        let last_seen = Rc::new(Cell::new(-1i32));

        in_scope(child, || {
            let runs = Rc::clone(&runs);
            let last_seen = Rc::clone(&last_seen);
            create_effect(move || {
                runs.set(runs.get() + 1);
                last_seen.set(count.get());
            });
        });
        flush();
        assert_eq!(runs.get(), 1);
        assert_eq!(last_seen.get(), 0);

        // Queue effect while active, then suspend BEFORE flush.
        count.set(10);
        set_scope_activity(child, ScopeActivity::Suspended);
        let res = flush();
        assert_eq!(res.effects_run, 0);
        assert_eq!(runs.get(), 1);
        assert_eq!(last_seen.get(), 0);

        // Reactivate and flush: effect runs once with 10.
        set_scope_activity(child, ScopeActivity::Active);
        let res = flush();
        assert_eq!(res.effects_run, 1);
        assert_eq!(runs.get(), 2);
        assert_eq!(last_seen.get(), 10);
    });
}

#[test]
fn nested_scope_suspension_and_child_inheritance() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let sig = Signal::new(0i32);
        let parent = create_child_scope(ScopeId::ROOT).unwrap();
        let child = create_child_scope(parent).unwrap();

        let parent_runs = Rc::new(Cell::new(0usize));
        let child_runs = Rc::new(Cell::new(0usize));

        in_scope(parent, || {
            let pr = Rc::clone(&parent_runs);
            create_effect(move || {
                let _ = sig.get();
                pr.set(pr.get() + 1);
            });
        });
        in_scope(child, || {
            let cr = Rc::clone(&child_runs);
            create_effect(move || {
                let _ = sig.get();
                cr.set(cr.get() + 1);
            });
        });
        assert_eq!(parent_runs.get(), 1);
        assert_eq!(child_runs.get(), 1);

        // Suspend parent, and also explicitly suspend child.
        set_scope_activity(parent, ScopeActivity::Suspended);
        // Repeated suspend on same scope is idempotent.
        set_scope_activity(parent, ScopeActivity::Suspended);
        set_scope_activity(child, ScopeActivity::Suspended);
        assert!(!is_scope_active(parent));
        assert!(!is_scope_active(child));

        // A grandchild created while parent is suspended inherits suspended_depth.
        let grandchild = create_child_scope(parent).unwrap();
        assert!(!is_scope_active(grandchild));

        sig.set(1);
        assert_eq!(parent_runs.get(), 1);
        assert_eq!(child_runs.get(), 1);

        // Reactivating parent activates parent and grandchild, but NOT explicitly suspended child.
        set_scope_activity(parent, ScopeActivity::Active);
        assert!(is_scope_active(parent));
        assert!(is_scope_active(grandchild));
        assert!(!is_scope_active(child));
        assert_eq!(parent_runs.get(), 2);
        assert_eq!(child_runs.get(), 1);

        // Now reactivating child flushes its pending dirty effect.
        set_scope_activity(child, ScopeActivity::Active);
        assert!(is_scope_active(child));
        assert_eq!(child_runs.get(), 2);
    });
}

#[test]
fn activate_top_down_and_deactivate_bottom_up_callback_ordering() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let parent = create_child_scope(ScopeId::ROOT).unwrap();
        let child_a = create_child_scope(parent).unwrap();
        let child_b = create_child_scope(parent).unwrap();
        let grandchild = create_child_scope(child_a).unwrap();

        let register = |scope: ScopeId, label_act: &'static str, label_deact: &'static str| {
            let log_a = Rc::clone(&log);
            let log_d = Rc::clone(&log);
            in_scope(scope, || {
                assert_eq!(current_scope_id(), scope);
                on_activate(move || log_a.borrow_mut().push(label_act));
                on_deactivate(move || log_d.borrow_mut().push(label_deact));
            });
        };

        register(parent, "act:parent", "deact:parent");
        register(child_a, "act:child_a", "deact:child_a");
        register(grandchild, "act:grandchild", "deact:grandchild");
        register(child_b, "act:child_b", "deact:child_b");

        // Suspend parent: bottom-up (descendants before parents).
        set_scope_activity(parent, ScopeActivity::Suspended);
        {
            let entries = log.borrow();
            let pos_parent = entries.iter().position(|&e| e == "deact:parent").unwrap();
            let pos_a = entries.iter().position(|&e| e == "deact:child_a").unwrap();
            let pos_b = entries.iter().position(|&e| e == "deact:child_b").unwrap();
            let pos_gc = entries.iter().position(|&e| e == "deact:grandchild").unwrap();
            assert!(pos_gc < pos_a, "grandchild must deactivate before child_a: {entries:?}");
            assert!(pos_a < pos_parent, "child_a must deactivate before parent: {entries:?}");
            assert!(pos_b < pos_parent, "child_b must deactivate before parent: {entries:?}");
        }

        log.borrow_mut().clear();

        // Reactivate parent: top-down (parents before descendants).
        set_scope_activity(parent, ScopeActivity::Active);
        {
            let entries = log.borrow();
            assert_eq!(
                *entries,
                vec!["act:parent", "act:child_a", "act:grandchild", "act:child_b"]
            );
        }
    });
}

#[test]
fn use_is_active_tracks_scope_activity_reactively() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        let child = create_child_scope(ScopeId::ROOT).unwrap();
        let active_sig = in_scope(child, use_is_active);
        let active_sig_2 = in_scope(child, use_is_active);
        assert_eq!(active_sig, active_sig_2);
        assert!(active_sig.get());

        // An external observer sees both suspend and reactivate transitions.
        let observed = Rc::new(RefCell::new(Vec::new()));
        let obs = Rc::clone(&observed);
        create_effect(move || {
            obs.borrow_mut().push(active_sig.get());
        });
        assert_eq!(*observed.borrow(), vec![true]);

        set_scope_activity(child, ScopeActivity::Suspended);
        assert!(!active_sig.get());
        assert_eq!(*observed.borrow(), vec![true, false]);

        set_scope_activity(child, ScopeActivity::Active);
        assert!(active_sig.get());
        assert_eq!(*observed.borrow(), vec![true, false, true]);

        dispose_scope(child);
        assert!(!is_scope_active(child));
    });
}
