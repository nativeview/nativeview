use super::*;
use std::ffi::c_void;
use std::sync::Mutex;

use nativeview_abi::{HostServiceId, SurfaceId};
use nativeview_backend_web::{WebBackend, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_video::{VideoEvent, VideoPlayer, VideoResizeMode, NV_MOD_VIDEO_SERVICE_ID};

#[test]
fn ssr_emits_initial_src_only_when_session_id_is_zero_and_validates_urls() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ssr_node = tx.create();
    let live_node = tx.create();
    let unsafe_node = tx.create();
    tx.set_children(NodeId::ROOT, &[ssr_node, live_node, unsafe_node]);
    tx.edit::<VideoPlayer>(ssr_node)
        .session_id(0)
        .fit(VideoResizeMode::Cover)
        .controls(true)
        .poster_uri("https://cdn.nv.dev/poster.jpg")
        .initial_src("https://cdn.nv.dev/bootstrap.mp4");
    tx.edit::<VideoPlayer>(live_node)
        .session_id(9)
        .fit(VideoResizeMode::Fill)
        .controls(false)
        .poster_uri("blob:https://cdn.nv.dev/poster-blob")
        .initial_src("https://cdn.nv.dev/should-not-emit.mp4");
    tx.edit::<VideoPlayer>(unsafe_node)
        .session_id(0)
        .poster_uri("javascript:alert(1)")
        .initial_src("data:video/mp4;base64,AAAA");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    let video = WebVideo::headless();
    web.table_registry_mut().register(video.table_system());

    let html = web.render_html(&store);
    assert!(html.contains("src=\"https://cdn.nv.dev/bootstrap.mp4\""));
    assert!(html.contains("poster=\"https://cdn.nv.dev/poster.jpg\""));
    assert!(html.contains("poster=\"blob:https://cdn.nv.dev/poster-blob\""));
    assert!(html.contains("playsinline"));
    assert!(html.contains("object-fit:cover;"));
    assert!(html.contains("object-fit:fill;"));
    assert!(!html.contains("should-not-emit.mp4"));
    assert!(!html.contains("javascript:"));
    assert!(!html.contains("data:video"));
}

#[test]
fn commit_node_never_writes_src_attribute() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<VideoPlayer>(node)
        .session_id(0)
        .fit(VideoResizeMode::Contain)
        .controls(true)
        .poster_uri("https://cdn.nv.dev/p.png")
        .initial_src("https://cdn.nv.dev/v.mp4");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.renderer_mut().set_track_connected_sync(true);
    let video = WebVideo::headless();
    web.table_registry_mut().register(video.table_system());
    web.commit(&store, &changes).expect("commit");
    let attrs = web.renderer().plugin_attrs(node);
    assert!(
        !attrs.iter().any(|(k, _)| k == "src"),
        "commit_node must never write src: {attrs:?}"
    );
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "poster" && v == "https://cdn.nv.dev/p.png"));
    assert!(attrs.iter().any(|(k, _)| k == "playsinline"));
    assert!(attrs.iter().any(|(k, _)| k == "controls"));
    let mut css = String::new();
    video.table_system().write_inline_css(&store, node, &mut css);
    assert_eq!(css, "object-fit:contain;");
    let syncs = web.renderer_mut().drain_connected_sync_requests();
    assert_eq!(syncs, vec![(VideoPlayer::slot(), node)]);
}

#[test]
fn hydration_decision_adopts_matching_ssr_src_without_reload() {
    assert_eq!(
        compute_hydration_src_action(
            Some("https://cdn.nv.dev/v.mp4"),
            "https://cdn.nv.dev/v.mp4",
            0
        ),
        HydrationSrcAction::AdoptExisting {
            synthesize_ready: false
        }
    );
    assert_eq!(
        compute_hydration_src_action(
            Some("https://cdn.nv.dev/v.mp4"),
            "https://cdn.nv.dev/v.mp4",
            1
        ),
        HydrationSrcAction::AdoptExisting {
            synthesize_ready: true
        }
    );
    assert_eq!(
        compute_hydration_src_action(
            Some("https://cdn.nv.dev/old.mp4"),
            "https://cdn.nv.dev/new.mp4",
            4
        ),
        HydrationSrcAction::AssignDesired
    );
    assert_eq!(
        compute_hydration_src_action(None, "", 0),
        HydrationSrcAction::LeaveEmpty
    );
}

