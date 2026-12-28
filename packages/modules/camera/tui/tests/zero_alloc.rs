//! Non-vacuous zero-allocation steady-state guard for `nativeview-camera-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_camera_tui::{CameraFrameHub, CameraTuiMeasureHook};
use nativeview_engine::StoreBackend;
use nativeview_layout::{
    AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size,
};
use nativeview_resources::external_frame::{
    CpuFrameDesc, ExternalFrameLease, FramePixelFormat, FrameSourceId, NvFramePlane,
    NV_VIDEO_FRAME_MAX_PLANES,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn cam_rgba(session_id: u32, w: u32, h: u32, rgba: [u8; 4], seq: u64) -> ExternalFrameLease {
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
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        rgba.repeat((w * h) as usize).into_boxed_slice(),
    )
    .expect("valid camera rgba lease")
}

fn cam_padded_bgra(session_id: u32, w: u32, h: u32, bgra: [u8; 4], seq: u64) -> ExternalFrameLease {
    let stride = w * 4 + 16;
    let mut buf = vec![0u8; (stride * h) as usize];
    for y in 0..h {
        for px in buf[(y * stride) as usize..(y * stride + w * 4) as usize]
            .as_chunks_mut::<4>()
            .0
        {
            *px = bgra;
        }
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: stride,
        pixel_stride: 4,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(session_id),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("valid camera padded bgra lease")
}

fn cam_nv12(session_id: u32, w: u32, h: u32, y_val: u8, u_val: u8, v_val: u8, seq: u64) -> ExternalFrameLease {
    let y_len = (w * h) as usize;
    let uv_w = w.div_ceil(2) * 2;
    let uv_h = h.div_ceil(2);
    let mut buf = vec![y_val; y_len + (uv_w * uv_h) as usize];
    for pair in buf[y_len..].as_chunks_mut::<2>().0 {
        *pair = [u_val, v_val];
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: uv_w, pixel_stride: 2, _pad: 0 };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Nv12,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(session_id),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("valid camera nv12 lease")
}

fn cam_yuv420(session_id: u32, w: u32, h: u32, y_val: u8, u_val: u8, v_val: u8, seq: u64) -> ExternalFrameLease {
    let y_len = (w * h) as usize;
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let c_len = (cw * ch) as usize;
    let mut buf = Vec::with_capacity(y_len + c_len * 2);
    buf.resize(y_len, y_val);
    buf.resize(y_len + c_len, u_val);
    buf.resize(y_len + c_len * 2, v_val);
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: cw, pixel_stride: 1, _pad: 0 };
    planes[2] = NvFramePlane { offset: (y_len + c_len) as u32, stride_bytes: cw, pixel_stride: 1, _pad: 0 };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Yuv420_888,
            color_space: Default::default(),
            color_range: Default::default(),
            transfer: Default::default(),
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(session_id),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("valid camera yuv420 lease")
}

fn run_zero_alloc(protocol: RasterProtocol, frame_a: ExternalFrameLease, frame_b: ExternalFrameLease, label: &str) {
    let hub = Arc::new(CameraFrameHub::new());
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
            .session_id(nativeview_camera::CameraSessionId(1))
            .fit(CameraResizeMode::Cover)
            .mirror(CameraMirrorMode::Always)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(24, 8);
    backend.set_raster_protocol(protocol);
    nativeview_camera_tui::register_on_with_hub(&mut backend, Arc::clone(&hub));
    let measure_hook = CameraTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(65_536);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    assert!(hub.publish_session(1, frame_b.clone()));
    backend.paint_with_store(&store);
    ansi.clear();
    backend.flush(None, &mut ansi);

    let mut total_dirty = 0usize;
    let mut total_bytes = 0usize;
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
            total_bytes += black_box(ansi.len());
        }
    });
    assert!(
        total_dirty > 0 || total_bytes > 0,
        "zero_alloc guard ({label}, {protocol:?}) must flush dirty cells or Kitty uploads"
    );
    if matches!(protocol, RasterProtocol::KittyDirect) {
        assert_eq!(
            backend.presenter().cache_len(),
            1,
            "KittyDirect ({label}) must reuse one stable_key slot"
        );
    }
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state CameraTuiSystem ({label}, {protocol:?}) must not allocate"
    );
}

#[test]
fn steady_state_camera_tui_paint_is_zero_alloc() {
    let cases = [
        ("rgba8", cam_rgba(1, 16, 10, [48, 210, 130, 255], 1), cam_rgba(1, 16, 10, [210, 80, 190, 255], 2)),
        ("padded-bgra8", cam_padded_bgra(1, 16, 10, [130, 210, 48, 255], 3), cam_padded_bgra(1, 16, 10, [190, 80, 210, 255], 4)),
        ("nv12", cam_nv12(1, 16, 10, 80, 200, 90, 5), cam_nv12(1, 16, 10, 190, 80, 210, 6)),
        ("yuv420_888", cam_yuv420(1, 16, 10, 90, 210, 100, 7), cam_yuv420(1, 16, 10, 200, 90, 220, 8)),
    ];
    for proto in [RasterProtocol::default(), RasterProtocol::KittyDirect] {
        for (label, a, b) in &cases {
            run_zero_alloc(proto, a.clone(), b.clone(), label);
        }
    }
}
