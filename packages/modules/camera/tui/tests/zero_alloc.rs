//! Non-vacuous zero-allocation steady-state guard for `nativeview-camera-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, TuiBackend};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_camera_tui::{CameraTuiFrameHub, CameraTuiMeasureHook};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FramePixelFormat, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn cam_frame(session_id: u32, w: u32, h: u32, rgba: [u8; 4], seq: u64) -> ExternalFrameLease {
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
            source_id: session_id,
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        rgba.repeat((w * h) as usize).into_boxed_slice(),
    )
    .expect("valid camera lease")
}

#[test]
fn steady_state_camera_tui_paint_is_zero_alloc() {
    let hub = Arc::new(CameraTuiFrameHub::new());
    let frame_a = cam_frame(1, 16, 10, [48, 210, 130, 255], 1);
    let frame_b = cam_frame(1, 16, 10, [210, 80, 190, 255], 2);
    hub.set_streaming(1, true);
    assert!(hub.publish_session(1, frame_a.clone()));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<CameraPreviewTable>(node)
            .session_id(1)
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(24, 8);
    nativeview_camera_tui::register_on_with_hub(&mut backend, Arc::clone(&hub));
    let measure_hook = CameraTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(32_768);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    assert!(hub.publish_session(1, frame_b.clone()));
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for step in 0..32usize {
            let lease = if step % 2 == 0 {
                frame_a.clone()
            } else {
                frame_b.clone()
            };
            hub.publish_session(1, lease);
            let ctx = LeafMeasureContext {
                store: &store,
                node,
                known_dimensions: Size {
                    width: None,
                    height: None,
                },
                available_space: Size {
                    width: AvailableSpace::MaxContent,
                    height: AvailableSpace::MaxContent,
                },
                text_measurer: &measurer,
                resolved_text: &resolved,
                aspect_ratio: None,
            };
            black_box(measure_hook.measure(&ctx));
            backend.paint_with_store(&store);
            ansi.clear();
            total_dirty += black_box(backend.flush(None, &mut ansi));
        }
    });
    assert!(total_dirty > 0, "zero_alloc guard must flush non-zero dirty cells");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state CameraTuiSystem paint+measure+flush must not allocate"
    );
}
