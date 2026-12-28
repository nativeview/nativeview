use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_app_lifecycle::*;
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn foreground_background_transitions_dedupe_and_detach_on_drop() {
    let host = MemoryAppLifecycle::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let sub = host.subscribe_state(move |snap| {
        sink.lock().expect("lock").push((snap.state, snap.visibility));
    });

    host.set_state(AppState::Inactive, VisibilityState::Visible);
    host.set_state(AppState::Inactive, VisibilityState::Visible); // deduped
    host.set_state(AppState::Background, VisibilityState::Hidden);
    host.set_state(AppState::Active, VisibilityState::Visible);
    drop(sub);
    host.set_state(AppState::Background, VisibilityState::Hidden);

    assert_eq!(
        *seen.lock().expect("lock"),
        vec![
            (AppState::Active, VisibilityState::Visible),
            (AppState::Inactive, VisibilityState::Visible),
            (AppState::Background, VisibilityState::Hidden),
            (AppState::Active, VisibilityState::Visible),
        ]
    );
}

#[test]
fn pagehide_pageshow_persisted_bfcache_transitions() {
    let host = MemoryAppLifecycle::new();
    let transitions = Arc::new(Mutex::new(Vec::new()));
    let sink = transitions.clone();
    let _sub = host.subscribe_page_transition(move |ev| {
        sink.lock().expect("lock").push((ev.kind, ev.persisted));
    });

    host.emit_page_hide(true);
    let snap = host.state().expect("state");
    assert_eq!(snap.state, AppState::Suspended);
    assert_eq!(snap.visibility, VisibilityState::Hidden);
    assert!(snap.persisted);

    host.emit_page_show(true);
    let snap = host.state().expect("state");
    assert_eq!(snap.state, AppState::Active);
    assert_eq!(snap.visibility, VisibilityState::Visible);
    assert!(snap.persisted);

    host.emit_page_hide(false);
    let snap = host.state().expect("state");
    assert_eq!(snap.state, AppState::Detached);
    assert!(!snap.persisted);

    assert_eq!(
        *transitions.lock().expect("lock"),
        vec![
            (PageTransitionKind::PageHide, true),
            (PageTransitionKind::PageShow, true),
            (PageTransitionKind::PageHide, false),
        ]
    );
}

#[test]
fn unload_guard_raii_drop_and_direct_client_zero_leaks() {
    let host = Arc::new(MemoryAppLifecycle::new());
    let ops = box_app_lifecycle_host_ops(host.clone());
    let client =
        DirectAppLifecycleClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    {
        let g1 = UnloadGuard::register(host.clone(), "Draft invoice").expect("g1");
        let g2 = DirectUnloadGuard::register(&client, "Pending upload").expect("g2");
        assert_ne!(g1.id(), g2.id());
        let snap = client.state().expect("state");
        assert!(snap.has_unload_guard);
        assert_eq!(snap.active_guard_count, 2);
        assert!(g1.release().expect("release g1"));
        assert_eq!(client.state().expect("state").active_guard_count, 1);
    }

    let final_snap = client.state().expect("state");
    assert!(!final_snap.has_unload_guard);
    assert_eq!(final_snap.active_guard_count, 0);
    assert!(host.active_guards().is_empty());

    // Idempotent double-unregister returns false instead of failing.
    assert_eq!(client.unregister_unload_guard(999_999), Ok(false));
    assert_eq!(client.unregister_unload_guard(0), Err(NvModStatus::InvalidArg));
}

#[test]
fn background_task_lifecycle_and_unsupported_platform_noop() {
    let host = Arc::new(MemoryAppLifecycle::new());
    let ops = box_app_lifecycle_host_ops(host.clone());
    let client =
        DirectAppLifecycleClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let _sub = host.subscribe_background_task(move |ev| {
        sink.lock()
            .expect("lock")
            .push((ev.task_id.clone(), ev.execution_id, ev.expiring));
    });

    let req = BackgroundTaskRequest::processing("com.nativeview.app.sync", 60)
        .with_periodic_interval_secs(900)
        .with_requires_network(true)
        .with_requires_charging(false);
    assert_eq!(client.schedule_background_task(req), Ok(true));
    assert_eq!(host.scheduled_tasks().len(), 1);

    let exec_id = host
        .trigger_background_task("com.nativeview.app.sync")
        .expect("triggered");
    assert!(host.expire_background_task(exec_id));
    client
        .complete_background_task(exec_id, BackgroundTaskOutcome::Retry)
        .expect("complete");
    assert_eq!(
        host.completed_tasks(),
        vec![(
            exec_id,
            "com.nativeview.app.sync".to_owned(),
            BackgroundTaskOutcome::Retry,
        )]
    );
    assert_eq!(client.cancel_background_task("com.nativeview.app.sync"), Ok(true));
    assert_eq!(client.cancel_background_task("com.nativeview.app.sync"), Ok(false));

    // Web/desktop capability-reported no-op when supports_background_tasks == false.
    let web_like = Arc::new(MemoryAppLifecycle::with_capabilities(LifecycleCapabilities {
        supports_visibility: true,
        supports_page_transition: true,
        supports_before_unload: true,
        supports_background_tasks: false,
        supports_bfcache: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    }));
    let web_ops = box_app_lifecycle_host_ops(web_like);
    let web_client =
        DirectAppLifecycleClient::from_owned_ops(&web_ops, SurfaceToken::NULL).expect("web client");
    assert!(!web_client.capabilities().expect("caps").supports_background_tasks);
    assert_eq!(
        web_client.schedule_background_task(BackgroundTaskRequest::app_refresh("com.app.refresh", 0)),
        Ok(false)
    );
    assert_eq!(
        web_client.cancel_background_task("com.app.refresh"),
        Ok(false)
    );
}

#[test]
fn contract_rejects_malformed_inputs() {
    let host = Arc::new(MemoryAppLifecycle::new());
    let ops = box_app_lifecycle_host_ops(host);
    let client =
        DirectAppLifecycleClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    assert_eq!(
        client.register_unload_guard("bad\0reason"),
        Err(NvModStatus::InvalidArg)
    );
    let oversized = "a".repeat(MAX_UNLOAD_REASON_BYTES + 1);
    assert_eq!(
        client.register_unload_guard(&oversized),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.schedule_background_task(BackgroundTaskRequest::app_refresh("", 0)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.schedule_background_task(BackgroundTaskRequest::app_refresh("com..bad", 0)),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.schedule_background_task(
            BackgroundTaskRequest::app_refresh("com.app.too_fast", 0)
                .with_periodic_interval_secs(60)
        ),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.complete_background_task(0, BackgroundTaskOutcome::Completed),
        Err(NvModStatus::InvalidArg)
    );
}

#[test]
fn steady_state_reads_and_transitions_are_allocation_free() {
    let host = Arc::new(MemoryAppLifecycle::new());
    let ops = box_app_lifecycle_host_ops(host.clone());
    let client =
        DirectAppLifecycleClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("client");

    let observed = Arc::new(AtomicUsize::new(0));
    let counter = observed.clone();
    let _sub = host.subscribe_state(move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    });

    let (_, allocs) = count_allocs(|| {
        for _ in 0..128 {
            let _ = std::hint::black_box(client.state());
            let _ = std::hint::black_box(client.capabilities());
        }
        host.set_state(AppState::Background, VisibilityState::Hidden);
        host.set_state(AppState::Active, VisibilityState::Visible);
    });
    assert_eq!(allocs, 0);
    assert_eq!(observed.load(Ordering::Relaxed), 3);
}