#[test]
fn web_video_auth_null_suppression_validation_events_and_drop() {
    let received: Arc<Mutex<Vec<(SurfaceToken, VideoEvent)>>> = Arc::new(Mutex::new(Vec::new()));
    let recv_ctx = Arc::into_raw(Arc::clone(&received)) as *mut c_void;

    unsafe extern "C" fn capture(
        sink_ctx: *mut c_void,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        _flags: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        assert_eq!(service_id, NV_MOD_VIDEO_SERVICE_ID);
        let slice = if len == 0 {
            &[]
        } else {
            // SAFETY: `ptr` is valid for `len` bytes during emission.
            unsafe { std::slice::from_raw_parts(ptr, len) }
        };
        let ev = VideoEvent::read_direct(event_id, slice).expect("valid video event");
        // SAFETY: `sink_ctx` is live until reclaimed after `WebVideo` drops.
        let list = unsafe { &*(sink_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>) };
        list.lock().unwrap().push((target, ev));
        NvModStatus::Ok.as_i32()
    }

    let shared_ref = {
        let v1 = WebVideo::headless();
        let v2 = WebVideo::headless();
        assert_ne!(v1.shared().instance_id(), v2.shared().instance_id());
        v1.set_event_sink(Some(NvDirectEventSink {
            sink_ctx: recv_ctx,
            emit_fn: Some(capture),
        }));

        let s1 = SurfaceToken::new(SurfaceId::new(1, 0), 1);
        let s2 = SurfaceToken::new(SurfaceId::new(2, 0), 1);

        let sid1 = v1
            .create_session(
                s1,
                VideoPlayerConfig {
                    source_uri: "blob:https://app.local/1".to_owned(),
                    autoplay: true,
                    muted: false,
                    looping: false,
                    allow_background_audio: false,
                    volume: 1.0,
                    playback_rate: 1.0,
                    progress_interval_ms: 0,
                },
            )
            .unwrap();
        let sid2 = v1
            .create_session(
                s2,
                VideoPlayerConfig {
                    source_uri: "https://cdn.nv.dev/bg.mp4".to_owned(),
                    autoplay: true,
                    muted: false,
                    looping: false,
                    allow_background_audio: true,
                    volume: 1.0,
                    playback_rate: 1.0,
                    progress_interval_ms: 250,
                },
            )
            .unwrap();

        // Null-owner session must suppress sink broadcasts.
        let null_sid = v1
            .create_session(
                SurfaceToken::NULL,
                VideoPlayerConfig {
                    source_uri: "https://cdn.nv.dev/null.mp4".to_owned(),
                    autoplay: true,
                    muted: false,
                    looping: false,
                    allow_background_audio: false,
                    volume: 1.0,
                    playback_rate: 1.0,
                    progress_interval_ms: 250,
                },
            )
            .unwrap();
        v1.shared().record_ready(null_sid, 10_000, 640, 360);
        v1.shared().record_progress(null_sid, 500, 10_000, 1_000);
        v1.shared().record_ended(null_sid);
        v1.shared().record_error(null_sid, -1, "err");
        assert!(
            received.lock().unwrap().iter().all(|(t, _)| !t.is_null()),
            "null-owner broadcasts must be suppressed"
        );

        // Cross-surface authorization oracle (must return NotFound even with invalid args).
        assert_eq!(v1.set_source(s2, sid1, "javascript:alert(1)"), Err(NvModStatus::NotFound));
        assert_eq!(v1.set_volume(s2, sid1, f32::NAN), Err(NvModStatus::NotFound));
        assert_eq!(v1.set_playback_rate(s2, sid1, 0.0), Err(NvModStatus::NotFound));
        assert_eq!(v1.pause(s2, sid1), Err(NvModStatus::NotFound));
        assert_eq!(v1.playback_state(s2, sid1), Err(NvModStatus::NotFound));
        assert_eq!(v1.close_session(s2, sid1), Err(NvModStatus::NotFound));

        // Owner validation errors.
        assert_eq!(v1.set_source(s1, sid1, "javascript:alert(1)"), Err(NvModStatus::InvalidArg));
        assert_eq!(v1.set_volume(s1, sid1, f32::NAN), Err(NvModStatus::InvalidArg));
        assert_eq!(v1.set_volume(s1, sid1, f32::INFINITY), Err(NvModStatus::InvalidArg));
        assert_eq!(v1.set_playback_rate(s1, sid1, -1.0), Err(NvModStatus::InvalidArg));

        // Event sink delivery for valid surface-owned session.
        v1.shared().record_ready(sid2, 30_000, 1280, 720);
        v1.shared().record_progress(sid2, 1_500, 30_000, 5_000);
        v1.shared().record_ended(sid2);
        v1.shared().record_error(sid2, -7, "net");
        assert!(received.lock().unwrap().iter().any(|(t, ev)| *t == s2
            && *ev == VideoEvent::Ready {
                session_id: sid2,
                duration_ms: 30_000,
                width: 1280,
                height: 720,
            }));

        // Detach auto-pauses when allow_background_audio == false, preserves playing when true.
        assert!(v1.shared().on_view_detach(sid1, Some(4_200)));
        let snap1 = v1.playback_state(s1, sid1).unwrap();
        assert_eq!(snap1.position_ms, 4_200);
        assert_eq!(snap1.state, VideoPlaybackState::Paused);

        v1.play(s2, sid2).unwrap();
        assert!(!v1.shared().on_view_detach(sid2, Some(8_000)));
        let snap2 = v1.playback_state(s2, sid2).unwrap();
        assert_eq!(snap2.position_ms, 8_000);
        assert_eq!(snap2.state, VideoPlaybackState::Playing);

        // Surface teardown closes only s1's session.
        v1.on_surface_teardown(s1);
        assert_eq!(v1.playback_state(s1, sid1), Err(NvModStatus::NotFound));
        assert!(v1.playback_state(s2, sid2).is_ok());

        Arc::clone(v1.shared())
    };
    // `WebVideo::drop` must clear the event sink and close all sessions.
    assert!(shared_ref.event_sink().is_none());
    assert_eq!(shared_ref.session_count(), 0);
    // SAFETY: `recv_ctx` was produced by `Arc::into_raw` above and the sink has been cleared.
    unsafe { drop(Arc::from_raw(recv_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>)) };
}
