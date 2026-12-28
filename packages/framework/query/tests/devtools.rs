#![cfg(feature = "devtools")]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_query::{
    erased_query_client_with_clock, pack_query_handle_id, query_devtools_plugin, ManualClock,
    QueryClient, QueryClientConfig, QueryEntryState, QueryOptions, Shared,
};
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_rpc::{
    procedures, BoxFuture, CallReply, CborCodec, RawCall, RawReply, ReplyKind, RpcError,
    RpcStatus, Tag64, Transport, TransportError,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::has_live_text;
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

procedures! {
    query Users = "demo.v1.Users/List" (u64) -> u64, (),
        tags |id, sink| {
            sink.push(Tag64::of("users.list"));
            sink.push(Tag64::keyed("user", *id));
        };
}

struct MockTransport;
impl Transport for MockTransport {
    fn call_raw<'a>(&'a self, req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        Box::pin(async move {
            Ok(RawReply {
                http_status: 200,
                kind: ReplyKind::Ok,
                invalidated_tags: Vec::new(),
                invalidate_all: false,
                body: req.body,
            })
        })
    }
}

fn make_ctx(store: &NodeStore) -> PluginInspectContext<'_> {
    PluginInspectContext {
        store,
        viewport: Viewport::default(),
        selected_node: None,
        dark_mode: true,
    }
}

fn click_test_id(
    host: &mut ReactiveSurface,
    plugin: &mut dyn DevToolsPlugin,
    pctx: &PluginInspectContext<'_>,
    pending_ev: &Rc<RefCell<Option<PluginUiEvent>>>,
    frame_slot: &Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>>,
    test_id: &str,
    frame_num: u64,
) {
    let btn_local = host
        .store()
        .live_nodes()
        .find(|&id| host.store().try_row::<DebugId>(id).is_some_and(|d| d.test_id() == test_id));
    assert!(btn_local.is_some(), "mirrored test_id `{test_id}` not found");
    let Some(btn_local) = btn_local else {
        return;
    };

    let mut batch = EventBatchBuf::new();
    batch.push_press(
        SurfaceId::from_raw_or_null(1),
        btn_local,
        TimestampUs(frame_num * 10),
        4.0,
        4.0,
    );
    host.dispatch_events(batch.as_validated());

    let forwarded = pending_ev.borrow_mut().take();
    assert!(
        forwarded.is_some(),
        "expected forwarded PluginUiEvent for `{test_id}`"
    );
    let Some(forwarded) = forwarded else {
        return;
    };
    let delta = plugin
        .dispatch_ui_event(&forwarded, pctx)
        .expect("plugin dispatch_ui_event delta");
    assert!(!delta.reset);
    host.run_in_runtime(|| {
        frame_slot
            .get()
            .expect("frame signal initialized")
            .set(Some(delta));
    });
    host.reconcile(FrameId(frame_num));
}

