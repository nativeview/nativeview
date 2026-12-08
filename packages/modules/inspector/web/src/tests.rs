use super::*;
use nativeview_engine::StoreBackend;
use nativeview_store::ChangeSet;
use nativeview_tables::tables::register_core_tables;

#[test]
fn reenable_after_hud_close_replaces_stale_inspector_state() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let child = {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        let n = tx.create();
        tx.edit::<Visual>(n).opacity(0.5);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut backend = WebBackend::new();
    backend.commit(&store, &changes).expect("initial commit");
    backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
    assert_eq!(backend.inspector_flags(), InspectorFlags::ALL);
    assert_eq!(backend.inspector_state().expect("active").sc_candidates, vec![child]);

    // Mutate child so cumulative heat > 0 on the current inspector box.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(child).opacity(0.6);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("second commit");
    assert!(
        backend
            .inspector_state()
            .expect("active")
            .heat
            .heat_of(child)
            .is_some_and(|h| h.dirty_commits > 0)
    );

    // Simulate HUD `×` click clearing shared `flags` BEFORE deferred `on_close` drops the box.
    backend
        .inspector_state()
        .expect("box still allocated before microtask")
        .flags
        .set(InspectorFlags::NONE);
    assert_eq!(backend.inspector_flags(), InspectorFlags::NONE);

    // Re-enabling immediately must drop the stale box and allocate a fresh inspector state.
    backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
    let fresh = backend.inspector_state().expect("fresh inspector state");
    assert_eq!(fresh.flags(), InspectorFlags::ALL);
    assert!(fresh.heat.heat_of(child).is_none(), "stale heat must be dropped on re-enable");
    assert_eq!(fresh.sc_candidates, vec![child]);
}

#[test]
fn dropped_backend_prunes_hooks_without_leaking_or_aba_rebinding() {
    let close_token = Rc::new(Cell::new(0usize));
    let flags_token = Rc::new(Cell::new(0usize));

    // 1. Drop a WebBackend with active inspector and registered hooks without clearing them.
    let id1 = {
        let mut backend = WebBackend::new();
        let id = backend.instance_id();
        let ct = Rc::clone(&close_token);
        let ft = Rc::clone(&flags_token);
        backend.set_inspector_on_close(Some(Rc::new(move || ct.set(ct.get() + 1))));
        backend.set_inspector_on_flags_change(Some(Rc::new(move |_| ft.set(ft.get() + 1))));
        backend.set_inspector_flags(InspectorFlags::ALL);
        assert!(Rc::strong_count(&close_token) > 1);
        assert!(Rc::strong_count(&flags_token) > 1);
        // Toggling off while alive preserves hooks for re-enabling on the same backend.
        backend.set_inspector_flags(InspectorFlags::NONE);
        backend.set_inspector_flags(InspectorFlags::BOX_MODEL);
        assert!(backend.inspector_state().expect("re-enabled").on_close.is_some());
        assert!(backend.inspector_state().expect("re-enabled").on_flags_change.is_some());
        id
    };
    // WebInspectorState::drop ran after WebBackend::liveness dropped -> immediately pruned.
    assert_eq!(Rc::strong_count(&close_token), 1, "active-inspector backend drop must free on_close");
    assert_eq!(
        Rc::strong_count(&flags_token),
        1,
        "active-inspector backend drop must free on_flags_change"
    );
    assert!(lookup_hooks(id1).on_close.is_none());

    // 2. Drop a WebBackend with NO active inspector overlay (only registered hooks) without clearing.
    let id2 = {
        let mut backend = WebBackend::new();
        let id = backend.instance_id();
        assert_ne!(id, id1);
        let ct = Rc::clone(&close_token);
        let ft = Rc::clone(&flags_token);
        backend.set_inspector_on_close(Some(Rc::new(move || ct.set(ct.get() + 1))));
        backend.set_inspector_on_flags_change(Some(Rc::new(move |_| ft.set(ft.get() + 1))));
        assert_eq!(Rc::strong_count(&close_token), 2);
        id
    };

    // Allocate fresh WebBackends (exercising potential heap address reuse) and enable inspector.
    for _ in 0..8 {
        let mut next = WebBackend::new();
        assert!(next.instance_id() > id2, "instance_id must be strictly monotonic");
        next.set_inspector_flags(InspectorFlags::ALL);
        let state = next.inspector_state().expect("inspector active");
        assert!(state.on_close.is_none(), "stale on_close must never bind to a new WebBackend");
        assert!(
            state.on_flags_change.is_none(),
            "stale on_flags_change must never bind to a new WebBackend"
        );
    }
    assert_eq!(Rc::strong_count(&close_token), 1, "dead hooks must be pruned on lookup/update");
    assert_eq!(Rc::strong_count(&flags_token), 1, "dead hooks must be pruned on lookup/update");
    assert_eq!(close_token.get(), 0);
    assert_eq!(flags_token.get(), 0);
}
