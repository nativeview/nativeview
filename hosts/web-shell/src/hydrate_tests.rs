//! Unit tests for Progressive & Island DOM Hydration (`IslandTrigger`,
//! `IslandHydrationScheduler`, event capture + replay, and Studio Workspace SSR byte reduction).

use nativeview_tables::TestIdExt;
use nativeview_abi::{NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::{
    pre_hydration_replay_script_tag, snapshot_bootstrap_script_tag, CapturedPreHydrationEvent,
    MemorySnapshotStorage, ReplayScope, SnapshotApp, WebBackend, WebSnapshotStore,
    PAGE_MOUNT_ID, SNAPSHOT_BOOTSTRAP_MAX_BYTES,
};
use nativeview_tables::tables::register_core_tables;
use nativeview_engine::Viewport;
use nativeview_example_kitchen_sink_app::{KITCHEN_SINK_STATE_MAGIC, KITCHEN_SINK_STATE_VERSION};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_studio_workspace_app::{STUDIO_SNAPSHOT_SCHEMA_VERSION, WORKSPACE_SNAPSHOT_MAGIC};
use nativeview_web_html::{register_web_html_tables, HtmlDataAttrs};

use nativeview_island::{CapturedInteraction, IslandHydrationScheduler, IslandTrigger};
use crate::session::{WebAppSession, WebAppSessionExt};

fn discover_from_store(store: &NodeStore) -> IslandHydrationScheduler {
    let mut nodes: Vec<NodeId> = store.live_nodes().collect();
    nodes.sort_by_key(|id| id.raw());
    IslandHydrationScheduler::discover_from_attrs(nodes.into_iter().filter_map(|id| {
        let rid = store.try_row::<HtmlDataAttrs>(id)?.entries();
        let attrs = store.resource::<nativeview_web_html::DataAttrList>(rid)?;
        Some((id, attrs.iter()))
    }))
}

#[test]
fn hydrate_trigger_parses_all_modes_and_aliases() {
    assert_eq!(IslandTrigger::parse("load"), Some(IslandTrigger::Load));
    assert_eq!(IslandTrigger::parse("EAGER"), Some(IslandTrigger::Load));
    assert_eq!(
        IslandTrigger::parse("visible"),
        Some(IslandTrigger::Visible)
    );
    assert_eq!(
        IslandTrigger::parse("viewport"),
        Some(IslandTrigger::Visible)
    );
    assert_eq!(
        IslandTrigger::parse("interaction"),
        Some(IslandTrigger::Interaction)
    );
    assert_eq!(
        IslandTrigger::parse("event"),
        Some(IslandTrigger::Interaction)
    );
    assert_eq!(IslandTrigger::parse("idle"), Some(IslandTrigger::Idle));
    assert_eq!(IslandTrigger::parse("unknown"), None);
}

#[test]
fn island_scheduler_discovers_all_four_triggers_and_replays_interactions() {
    register_core_tables();
    register_web_html_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let root = NodeId::ROOT;
        let _ = tx.create_at(root);
        let mut children = Vec::new();
        for (id, name, trigger) in [
            (2u32, "hero-island", Some("load")),
            (3, "chart-island", Some("visible")),
            (4, "search-island", Some("interaction")),
            (5, "analytics-island", Some("idle")),
            (6, "default-load-island", None),
        ] {
            let nid = NodeId::new(id, 0);
            let _ = tx.create_at(nid);
            children.push(nid);
            let mut pairs = vec![("data-nv-island".to_owned(), name.to_owned())];
            if let Some(tr) = trigger {
                pairs.push(("data-nv-hydrate".to_owned(), tr.to_owned()));
            }
            tx.set_resource(
                nid,
                HtmlDataAttrs::ENTRIES,
                Some(&nativeview_web_html::DataAttrList::from_pairs(pairs)),
            );
        }
        tx.set_children(root, &children);
        tx.commit_into(&mut changes);
    }

    let mut sched = discover_from_store(&store);
    assert_eq!(sched.islands().len(), 5);
    assert_eq!(sched.pending_count(), 5);
    assert_eq!(sched.hydrated_count(), 0);

    // 1. Load trigger hydrates only Load islands (including default trigger).
    let loaded = sched.on_load();
    assert_eq!(loaded, vec!["hero-island", "default-load-island"]);
    assert!(sched.is_hydrated("hero-island"));
    assert!(sched.is_hydrated("default-load-island"));
    assert!(!sched.is_hydrated("chart-island"));
    assert!(!sched.is_hydrated("search-island"));
    assert!(!sched.is_hydrated("analytics-island"));
    assert!(sched.on_load().is_empty());

    // 2. Visible trigger hydrates only on intersection of the matching Visible island.
    assert!(!sched.on_visible("search-island"));
    assert!(sched.on_visible("chart-island"));
    assert!(sched.is_hydrated("chart-island"));
    assert!(!sched.on_visible("chart-island"));

    // 3. Interaction trigger captures first event + replays all queued interactions in order.
    let pre_focus = CapturedInteraction {
        island_id: "search-island".into(),
        event_type: "focusin".into(),
        target_node_id: Some(NodeId::new(4, 0)),
        client_x: 0,
        client_y: 0,
        key: None,
    };
    assert!(sched.queue_interaction(pre_focus.clone()));
    let click = CapturedInteraction {
        island_id: "search-island".into(),
        event_type: "click".into(),
        target_node_id: Some(NodeId::new(4, 0)),
        client_x: 120,
        client_y: 44,
        key: None,
    };
    let replays = sched
        .on_interaction(click.clone())
        .expect("first interaction must hydrate and return replay queue");
    assert_eq!(replays, vec![pre_focus, click.clone()]);
    assert!(sched.is_hydrated("search-island"));
    assert!(sched.on_interaction(click).is_none());

    // 4. Idle trigger hydrates remaining Idle islands.
    let idle = sched.on_idle();
    assert_eq!(idle, vec!["analytics-island"]);
    assert_eq!(sched.pending_count(), 0);
    assert_eq!(sched.hydrated_count(), 5);
}

