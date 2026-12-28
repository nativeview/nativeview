//! End-to-end cross-tab `ClearAll` remote session-reset tests for `nativeview-query-view`:
//! - Tab A `bridge_a.reset_session()` -> Tab B clears `EntityStore`, detaches `RealtimeBridge`,
//!   and runs `on_remote_clear(epoch)` BEFORE `use_query_enabled` re-evaluates so **0 refetches**
//!   fire in Tab B under both `FlushMode::Manual` and `FlushMode::Auto`.
//! - `bridge_a.reset_session_local()` wipes Tab A without broadcasting to Tab B.
//! - Stale/superseded remote-clear epochs and post-unmount `ClearAll` deliveries are safe no-ops
//!   with zero leaks and zero panics.

mod races_and_ordering;

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_query::{
    default_tag_decoder, Clock, Entity, EntityId, EntityStore, ManualClock, MemoryBroadcastBus,
    MemoryRealtimeSource, QueryClientConfig, QueryOptions, RealtimeBridgeConfig,
    RealtimeConnectionState, Shared,
};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{FlushMode, Signal};
use nativeview_view::{ReactiveSurface, Show, Text};

use crate::common::{pump_settled, ControlledTransport, GetItem};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SessionDoc {
    pub(super) id: String,
    pub(super) label: String,
}

impl Entity for SessionDoc {
    const TABLE: &'static str = "session_docs";

    fn entity_id(&self) -> EntityId {
        EntityId::new(self.id.clone())
    }
}

