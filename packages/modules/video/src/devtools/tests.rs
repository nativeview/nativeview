use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_engine::devtools::{
    DevToolsPlugin, PluginInspectContext, PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_engine::Viewport;
use nativeview_reactive::{LocalSignal, ScopeId};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::devtools::PluginSurfaceView;
use nativeview_view::ReactiveSurface;

use super::*;
use crate::{MemoryVideo, VideoBackend, VideoEvent, VideoPlayerConfig, VideoResizeMode};

fn store_texts(store: &NodeStore) -> Vec<String> {
    store
        .live_nodes()
        .filter_map(|id| store.try_row::<TextContent>(id).map(|t| t.text().to_owned()))
        .collect()
}

fn find_by_test_id(store: &NodeStore, tid: &str) -> Option<NodeId> {
    store
        .live_nodes()
        .find(|&id| store.try_row::<DebugId>(id).is_some_and(|d| d.test_id() == tid))
}

fn build_scene_with_video(session_id: u32) -> (NodeStore, NodeId, NodeId) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let plain = tx.create();
    let video = tx.create();
    tx.set_children(NodeId::ROOT, &[plain, video]);
    tx.edit::<VideoPlayer>(video)
        .session_id(session_id)
        .fit(VideoResizeMode::Cover)
        .controls(true)
        .poster_uri("https://cdn.nv.dev/poster.jpg")
        .initial_src("https://cdn.nv.dev/demo.mp4");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    (store, plain, video)
}

#[test]
fn headless_inspects_live_store_nodes_without_and_with_recorder() {
    let (store, _plain, video_node) = build_scene_with_video(0);
    let ctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(video_node),
        dark_mode: true,
    };

    // Pure NodeStore mode (no recorder): still discovers live VideoPlayer nodes.
    let mut bare = video_devtools_plugin(None);
    let meta = bare.meta();
    assert_eq!(meta.id, "nv.video");
    assert_eq!(meta.title, "Video");
    assert_eq!(meta.category, "rendering");
    assert!(meta.has_ui);
    assert!(meta.has_node_inspector);

    let listed = bare.invoke("list_players", &[], &ctx).expect("list_players");
    assert_eq!(listed.get("count"), Some(&PluginValue::Int(1)));
    let cleared = bare.invoke("clear_log", &[], &ctx).expect("clear_log");
    assert_eq!(cleared.get("has_recorder"), Some(&PluginValue::Bool(false)));

    // Enriched mode with MemoryVideo + VideoDevToolsRecorder.
    let mem = MemoryVideo::new();
    let surface = SurfaceToken::new(SurfaceId::new(1, 0), 1);
    let sid = mem
        .create_session(
            surface,
            VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/live.mp4".into(),
                autoplay: true,
                muted: true,
                looping: true,
                allow_background_audio: false,
                volume: 0.5,
                playback_rate: 1.5,
                progress_interval_ms: 250,
            },
        )
        .unwrap();
    mem.simulate_ready(sid, 120_000, 1920, 1080).unwrap();
    mem.simulate_progress(sid, 30_000, 60_000).unwrap();

    let rec = VideoDevToolsRecorder::new();
    assert!(rec.sync_from_memory(&mem, sid));
    rec.record_event(&VideoEvent::Ready {
        session_id: sid,
        duration_ms: 120_000,
        width: 1920,
        height: 1080,
    });

    let (store2, _plain2, video2) = build_scene_with_video(sid);
    let ctx2 = PluginInspectContext {
        store: &store2,
        viewport: Viewport::default(),
        selected_node: Some(video2),
        dark_mode: true,
    };
    let mut plugin = video_devtools_plugin(Some(rec.clone()));
    let snap = plugin.snapshot(&ctx2);
    let counts = snap.get("counts").expect("counts");
    assert_eq!(counts.get("players"), Some(&PluginValue::Int(1)));
    assert_eq!(counts.get("playing"), Some(&PluginValue::Int(1)));
    assert_eq!(counts.get("log_entries"), Some(&PluginValue::Int(1)));

    let PluginValue::List(players) = snap.get("players").unwrap() else {
        panic!("players list");
    };
    let p0 = &players[0];
    assert_eq!(p0.get("source_uri"), Some(&PluginValue::str("https://cdn.nv.dev/live.mp4")));
    assert_eq!(p0.get("playing"), Some(&PluginValue::Bool(true)));
    assert_eq!(p0.get("muted"), Some(&PluginValue::Bool(true)));
    assert_eq!(p0.get("looping"), Some(&PluginValue::Bool(true)));
    assert_eq!(p0.get("position_ms"), Some(&PluginValue::Int(30_000)));
    assert_eq!(p0.get("duration_ms"), Some(&PluginValue::Int(120_000)));
    assert_eq!(p0.get("playback_rate"), Some(&PluginValue::Float(1.5)));

    let res = plugin.invoke("clear_log", &[], &ctx2).expect("clear_log");
    assert_eq!(res.get("cleared"), Some(&PluginValue::Bool(true)));
    assert!(rec.log().is_empty());
}

