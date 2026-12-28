use std::sync::Arc;

use nativeview_backend_tui::{
    CellMetrics, CellTextMeasurer, RasterProtocol, TuiBackend, TuiTableSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FramePixelFormat, FrameSourceId, NvFramePlane,
    NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_video::{VideoPlayer, VideoResizeMode};

use crate::{VideoFrameHub, VideoTuiMeasureHook, VideoTuiSystem};

fn make_rgba_lease(session_id: u32, w: u32, h: u32, rgba: Vec<u8>) -> ExternalFrameLease {
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: w * 4,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Rgba8,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(session_id),
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
        },
        rgba.into_boxed_slice(),
    )
    .expect("valid rgba lease")
}

fn build_video_scene(
    cols: u16,
    rows: u16,
    session_id: u32,
    fit: VideoResizeMode,
    controls: bool,
) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        tx.edit::<VideoPlayer>(node)
            .session_id(nativeview_video::VideoSessionId(session_id))
            .fit(fit)
            .controls(controls)
            .poster_uri("https://cdn.example.com/poster.png")
            .initial_src("https://cdn.example.com/clip.mp4");
        tx.commit_into(&mut changes);
    }
    (store, changes, node)
}

fn grid_text(backend: &TuiBackend) -> String {
    let g = backend.grid();
    let mut out = String::new();
    for y in 0..g.height() {
        for x in 0..g.width() {
            out.push_str(g.glyph_str(x, y));
        }
        out.push('\n');
    }
    out
}

#[test]
fn paints_poster_controls_live_frames_and_gates_time_varying_on_playback() {
    let hub = Arc::new(VideoFrameHub::new());
    let (store, changes, node) = build_video_scene(32, 10, 4, VideoResizeMode::Contain, true);
    let sys = VideoTuiSystem::with_hub(Arc::clone(&hub));

    assert!(sys.may_be_time_varying());
    assert!(!sys.is_time_varying(&store, node), "paused session must not tick");
    hub.set_playing(4, true);
    assert!(sys.is_time_varying(&store, node), "playing session must tick");
    hub.set_playing(4, false);
    assert!(!sys.is_time_varying(&store, node));

    let mut backend = TuiBackend::new(32, 10);
    crate::register_on_with_hub(&mut backend, Arc::clone(&hub));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let idle_text = grid_text(&backend);
    assert!(idle_text.contains("poster.png"), "poster filename missing: {idle_text}");
    assert!(idle_text.contains("Paused"), "controls bar status missing: {idle_text}");

    // Publish live RGBA8 frame and switch to playing.
    hub.set_playing(4, true);
    let mut px = Vec::with_capacity(16 * 8 * 4);
    for y in 0..8 {
        for _x in 0..16 {
            if y < 4 {
                px.extend_from_slice(&[240, 60, 60, 255]);
            } else {
                px.extend_from_slice(&[60, 120, 240, 255]);
            }
        }
    }
    assert!(hub.publish_session(4, make_rgba_lease(4, 16, 8, px)));
    backend.paint_with_store(&store);

    let live_text = grid_text(&backend);
    assert!(live_text.contains("Playing"), "active transport chrome missing: {live_text}");
    assert!(!live_text.contains("poster.png"), "live frame should replace poster");

    // Kitty protocol emits upload escape and supports backpressure frame dropping.
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    assert!(String::from_utf8_lossy(&ansi).contains("\x1b_G"));
}

#[test]
fn cover_fit_and_dynamic_measure_hook_respect_live_metrics() {
    let hub = Arc::new(VideoFrameHub::new());
    let lease = make_rgba_lease(9, 20, 10, [40, 200, 120, 255].repeat(20 * 10));
    assert!(hub.publish_session(9, lease));

    let (store, changes, node) = build_video_scene(24, 8, 9, VideoResizeMode::Cover, false);
    let mut backend = TuiBackend::new(24, 8);
    crate::register_on_with_hub(&mut backend, hub);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let hook = VideoTuiMeasureHook::new(CellMetrics::new(8.0, 16.0));
    let measurer = CellTextMeasurer::new(CellMetrics::new(10.0, 20.0), true);
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
        known_dimensions: Size { width: None, height: None },
        available_space: Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        text_measurer: &measurer,
        resolved_text: &resolved,
        aspect_ratio: None,
    };
    let size = hook.measure(&ctx).expect("video measure");
    assert_eq!(size.width, 32.0 * 10.0);
    assert_eq!(size.height, 9.0 * 20.0);
}

#[test]
fn shared_hub_rotation_demul_stage_bounds_and_commitless_play_wake() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Default system binds VideoFrameHub::shared().
    assert!(Arc::ptr_eq(VideoTuiSystem::new().hub(), &VideoFrameHub::shared()));

    // Idle -> playing without a store commit enrolls time_varying and fires waker.
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    let hub = Arc::new(VideoFrameHub::with_waker(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    })));
    let (store, changes, _) = build_video_scene(24, 6, 7, VideoResizeMode::Contain, true);
    let mut backend = TuiBackend::new(24, 6);
    crate::register_on_with_hub(&mut backend, Arc::clone(&hub));
    backend.commit(&store, &changes).expect("commit");
    assert!(!backend.needs_next_frame(), "paused video must idle");

    hub.set_playing(7, true);
    assert_eq!(wakes.load(Ordering::Relaxed), 1, "set_playing(true) must wake");
    assert!(backend.needs_next_frame(), "commitless play must signal needs_next_frame");
    assert!(backend.advance_animations(&store, 0.05));

    hub.set_playing(7, false);
    assert!(!backend.advance_animations(&store, 0.05));
    assert!(!backend.needs_next_frame(), "paused video must return to 0% idle");

    // 90° rotated frame: left half red, right half blue in source -> top half red, bottom half blue!
    let mut px = Vec::with_capacity(8 * 4 * 4);
    for _y in 0..4 {
        for x in 0..8 {
            if x < 4 {
                px.extend_from_slice(&[240, 20, 20, 255]);
            } else {
                px.extend_from_slice(&[20, 40, 240, 255]);
            }
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: 8 * 4,
        pixel_stride: 4,
        _pad: 0,
    };
    let rotated = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 8,
            height: 4,
            pixel_format: FramePixelFormat::Rgba8,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 90,
            mirrored: false,
            source_id: FrameSourceId(7),
            timestamp_ns: 0,
            frame_seq: 2,
            planes,
        },
        px.into_boxed_slice(),
    )
    .expect("rotated lease");
    assert!(hub.publish_session(7, rotated));
    let (r_store, r_changes, _) = build_video_scene(16, 6, 7, VideoResizeMode::Fill, false);
    let mut r_backend = TuiBackend::new(16, 6);
    crate::register_on_with_hub(&mut r_backend, Arc::clone(&hub));
    r_backend.commit(&r_store, &r_changes).expect("commit rot");
    r_backend.paint_with_store(&r_store);
    let top = r_backend.grid().cell_bg_rgba(8, 0);
    let bot = r_backend.grid().cell_bg_rgba(8, 5);
    assert!(
        top.r > top.b && bot.b > bot.r,
        "90° CW rotation must place source-left (red) at top and source-right (blue) at bottom: top={top:?} bot={bot:?}"
    );
}