fn assert_cross_tab_clear_all_prevents_refetch_storm(flush_mode: FlushMode) {
    let clock: Shared<dyn Clock> = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let transport_a = ControlledTransport::new(false);
    let transport_b = ControlledTransport::new(false);
    let client_a = erased_query_client_with_clock(
        transport_a.clone(),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let client_b = erased_query_client_with_clock(
        transport_b.clone(),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 101);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 202);

    let entities_a = EntityStore::with_clock(client_a.clock());
    let entities_b = EntityStore::with_clock(client_b.clock());
    entities_a.upsert(SessionDoc {
        id: "doc-a".into(),
        label: "Tab A".into(),
    });
    entities_b.upsert(SessionDoc {
        id: "doc-b".into(),
        label: "Tab B".into(),
    });

    let rt_source_b = Shared::new(MemoryRealtimeSource::new());
    let rt_src_mount: Shared<dyn RealtimeSource> = rt_source_b.clone();
    let bridge_a_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let bridge_b_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let query_b_slot: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let rt_hook_b_slot: Rc<RefCell<Option<UseRealtime>>> = Rc::new(RefCell::new(None));
    let auth_b_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let remote_epochs_a: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let remote_epochs_b: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let saw_cleaned_in_cb: Rc<RefCell<bool>> = Rc::new(RefCell::new(false));

    // Mount Tab A.
    let (ba_cap, ea_cap) = (Rc::clone(&bridge_a_slot), Rc::clone(&remote_epochs_a));
    let (ca_mount, ent_a_mount) = (client_a.clone(), entities_a.clone());
    let mut surface_a = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(ca_mount, move || {
            *ba_cap.borrow_mut() = Some(use_query_bridge());
            Text("tab-a")
        })
        .entity_store(ent_a_mount)
        .on_remote_clear(move |ep| ea_cap.borrow_mut().push(ep))
    });
    surface_a.runtime().set_flush_mode(flush_mode);

    // Mount Tab B with auth-gated `use_query_enabled`, `EntityStore`, and `RealtimeBridge`.
    let (bb_cap, qb_cap, rtb_cap, auth_cap, eb_cap, clean_cap) = (
        Rc::clone(&bridge_b_slot),
        Rc::clone(&query_b_slot),
        Rc::clone(&rt_hook_b_slot),
        Rc::clone(&auth_b_slot),
        Rc::clone(&remote_epochs_b),
        Rc::clone(&saw_cleaned_in_cb),
    );
    let (cb_mount, ent_b_mount, ent_b_check) =
        (client_b.clone(), entities_b.clone(), entities_b.clone());
    let mut surface_b = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let auth_cap_cb = Rc::clone(&auth_cap);
        let bb_cap_cb = Rc::clone(&bb_cap);
        QueryClientProvider::new(cb_mount, move || {
            let auth_enabled = Signal::new(true);
            *auth_cap.borrow_mut() = Some(auth_enabled);
            let br = use_query_bridge();
            *bb_cap.borrow_mut() = Some(br);
            let q = use_query_enabled::<GetItem, _>(
                1u64,
                auth_enabled,
                QueryOptions::default().stale_time_ms(60_000),
            );
            *qb_cap.borrow_mut() = Some(q);
            *rtb_cap.borrow_mut() = Some(use_realtime());
            Text(move || {
                q.data()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "signed-out".into())
            })
        })
        .entity_store(ent_b_mount)
        .realtime(
            rt_src_mount,
            default_tag_decoder(),
            RealtimeBridgeConfig::default(),
        )
        .on_remote_clear(move |ep| {
            // EntityStore must already be cleared and RealtimeBridge already detached BEFORE
            // `on_remote_clear` executes.
            let rt_detached = bb_cap_cb
                .borrow()
                .as_ref()
                .is_some_and(|b| b.realtime().is_none());
            *clean_cap.borrow_mut() = ent_b_check.is_empty() && rt_detached;
            eb_cap.borrow_mut().push(ep);
            if let Some(sig) = *auth_cap_cb.borrow() {
                sig.set(false);
            }
        })
    });
    surface_b.runtime().set_flush_mode(flush_mode);

    let (mut frame_a, mut frame_b) = (0u64, 0u64);
    pump_settled(&mut surface_a, &mut frame_a);
    pump_settled(&mut surface_b, &mut frame_b);
    rt_source_b.set_state(RealtimeConnectionState::Connected);
    pump_settled(&mut surface_b, &mut frame_b);

    let bridge_a = bridge_a_slot.borrow().clone().expect("bridge_a");
    let bridge_b = bridge_b_slot.borrow().clone().expect("bridge_b");
    let query_b = query_b_slot.borrow().expect("query_b");
    let rt_hook_b = rt_hook_b_slot.borrow().expect("rt_hook_b");

    // Verify Tab B initial active session state.
    assert_eq!(transport_b.call_count(), 1);
    assert_eq!(
        surface_b.run_in_runtime(|| query_b.data().expect("query_b data").name.clone()),
        "Item#1v0"
    );
    assert_eq!(entities_b.len(), 1);
    assert!(bridge_b.realtime().is_some());
    assert_eq!(
        surface_b.run_in_runtime(|| rt_hook_b.state()),
        RealtimeConnectionState::Connected
    );

    // Tab A resets session -> broadcasts `ClearAll` -> Tab B clears EntityStore, detaches
    // RealtimeBridge, invokes `on_remote_clear(epoch)` flipping `auth_enabled = false`, and
    // fires ZERO refetches!
    surface_a.run_in_runtime(|| bridge_a.reset_session());
    pump_settled(&mut surface_a, &mut frame_a);
    pump_settled(&mut surface_b, &mut frame_b);

    assert!(
        remote_epochs_a.borrow().is_empty(),
        "originating Tab A must never invoke its own on_remote_clear"
    );
    assert_eq!(
        remote_epochs_b.borrow().as_slice(),
        &[client_b.clear_epoch()],
        "Tab B must invoke on_remote_clear exactly once with the new clear_epoch"
    );
    assert!(
        *saw_cleaned_in_cb.borrow(),
        "EntityStore must be empty and RealtimeBridge detached before on_remote_clear runs"
    );
    assert_eq!(
        transport_b.call_count(),
        1,
        "0 refetches may fire in Tab B when on_remote_clear disables auth_enabled ({flush_mode:?})"
    );
    assert!(surface_b.run_in_runtime(|| query_b.data().is_none()));
    assert!(entities_b.is_empty());
    assert!(bridge_b.realtime().is_none());
    assert_eq!(
        surface_b.run_in_runtime(|| rt_hook_b.state()),
        RealtimeConnectionState::Disconnected
    );

    // Extra flushes must not re-fire `on_remote_clear` for the already-handled epoch.
    surface_b.run_in_runtime(|| {
        let _ = bridge_b.flush_dirty_slots();
    });
    assert_eq!(remote_epochs_b.borrow().len(), 1);

    // Re-enabling auth after signing back in cleanly triggers a fresh fetch for the new session.
    surface_b.run_in_runtime(|| auth_b_slot.borrow().expect("auth").set(true));
    pump_settled(&mut surface_b, &mut frame_b);
    assert_eq!(transport_b.call_count(), 2);
    assert!(surface_b.run_in_runtime(|| query_b.data().is_some()));
}