#[test]
fn surface_roundtrip_clear_log_and_node_attached_inspector_section() {
    let mem = MemoryVideo::new();
    let surface = SurfaceToken::new(SurfaceId::new(1, 0), 1);
    let sid = mem
        .create_session(
            surface,
            VideoPlayerConfig {
                source_uri: "https://cdn.nv.dev/clip.mp4".into(),
                autoplay: true,
                muted: true,
                looping: true,
                allow_background_audio: false,
                volume: 0.75,
                playback_rate: 1.25,
                progress_interval_ms: 250,
            },
        )
        .unwrap();
    mem.simulate_ready(sid, 90_000, 1280, 720).unwrap();
    mem.simulate_progress(sid, 15_000, 45_000).unwrap();

    let rec = VideoDevToolsRecorder::new();
    rec.sync_from_memory(&mem, sid);
    rec.record_event(&VideoEvent::StateChanged {
        session_id: sid,
        state: VideoPlaybackState::Playing,
    });

    let (store, plain_node, video_node) = build_scene_with_video(sid);
    let pctx = PluginInspectContext {
        store: &store,
        viewport: Viewport::default(),
        selected_node: Some(video_node),
        dark_mode: true,
    };

    let mut plugin = video_devtools_plugin(Some(rec.clone()));

    // 1. Node-attached inspector section returns None for non-VideoPlayer nodes.
    assert!(plugin.render_node_section(plain_node, &pctx).is_none());

    // 2. Node-attached inspector section renders rich NV02 subtree for the VideoPlayer node.
    let node_frame = plugin
        .render_node_section(video_node, &pctx)
        .expect("video node section frame");
    assert!(node_frame.reset);
    assert!(!node_frame.nv02_bytes.is_empty());

    let mut inspector_host = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(node_frame));
        PluginSurfaceView::new("video-node-inspector", sig, |_| {}).inline_section()
    });
    inspector_host.reconcile(FrameId(1));

    let node_texts = store_texts(inspector_host.store());
    assert!(node_texts.iter().any(|t| t == "Video Player"), "node_texts: {node_texts:?}");
    assert!(node_texts.iter().any(|t| t == "PLAYING"), "status badge: {node_texts:?}");
    assert!(node_texts.iter().any(|t| t == "MUTED"), "muted badge: {node_texts:?}");
    assert!(node_texts.iter().any(|t| t == "LOOP"), "loop badge: {node_texts:?}");
    assert!(
        node_texts.iter().any(|t| t == "https://cdn.nv.dev/clip.mp4"),
        "source uri: {node_texts:?}"
    );
    assert!(node_texts.iter().any(|t| t == "00:15 / 01:30"), "timing: {node_texts:?}");
    assert!(node_texts.iter().any(|t| t == "1280x720"), "resolution: {node_texts:?}");

    // 3. Main tab UI roundtrip + Clear Log click via dispatch_ui_event.
    let frame0 = plugin.mount_ui(&pctx).expect("mount_ui");
    let pending_ev: Rc<RefCell<Option<PluginUiEvent>>> = Rc::new(RefCell::new(None));
    let ev_sink = Rc::clone(&pending_ev);
    let frame_slot: Rc<Cell<Option<LocalSignal<Option<PluginSurfaceFrame>>>>> =
        Rc::new(Cell::new(None));
    let frame_slot_init = Rc::clone(&frame_slot);

    let mut host = ReactiveSurface::new(SurfaceId::from_raw_or_null(1), move || {
        let sig = LocalSignal::new_in_scope(ScopeId::ROOT, Some(frame0));
        frame_slot_init.set(Some(sig));
        PluginSurfaceView::new("video-plugin-host", sig, move |ev| {
            *ev_sink.borrow_mut() = Some(ev);
        })
    });
    host.reconcile(FrameId(1));

    let tab_texts = store_texts(host.store());
    assert!(tab_texts.iter().any(|t| t == "PLAYING"), "tab_texts: {tab_texts:?}");
    assert!(
        tab_texts.iter().any(|t| t == "https://cdn.nv.dev/clip.mp4"),
        "tab_texts: {tab_texts:?}"
    );
    assert!(tab_texts.iter().any(|t| t == "STATE"), "log badge: {tab_texts:?}");

    let clear_btn = find_by_test_id(host.store(), "video-clear-log").expect("clear log btn");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::from_raw_or_null(1), clear_btn, TimestampUs(10), 4.0, 4.0);
    host.dispatch_events(batch.as_validated());

    let ev = pending_ev.borrow_mut().take().expect("forwarded clear click");
    let delta = plugin.dispatch_ui_event(&ev, &pctx).expect("clear delta");
    host.run_in_runtime(|| frame_slot.get().unwrap().set(Some(delta)));
    host.reconcile(FrameId(2));

    assert!(rec.log().is_empty());
    let after_clear = store_texts(host.store());
    assert!(
        after_clear.iter().any(|t| t == "No playback events recorded."),
        "empty log state expected: {after_clear:?}"
    );
}
