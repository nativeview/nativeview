use super::*;
use std::ffi::c_void;
use std::sync::Mutex;

use nativeview_abi::{HostServiceId, SurfaceId};
use nativeview_backend_web::{WebBackend, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_video::{
    VideoBackend, VideoEvent, VideoPlayer, VideoPlayerConfig, VideoResizeMode,
    NV_MOD_VIDEO_SERVICE_ID,
};

#[test]
fn ssr_emits_initial_src_only_when_session_id_is_zero_and_validates_urls() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ssr_node = tx.create();
    let live_node = tx.create();
    let unsafe_node = tx.create();
    tx.set_children(NodeId::ROOT, &[ssr_node, live_node, unsafe_node]);
    tx.edit::<VideoPlayer>(ssr_node)
        .session_id(nativeview_video::VideoSessionId(0))
        .fit(VideoResizeMode::Cover)
        .controls(true)
        .poster_uri("https://cdn.nv.dev/poster.jpg")
        .initial_src("https://cdn.nv.dev/bootstrap.mp4");
    tx.edit::<VideoPlayer>(live_node)
        .session_id(nativeview_video::VideoSessionId(9))
        .fit(VideoResizeMode::Fill)
        .controls(false)
        .poster_uri("blob:https://cdn.nv.dev/poster-blob")
        .initial_src("https://cdn.nv.dev/should-not-emit.mp4");
    tx.edit::<VideoPlayer>(unsafe_node)
        .session_id(nativeview_video::VideoSessionId(0))
        .poster_uri("javascript:alert(1)")
        .initial_src("data:video/mp4;base64,AAAA");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.table_registry_mut().register(VideoWebSystem);

    let html = web.render_html(&store);
    assert!(html.contains("src=\"https://cdn.nv.dev/bootstrap.mp4\""));
    assert!(html.contains("poster=\"https://cdn.nv.dev/poster.jpg\""));
    assert!(html.contains("poster=\"blob:https://cdn.nv.dev/poster-blob\""));
    assert!(html.contains("data-nv-video-session=\"9\""));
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
        .session_id(nativeview_video::VideoSessionId(4))
        .fit(VideoResizeMode::Contain)
        .controls(true)
        .poster_uri("https://cdn.nv.dev/p.png")
        .initial_src("https://cdn.nv.dev/v.mp4");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut web = WebBackend::new();
    web.renderer_mut().set_track_connected_sync(true);
    web.table_registry_mut().register(VideoWebSystem);
    web.commit(&store, &changes).expect("commit");
    let attrs = web.renderer().plugin_attrs(node);
    assert!(
        !attrs.iter().any(|(k, _)| k == "src"),
        "commit_node must never write src: {attrs:?}"
    );
    assert!(attrs
        .iter()
        .any(|(k, v)| k == "poster" && v == "https://cdn.nv.dev/p.png"));
    assert!(attrs
        .iter()
        .any(|(k, v)| k == VIDEO_SESSION_ATTR && v == "4"));
    assert!(
        !attrs.iter().any(|(k, _)| k == VIDEO_INITIAL_SRC_ATTR),
        "session-bound video must not emit initial-src attr: {attrs:?}"
    );
    assert!(attrs.iter().any(|(k, _)| k == "playsinline"));
    assert!(attrs.iter().any(|(k, _)| k == "controls"));
    let mut css = String::new();
    VideoWebSystem.write_inline_css(&store, node, &mut css);
    assert_eq!(css, "object-fit:contain;");
    let syncs = web.renderer_mut().drain_connected_sync_requests();
    assert_eq!(syncs, vec![(VideoPlayer::slot(), node)]);

    // Framing (`position`/`view_box`), all 5 fits, and `pip` attribute propagate cleanly.
    let mut framed_changes = ChangeSet::default();
    let framed = {
        use nativeview_video::{Framing, ImageFit, ObjectPosition, ViewBox};
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[node, n]);
        tx.edit::<VideoPlayer>(n)
            .session_id(nativeview_video::VideoSessionId(8))
            .framing(
                Framing::new(ImageFit::ScaleDown)
                    .with_position(ObjectPosition::new(0.25, 0.75))
                    .with_view_box(ViewBox::new(0.1, 0.2, 0.5, 0.5)),
            )
            .pip(true);
        tx.commit_into(&mut framed_changes);
        n
    };
    web.commit(&store, &framed_changes).expect("commit framed");
    let mut framed_css = String::new();
    VideoWebSystem.write_inline_css(&store, framed, &mut framed_css);
    assert_eq!(
        framed_css,
        "object-fit:scale-down;object-position:25% 75%;object-view-box:xywh(10% 20% 50% 50%);"
    );
    let fattrs = web.renderer().plugin_attrs(framed);
    assert!(fattrs.iter().any(|(k, v)| k == system::VIDEO_PIP_ATTR && v == "1"), "{fattrs:?}");

    // Unbound (session_id == 0) emits validated `data-nv-video-initial-src` (still never `src`).
    let mut unbound_changes = ChangeSet::default();
    let unbound = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[node, n]);
        tx.edit::<VideoPlayer>(n)
            .session_id(nativeview_video::VideoSessionId(0))
            .initial_src("https://cdn.nv.dev/csr.mp4");
        tx.commit_into(&mut unbound_changes);
        n
    };
    web.commit(&store, &unbound_changes).expect("commit unbound");
    let uattrs = web.renderer().plugin_attrs(unbound);
    assert!(!uattrs.iter().any(|(k, _)| k == "src"), "{uattrs:?}");
    assert!(
        uattrs
            .iter()
            .any(|(k, v)| k == VIDEO_INITIAL_SRC_ATTR && v == "https://cdn.nv.dev/csr.mp4"),
        "unbound video must emit validated initial-src attr: {uattrs:?}"
    );
}

#[test]
fn web_video_wrapper_supports_blob_uris_and_event_subscriptions() {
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
        // SAFETY: `sink_ctx` is live until reclaimed after subscription drops.
        let list = unsafe { &*(sink_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>) };
        list.lock().unwrap().push((target, ev));
        NvModStatus::Ok.as_i32()
    }

    let video = web_video();
    let s1 = SurfaceToken::new(SurfaceId::new(1, 0), 1);
    let sub = subscribe_web_video(
        &video,
        NvDirectEventSink {
            sink_ctx: recv_ctx,
            emit_fn: Some(capture),
        },
        s1,
    )
    .expect("subscribe");

    let sid = video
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
        .expect("web video must accept blob: URIs");
    assert_eq!(video.set_source(s1, sid, "javascript:alert(1)"), Err(NvModStatus::InvalidArg));
    video.on_surface_teardown(s1);
    assert_eq!(video.playback_state(s1, sid), Err(NvModStatus::NotFound));
    drop(sub);
    assert!(!received.lock().unwrap().is_empty());

    // SAFETY: `recv_ctx` was produced by `Arc::into_raw` above and the subscription has dropped.
    unsafe { drop(Arc::from_raw(recv_ctx as *const Mutex<Vec<(SurfaceToken, VideoEvent)>>)) };
}