#[test]
fn cross_tab_clear_all_manual_flush_clears_session_with_zero_refetches() {
    assert_cross_tab_clear_all_prevents_refetch_storm(FlushMode::Manual);
}

#[test]
fn cross_tab_clear_all_auto_flush_clears_session_with_zero_refetches() {
    assert_cross_tab_clear_all_prevents_refetch_storm(FlushMode::Auto);
}

#[test]
fn reset_session_local_stale_epochs_default_cleanup_and_provider_unmount_are_safe() {
    let clock: Shared<dyn Clock> = Shared::new(ManualClock::new(10_000));
    let bus = Shared::new(MemoryBroadcastBus::new());

    let client_a = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let client_b = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_a = client_a.attach_sync_with_sender_id(Shared::clone(&bus), 301);
    let _sync_b = client_b.attach_sync_with_sender_id(Shared::clone(&bus), 402);

    let entities_a = EntityStore::with_clock(client_a.clock());
    let entities_b = EntityStore::with_clock(client_b.clock());
    entities_a.upsert(SessionDoc {
        id: "a1".into(),
        label: "A".into(),
    });
    entities_b.upsert(SessionDoc {
        id: "b1".into(),
        label: "B".into(),
    });

    let bridge_a_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let bridge_b_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let show_b_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let epochs_b: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));

    let ba_cap = Rc::clone(&bridge_a_slot);
    let (ca_mount, ea_mount) = (client_a.clone(), entities_a.clone());
    let mut surface_a = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(ca_mount, move || {
            *ba_cap.borrow_mut() = Some(use_query_bridge());
            Text("tab-a")
        })
        .entity_store(ea_mount)
    });

    let (bb_cap, show_cap, ep_cap) = (
        Rc::clone(&bridge_b_slot),
        Rc::clone(&show_b_slot),
        Rc::clone(&epochs_b),
    );
    let (cb_mount, eb_mount) = (client_b.clone(), entities_b.clone());
    let rt_src_b: Shared<dyn RealtimeSource> = Shared::new(MemoryRealtimeSource::new());
    let mut surface_b = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *show_cap.borrow_mut() = Some(show);
        Show::new(show, move || {
            let bb_inner = Rc::clone(&bb_cap);
            let ep_inner = Rc::clone(&ep_cap);
            QueryClientProvider::new(cb_mount.clone(), move || {
                *bb_inner.borrow_mut() = Some(use_query_bridge());
                Text("tab-b")
            })
            .entity_store(eb_mount.clone())
            .realtime(
                Shared::clone(&rt_src_b),
                default_tag_decoder(),
                RealtimeBridgeConfig::default(),
            )
            .on_remote_clear(move |ep| ep_inner.borrow_mut().push(ep))
        })
    });

    let (mut fa, mut fb) = (0u64, 0u64);
    pump_settled(&mut surface_a, &mut fa);
    pump_settled(&mut surface_b, &mut fb);

    let bridge_a = bridge_a_slot.borrow().clone().expect("bridge_a");
    let bridge_b = bridge_b_slot.borrow().clone().expect("bridge_b");

    // 1. `reset_session_local()` on Tab A clears ONLY Tab A — zero broadcast to Tab B.
    let sent_before = bus.sent_count();
    surface_a.run_in_runtime(|| bridge_a.reset_session_local());
    pump_settled(&mut surface_a, &mut fa);
    pump_settled(&mut surface_b, &mut fb);
    assert_eq!(bus.sent_count(), sent_before);
    assert!(entities_a.is_empty());
    assert_eq!(entities_b.len(), 1);
    assert!(bridge_b.realtime().is_some());
    assert!(epochs_b.borrow().is_empty());

    // 2. Stale remote clear: remote `ClearAll` arrives on Tab B (epoch 1), then Tab B runs
    //    `reset_session_local()` (epoch 2) BEFORE flushing -> stale epoch 1 must NOT fire
    //    `on_remote_clear(1)`.
    surface_a.run_in_runtime(|| bridge_a.reset_session());
    assert_eq!(client_b.clear_epoch(), 1);
    surface_b.run_in_runtime(|| bridge_b.reset_session_local());
    assert_eq!(client_b.clear_epoch(), 2);
    pump_settled(&mut surface_b, &mut fb);
    assert!(
        epochs_b.borrow().is_empty(),
        "stale remote clear superseded by reset_session_local must not invoke on_remote_clear"
    );

    // 3. Provider unmount cleanly detaches `remote_clear_callback`: late `ClearAll` from Tab A
    //    causes zero panics and zero callback invocations; post-unmount `reset_session_local` is
    //    an inert no-op.
    surface_b.run_in_runtime(|| show_b_slot.borrow().expect("show").set(false));
    pump_settled(&mut surface_b, &mut fb);

    let epoch_before_noop = client_b.clear_epoch();
    surface_b.run_in_runtime(|| bridge_b.reset_session_local());
    assert_eq!(client_b.clear_epoch(), epoch_before_noop);

    surface_a.run_in_runtime(|| bridge_a.reset_session());
    assert_eq!(client_b.clear_epoch(), epoch_before_noop + 1);
    assert!(
        epochs_b.borrow().is_empty(),
        "unmounted provider must never invoke on_remote_clear on late ClearAll"
    );

    // 4. Even WITHOUT `.on_remote_clear(...)`, remote `ClearAll` still clears `EntityStore` and
    //    detaches `RealtimeBridge` on a mounted provider.
    let client_c = erased_query_client_with_clock(
        ControlledTransport::new(false),
        Shared::clone(&clock),
        QueryClientConfig::default(),
    );
    let _sync_c = client_c.attach_sync_with_sender_id(Shared::clone(&bus), 503);
    let entities_c = EntityStore::with_clock(client_c.clock());
    entities_c.upsert(SessionDoc {
        id: "c1".into(),
        label: "C".into(),
    });
    let bridge_c_slot: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let bc_cap = Rc::clone(&bridge_c_slot);
    let (cc_mount, ec_mount) = (client_c.clone(), entities_c.clone());
    let rt_src_c = Shared::new(MemoryRealtimeSource::new());
    let mut surface_c = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(cc_mount, move || {
            *bc_cap.borrow_mut() = Some(use_query_bridge());
            Text("tab-c")
        })
        .entity_store(ec_mount)
        .realtime(
            rt_src_c,
            default_tag_decoder(),
            RealtimeBridgeConfig::default(),
        )
    });
    let mut fc = 0u64;
    pump_settled(&mut surface_c, &mut fc);
    let bridge_c = bridge_c_slot.borrow().clone().expect("bridge_c");
    assert_eq!(entities_c.len(), 1);
    assert!(bridge_c.realtime().is_some());

    surface_a.run_in_runtime(|| bridge_a.reset_session());
    pump_settled(&mut surface_c, &mut fc);
    assert!(entities_c.is_empty());
    assert!(bridge_c.realtime().is_none());
}