#[test]
fn studio_workspace_frame0_ssr_achieves_massive_css_reduction_and_zero_mismatch_hydration() {
    let vp = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    let mut server = WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), vp);
    server.render_initial().unwrap();

    let ssr = server.render_ssr();
    assert!(
        ssr.rule_hashes.len() < server.node_count(),
        "structural rule deduplication should yield fewer rules ({}) than nodes ({})",
        ssr.rule_hashes.len(),
        server.node_count()
    );

    // Zero-flicker hydration over Studio Frame 0 must produce 0 mismatches & 0 duplicate rules.
    let mut client =
        WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::hydrate_from_ssr(&ssr), vp);
    client.render_initial().unwrap();
    let report = client.backend().hydration_report();
    assert!(report.hydrated);
    assert!(
        report.mismatches.is_empty(),
        "expected 0 Studio hydration mismatches, got {:?}",
        report.mismatches
    );
    assert_eq!(report.replaced_nodes, 0);
    assert_eq!(report.adopted_nodes as usize, client.node_count());
    assert_eq!(report.reused_css_rules as usize, ssr.rule_hashes.len());
}

#[test]
fn web_shell_index_html_embeds_snapshot_boot_and_replay_scripts_within_budget_and_in_order() {
    let html = include_str!("../index.html");
    let boot = snapshot_bootstrap_script_tag(PAGE_MOUNT_ID, SnapshotApp::FromMountAttributes);
    let replay = pre_hydration_replay_script_tag(PAGE_MOUNT_ID, ReplayScope::Page);
    assert!(boot.len() < SNAPSHOT_BOOTSTRAP_MAX_BYTES, "{} B", boot.len());
    // The host page picks the app; the backend's boot script only reads the mount attributes.
    let expected_app_select = format!(
        "a.dataset.nvSchema=p==\"kitchen-sink\"?{KITCHEN_SINK_STATE_VERSION}:{STUDIO_SNAPSHOT_SCHEMA_VERSION}"
    );
    let main_close = html
        .find("</main>")
        .expect("hosts/web-shell/index.html must contain </main>");
    let select_pos = html
        .find(&expected_app_select)
        .expect("index.html app select must match KITCHEN_SINK_STATE_VERSION / STUDIO_SNAPSHOT_SCHEMA_VERSION");
    let snap_pos = html
        .find(&boot)
        .expect("hosts/web-shell/index.html must embed the generated snapshot boot script verbatim");
    let replay_pos = html
        .find(&replay)
        .expect("hosts/web-shell/index.html must embed the generated replay script verbatim");
    let module_pos = html
        .find("<script type=\"module\">")
        .expect("hosts/web-shell/index.html must contain <script type=\"module\">");
    assert!(
        main_close < select_pos
            && select_pos < snap_pos
            && snap_pos < replay_pos
            && replay_pos < module_pos,
        "bootstrap scripts must execute right after </main> and strictly before <script type=\"module\">"
    );
    assert!(
        html.contains("data-testid=\"shell-reset-btn\""),
        "hosts/web-shell/index.html must expose a Reset workspace control"
    );
}

