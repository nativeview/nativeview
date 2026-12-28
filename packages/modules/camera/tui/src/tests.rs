use std::sync::Arc;

use nativeview_backend_tui::{
    CellMetrics, CellTextMeasurer, RasterProtocol, TuiBackend, TuiTableSystem,
};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FramePixelFormat, FrameSourceId, NvFramePlane,
    NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use crate::{CameraFrameHub, CameraTuiMeasureHook, CameraTuiSystem};

fn make_cam_lease(
    session_id: u32,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    mirrored: bool,
) -> ExternalFrameLease {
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
            mirrored,
            source_id: FrameSourceId(session_id),
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
        },
        rgba.into_boxed_slice(),
    )
    .expect("valid cam lease")
}

fn build_camera_scene(
    cols: u16,
    rows: u16,
    session_id: u32,
    fit: CameraResizeMode,
    mirror: CameraMirrorMode,
    orient: CameraOrientationLock,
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
        tx.edit::<CameraPreviewTable>(node)
            .session_id(nativeview_camera::CameraSessionId(session_id))
            .fit(fit)
            .mirror(mirror)
            .orientation_lock(orient);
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
fn paints_no_camera_placeholder_then_mirrored_live_frame_and_gates_time_varying() {
    let hub = Arc::new(CameraFrameHub::new());
    let (idle_store, idle_changes, idle_node) = build_camera_scene(
        24,
        8,
        0,
        CameraResizeMode::Cover,
        CameraMirrorMode::Auto,
        CameraOrientationLock::Auto,
    );
    let sys = CameraTuiSystem::with_hub(Arc::clone(&hub));
    assert!(sys.may_be_time_varying());
    assert!(!sys.is_time_varying(&idle_store, idle_node));

    let mut idle_backend = TuiBackend::new(24, 8);
    crate::register_on_with_hub(&mut idle_backend, Arc::clone(&hub));
    idle_backend.commit(&idle_store, &idle_changes).expect("commit");
    idle_backend.paint_with_store(&idle_store);
    let idle_text = grid_text(&idle_backend);
    assert!(idle_text.contains("No Camera"), "placeholder missing: {idle_text}");

    // Active session with left=red, right=blue frame, mirrored -> left cell becomes blue!
    let (store, changes, node) = build_camera_scene(
        16,
        6,
        3,
        CameraResizeMode::Fill,
        CameraMirrorMode::Always,
        CameraOrientationLock::Auto,
    );
    assert!(!sys.is_time_varying(&store, node), "stopped stream must not tick");
    hub.set_streaming(3, true);
    assert!(sys.is_time_varying(&store, node), "active stream must tick");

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
    assert!(hub.publish_session(3, make_cam_lease(3, 8, 4, px, false)));

    let mut backend = TuiBackend::new(16, 6);
    crate::register_on_with_hub(&mut backend, Arc::clone(&hub));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let left_bg = backend.grid().cell_bg_rgba(1, 2);
    let right_bg = backend.grid().cell_bg_rgba(14, 2);
    assert!(
        left_bg.b > left_bg.r && right_bg.r > right_bg.b,
        "Always mirror should flip red/blue horizontally: left={left_bg:?}, right={right_bg:?}"
    );

    // Kitty protocol emits upload escape.
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    assert!(String::from_utf8_lossy(&ansi).contains("\x1b_G"));
}

#[test]
fn rotation_and_dynamic_measure_hook_respect_live_metrics() {
    let hub = Arc::new(CameraFrameHub::new());
    let lease = make_cam_lease(5, 8, 4, [60, 210, 140, 255].repeat(8 * 4), false);
    assert!(hub.publish_session(5, lease));

    let (store, changes, node) = build_camera_scene(
        20,
        8,
        5,
        CameraResizeMode::Contain,
        CameraMirrorMode::Never,
        CameraOrientationLock::LandscapeLeft,
    );
    let mut backend = TuiBackend::new(20, 8);
    crate::register_on_with_hub(&mut backend, hub);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    let hook = CameraTuiMeasureHook::new(CellMetrics::new(8.0, 16.0));
    let measurer = CellTextMeasurer::new(CellMetrics::new(12.0, 24.0), true);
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
    let size = hook.measure(&ctx).expect("camera measure");
    assert_eq!(size.width, 32.0 * 12.0);
    assert_eq!(size.height, 10.0 * 24.0);
}

#[test]
fn shared_hub_premul_demultiply_and_commitless_stream_wake() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Default system binds CameraFrameHub::shared().
    assert!(Arc::ptr_eq(CameraTuiSystem::new().hub(), &CameraFrameHub::shared()));

    // Idle -> streaming without store commit signals needs_next_frame and fires waker.
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    let hub = Arc::new(CameraFrameHub::with_waker(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    })));
    let (store, changes, _) = build_camera_scene(
        16,
        6,
        8,
        CameraResizeMode::Fill,
        CameraMirrorMode::Never,
        CameraOrientationLock::Auto,
    );
    let mut backend = TuiBackend::new(16, 6);
    crate::register_on_with_hub(&mut backend, Arc::clone(&hub));
    backend.commit(&store, &changes).expect("commit");
    assert!(!backend.needs_next_frame());

    hub.set_streaming(8, true);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
    assert!(backend.needs_next_frame());
    assert!(backend.advance_animations(&store, 0.05));

    hub.set_streaming(8, false);
    assert!(!backend.advance_animations(&store, 0.05));
    assert!(!backend.needs_next_frame());

    // Premultiplied 50%-alpha white ([128, 128, 128, 128]) over black should composite to ~128,
    // NOT double-multiplied ~64.
    let lease = make_cam_lease(8, 4, 4, [128, 128, 128, 128].repeat(16), false);
    assert!(hub.publish_session(8, lease));
    backend.paint_with_store(&store);
    let bg = backend.grid().cell_bg_rgba(4, 2);
    assert!(
        bg.r >= 115 && bg.r <= 140,
        "premultiplied translucent frame must demultiply before PixelBuffer: got {bg:?}"
    );
}