#[test]
fn inspect_cache_classifies_all_five_states_and_metadata() {
    let clock = Shared::new(ManualClock::new(1_000));
    let client = QueryClient::with_clock(
        MockTransport,
        CborCodec::default(),
        clock.clone(),
        QueryClientConfig::default(),
    );
    let opts = QueryOptions::default().stale_time_ms(5_000).gc_time_ms(10_000);

    // 1. Pending entry (subscribed, never fetched).
    let h_pending = client.subscribe::<Users>(&1, opts).unwrap();

    // 2. Fetching entry (begin_fetch in flight).
    let h_fetching = client.subscribe::<Users>(&2, opts).unwrap();
    let (_ticket_fetching, _) = client.begin_fetch_for::<Users>(h_fetching).unwrap();

    // 3. Fresh entry (fetched + committed, plus optimistic layer).
    let h_fresh = client.subscribe::<Users>(&3, opts).unwrap();
    let (ticket_fresh, _) = client.begin_fetch_for::<Users>(h_fresh).unwrap();
    assert!(client.complete_fetch::<Users>(
        ticket_fresh,
        Ok(CallReply {
            value: 300,
            invalidated_tags: Vec::new(),
            invalidate_all: false,
            raw_body: bytes::Bytes::from_static(&[1]),
        }),
    ));
    let _opt_handle = client.apply_optimistic(|tx| {
        tx.update_query::<Users>(&3, |v| *v + 1).unwrap();
    });

    // 4. Error entry (fetch failed).
    let h_error = client.subscribe::<Users>(&4, opts).unwrap();
    let (ticket_err, _) = client.begin_fetch_for::<Users>(h_error).unwrap();
    assert!(client.complete_fetch::<Users>(
        ticket_err,
        Err(RpcError::Protocol {
            status: RpcStatus::Internal,
            message: "boom".into(),
        }),
    ));

    // 5. Stale entry (committed then explicitly invalidated).
    let h_stale = client.subscribe::<Users>(&5, opts).unwrap();
    let (ticket_stale, _) = client.begin_fetch_for::<Users>(h_stale).unwrap();
    assert!(client.complete_fetch::<Users>(
        ticket_stale,
        Ok(CallReply {
            value: 500,
            invalidated_tags: Vec::new(),
            invalidate_all: false,
            raw_body: bytes::Bytes::from_static(&[2]),
        }),
    ));
    client.invalidate_handles(&[h_stale]);

    clock.advance(250);

    let snap = client.inspect_cache();
    assert_eq!(snap.total, 5);
    assert_eq!(snap.pending, 1);
    assert_eq!(snap.fetching, 1);
    assert_eq!(snap.fresh, 1);
    assert_eq!(snap.error, 1);
    assert_eq!(snap.stale, 1);
    assert_eq!(snap.active, 5);

    let fresh_entry = snap
        .entries
        .iter()
        .find(|e| e.handle == h_fresh)
        .expect("fresh entry");
    assert_eq!(fresh_entry.procedure, "demo.v1.Users/List");
    assert_eq!(fresh_entry.state, QueryEntryState::Fresh);
    assert_eq!(fresh_entry.observers, 1);
    assert_eq!(fresh_entry.fetch_count, 1);
    assert_eq!(fresh_entry.optimistic_layers, 1);
    assert_eq!(fresh_entry.age_ms, 250);
    assert!(fresh_entry.tags.contains(&Tag64::of("users.list")));
    assert!(fresh_entry.tags.contains(&Tag64::keyed("user", 3)));

    let pending_entry = snap.entries.iter().find(|e| e.handle == h_pending).unwrap();
    assert_eq!(pending_entry.state, QueryEntryState::Pending);
    assert_eq!(pending_entry.fetch_count, 0);
}