#[test]
fn mutated_studio_canonical_snapshot_roundtrips_with_zero_mismatch_hydration_and_replay() {
    let vp = Viewport {
        width: 1280.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    let mut session1 = WebAppSession::new_studio_workspace(SurfaceId::ROOT, WebBackend::new(), vp);
    session1.render_initial().unwrap();

    // 1. Toggle AET-101 status -> Done (2)
    let status_btn = session1.store().find_by_test_id("task-status-1")
        .expect("task-status-1 present on initial Board");
    session1.backend_mut().with_pending_events(|evs| {
        evs.push_press(SurfaceId::ROOT, status_btn, TimestampUs(1), 10.0, 10.0);
    });
    session1.pump_events().unwrap();
    assert!(session1.render_html().contains("Done (2)"));

    // 2. Switch active view to Docs (`nav-docs`)
    let docs_btn = session1.store().find_by_test_id("nav-docs")
        .expect("nav-docs present in sidebar");
    session1.backend_mut().with_pending_events(|evs| {
        evs.push_press(SurfaceId::ROOT, docs_btn, TimestampUs(2), 10.0, 10.0);
    });
    session1.pump_events().unwrap();
    assert!(session1.render_html().contains("RFC-042: Zero-Copy NvSceneView"));

    // 3. Persist canonical Frame-0 snapshot + binary WorkspaceState into WebSnapshotStore.
    let (state_bytes, payload) = session1
        .capture_canonical_snapshot(vec![(0, 120)])
        .expect("Studio must produce canonical snapshot + binary WorkspaceState");
    assert!(state_bytes.starts_with(&WORKSPACE_SNAPSHOT_MAGIC));
    assert!(payload.html.contains("RFC-042: Zero-Copy NvSceneView"));

    let mut store = WebSnapshotStore::new(
        MemorySnapshotStorage::new(),
        "studio",
        STUDIO_SNAPSHOT_SCHEMA_VERSION,
    );
    store
        .save_all(&payload, &state_bytes)
        .expect("save_all succeeds");

    // 4. Reload: Layer 1 loads cached snapshot; Layer 2 loads binary WorkspaceState & hydrates with 0 mismatches!
    let cached_frame = store.load_frame().expect("frame snapshot loaded");
    let cached_state = store.load_state().expect("WorkspaceState loaded");
    assert_eq!(cached_frame.scroll_offsets, vec![(0, 120)]);

    let mut hydrated_backend = WebBackend::hydrate_from_ssr(&cached_frame.to_ssr_output());
    let cached_ssr_html = cached_frame.html.clone();
    let doc_tab_2_id = extract_testid_node_id(&cached_ssr_html, "doc-tab-2")
        .expect("doc-tab-2 must exist in cached Docs snapshot HTML");
    hydrated_backend.queue_pre_hydration_events(vec![CapturedPreHydrationEvent::Press {
        node_id: doc_tab_2_id,
        x: 20.0,
        y: 12.0,
        age_ms: 42,
    }]);

    let (mut session2, restored) = WebAppSession::new_studio_workspace_with_state(
        SurfaceId::ROOT,
        hydrated_backend,
        vp,
        Some(&cached_state),
    );
    assert!(restored);
    session2.render_initial().unwrap();

    let report = session2.backend().hydration_report().clone();
    assert!(report.hydrated);
    assert!(
        report.mismatches.is_empty(),
        "expected 0 hydration mismatches on mutated Studio snapshot, got {:?}",
        report.mismatches
    );
    assert_eq!(report.replaced_nodes, 0);
    assert_eq!(report.adopted_nodes as usize, session2.node_count());
    assert_eq!(report.reused_css_rules as usize, cached_frame.rule_hashes.len());
    assert_eq!(report.replayed_events, 1);

    // Pumping post-hydration replayed click switches Docs tab to Release Checklist seamlessly!
    assert!(session2.pump_events().unwrap().is_some());
    assert!(
        session2.render_html().contains("Pre-Flight Gates"),
        "pre-hydration click on doc-tab-2 must replay and activate Release Checklist doc"
    );

    // Corrupt/truncated binary state falls back cleanly to default Board with zero panic.
    let (mut corrupt_session, corrupt_restored) = WebAppSession::new_studio_workspace_with_state(
        SurfaceId::ROOT,
        WebBackend::new(),
        vp,
        Some(b"NV_STUDIO_STATE-corrupt-truncated"),
    );
    assert!(!corrupt_restored);
    corrupt_session.render_initial().unwrap();
    assert!(corrupt_session.render_html().contains("Issue Board"));
}

#[test]
fn kitchen_sink_canonical_snapshot_roundtrips_binary_state_with_zero_mismatch_hydration() {
    let vp = Viewport::default();
    let mut session1 = WebAppSession::new_kitchen_sink(SurfaceId::ROOT, WebBackend::new(), vp);
    session1.render_initial().unwrap();

    let inc_btn = session1.store().find_by_test_id("ks-counter-inc")
        .expect("ks-counter-inc button must exist in Kitchen Sink Frame 0");

    for i in 1..=3 {
        session1.backend_mut().with_pending_events(|evs| {
            evs.push_press(SurfaceId::ROOT, inc_btn, TimestampUs(i), 10.0, 10.0);
        });
        session1.pump_events().unwrap();
    }
    assert!(session1.render_html().contains("Count: 3"));

    let (state_bytes, payload) = session1
        .capture_canonical_snapshot(Vec::new())
        .expect("Kitchen Sink must produce canonical snapshot + binary state");
    assert!(state_bytes.starts_with(&KITCHEN_SINK_STATE_MAGIC));
    assert!(payload.html.contains("Count: 3"));

    let mut store = WebSnapshotStore::new(
        MemorySnapshotStorage::new(),
        "kitchen-sink",
        KITCHEN_SINK_STATE_VERSION,
    );
    store.save_all(&payload, &state_bytes).unwrap();

    let cached_frame = store.load_frame().unwrap();
    let cached_state = store.load_state().unwrap();

    let (mut session2, restored) = WebAppSession::new_kitchen_sink_with_state(
        SurfaceId::ROOT,
        WebBackend::hydrate_from_ssr(&cached_frame.to_ssr_output()),
        vp,
        Some(&cached_state),
    );
    assert!(restored);
    session2.render_initial().unwrap();

    let report = session2.backend().hydration_report();
    assert!(report.hydrated);
    assert!(report.mismatches.is_empty());
    assert_eq!(report.replaced_nodes, 0);
    assert_eq!(report.adopted_nodes as usize, session2.node_count());
    assert!(session2.render_html().contains("Count: 3"));
}

fn extract_testid_node_id(html: &str, testid: &str) -> Option<NodeId> {
    let pos = html
        .find(&format!("data-testid=\"{testid}\""))
        .or_else(|| html.find(&format!("testid=\"{testid}\"")))?;
    let tag_start = html[..pos].rfind('<')?;
    let tag = &html[tag_start..pos];
    let id_attr = "data-nv-id=\"";
    let id_pos = tag.find(id_attr)? + id_attr.len();
    let end = tag[id_pos..].find('"')?;
    tag[id_pos..id_pos + end].parse::<u32>().ok().map(|i| NodeId::new(i, 0))
}