#[test]
fn query_devtools_plugin_headless_and_ui_roundtrip() {
    let clock = Shared::new(ManualClock::new(2_000));
    let client = erased_query_client_with_clock(
        MockTransport,
        clock.clone(),
        QueryClientConfig::default(),
    );
    let opts = QueryOptions::default().stale_time_ms(60_000).gc_time_ms(1_000);

    let h1 = client.subscribe::<Users>(&10, opts).unwrap();
    client.set_query_data::<Users>(&10, 100).unwrap();

    let h2 = client.subscribe::<Users>(&20, opts).unwrap();
    client.set_query_data::<Users>(&20, 200).unwrap();

    // Inactive entry eligible for GC after advancing clock past gc_time_ms.
    let h_inactive = client.subscribe::<Users>(&30, opts).unwrap();
    client.set_query_data::<Users>(&30, 300).unwrap();
    client.unsubscribe(h_inactive);

    let mut plugin = query_devtools_plugin(client.clone());
    let meta = plugin.meta();
    assert_eq!(meta.id, "nv.query");
    assert_eq!(meta.title, "Query");
    assert_eq!(meta.category, "state");
    assert!(meta.has_ui);
    assert!(meta.actions.iter().any(|a| a.name == "invalidate_all"));
    assert!(meta.actions.iter().any(|a| a.name == "invalidate_tag"));
    assert!(meta.actions.iter().any(|a| a.name == "gc_sweep"));

    let inspected = NodeStore::new();
    let pctx = make_ctx(&inspected);

    let snap = plugin.snapshot(&pctx);
    assert_eq!(snap.get("total"), Some(&PluginValue::Int(3)));
    assert_eq!(snap.get("fresh"), Some(&PluginValue::Int(3)));
    assert_eq!(snap.get("stale"), Some(&PluginValue::Int(0)));

    // Mount UI into mirrored host surface via PluginSurfaceView.
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("query-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    assert!(has_live_text(host.store(), "Total: 3"));
    assert!(has_live_text(host.store(), "Fresh: 3"));
    assert!(has_live_text(host.store(), "Stale: 0"));

    // 1. Click per-entry 1-click Invalidate button for h1!
    let h1_btn_id = format!("nv-query-invalidate-{}", pack_query_handle_id(h1));
    click_test_id(&mut host, &mut plugin, &pctx, &pending_ev, &frame_slot, &h1_btn_id, 2);
    assert!(client.read::<Users>(h1).is_invalidated);
    assert!(!client.read::<Users>(h2).is_invalidated);
    assert!(has_live_text(host.store(), "Fresh: 2"));
    assert!(has_live_text(host.store(), "Stale: 1"));

    // 2. Click Invalidate All button in mirrored UI!
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-query-invalidate-all",
        3,
    );
    assert!(client.read::<Users>(h2).is_invalidated);
    assert!(has_live_text(host.store(), "Fresh: 0"));
    assert!(has_live_text(host.store(), "Stale: 3"));

    // 3. Advance clock past gc_time_ms and click GC Sweep button in mirrored UI!
    clock.advance(2_000);
    click_test_id(
        &mut host,
        &mut plugin,
        &pctx,
        &pending_ev,
        &frame_slot,
        "nv-query-gc-sweep",
        4,
    );
    assert_eq!(client.live_slot_count(), 2);
    assert!(has_live_text(host.store(), "Total: 2"));

    // 4. Re-seed fresh data, then test headless `invalidate_tag` (by static tag name AND hex) and `gc_sweep`.
    client.set_query_data::<Users>(&10, 101).unwrap();
    client.set_query_data::<Users>(&20, 202).unwrap();
    assert!(!client.read::<Users>(h1).is_invalidated);
    assert!(!client.read::<Users>(h2).is_invalidated);

    // Invalidate only user 10 via hex Tag64.
    let user10_tag = Tag64::keyed("user", 10).to_string();
    let res = plugin
        .invoke("invalidate_tag", &[("tag".into(), PluginValue::str(user10_tag))], &pctx)
        .expect("invalidate_tag hex");
    assert_eq!(res.get("active_invalidated"), Some(&PluginValue::Int(1)));
    assert!(client.read::<Users>(h1).is_invalidated);
    assert!(!client.read::<Users>(h2).is_invalidated);

    // Invalidate remaining via static tag name "users.list".
    let res_all = plugin
        .invoke(
            "invalidate_tag",
            &[("tag".into(), PluginValue::str("users.list"))],
            &pctx,
        )
        .expect("invalidate_tag static name");
    assert_eq!(res_all.get("active_invalidated"), Some(&PluginValue::Int(2)));
    assert!(client.read::<Users>(h2).is_invalidated);

    // Re-seed and test headless `invalidate_entry`, time-based staleness, and error handling.
    client.set_query_data::<Users>(&10, 102).unwrap();
    assert!(!client.read::<Users>(h1).is_invalidated);
    let inv_one = plugin
        .invoke(
            "invalidate_entry",
            &[("handle_id".into(), PluginValue::Int(pack_query_handle_id(h1) as i64))],
            &pctx,
        )
        .expect("invalidate_entry");
    assert_eq!(inv_one.get("invalidated"), Some(&PluginValue::Bool(true)));
    assert!(client.read::<Users>(h1).is_invalidated);

    // Time-based staleness: re-seed h2 with 60s stale time and advance clock past 60s.
    client.set_query_data::<Users>(&20, 203).unwrap();
    assert_eq!(
        client
            .inspect_entries()
            .into_iter()
            .find(|e| e.handle == h2)
            .unwrap()
            .state,
        QueryEntryState::Fresh
    );
    clock.advance(65_000);
    assert_eq!(
        client
            .inspect_entries()
            .into_iter()
            .find(|e| e.handle == h2)
            .unwrap()
            .state,
        QueryEntryState::Stale
    );

    // Invalid headless args return descriptive errors.
    assert!(plugin.invoke("invalidate_tag", &[("tag".into(), PluginValue::str("0xzzzz"))], &pctx).is_err());
    assert!(plugin.invoke("gc_sweep", &[("max_steps".into(), PluginValue::Int(-1))], &pctx).is_err());
    assert!(plugin.invoke("unknown", &[], &pctx).is_err());
}
