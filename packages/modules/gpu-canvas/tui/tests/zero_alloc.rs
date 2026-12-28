//! Non-vacuous zero-allocation steady-state guard for `nativeview-gpu-canvas-tui`.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_backend_tui::{CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_gpu_canvas::{cpu_rgba_lease, GpuSurface, GpuSurfaceFrameHub};
use nativeview_gpu_canvas_tui::GpuCanvasTuiMeasureHook;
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

fn padded_bgra_lease(surface_id: u32, w: u32, h: u32, bgra: [u8; 4], seq: u64) -> ExternalFrameLease {
    let stride = w * 4 + 16;
    let mut buf = vec![0u8; (stride * h) as usize];
    for y in 0..h {
        let row = &mut buf[(y * stride) as usize..(y * stride + w * 4) as usize];
        for px in row.as_chunks_mut::<4>().0 {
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
            source_id: FrameSourceId(surface_id),
            timestamp_ns: seq * 16_666_667,
            frame_seq: seq,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("padded bgra lease")
}

fn run_zero_alloc(protocol: RasterProtocol, frame_a: ExternalFrameLease, frame_b: ExternalFrameLease, label: &str) {
    let hub = Arc::new(GpuSurfaceFrameHub::new());
    assert!(hub.publish_surface(1, frame_a.clone()));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<GpuSurface>(node).surface_id(nativeview_gpu_canvas::GpuSurfaceId(1)).frame_rev(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    backend.set_raster_protocol(protocol);
    nativeview_gpu_canvas_tui::register_on_with_hub(&mut backend, Arc::clone(&hub));
    let measure_hook = GpuCanvasTuiMeasureHook::new(backend.metrics());
    let measurer = CellTextMeasurer::new(backend.metrics(), true);
    let resolved = ResolvedTextStyle::default();

    let mut ansi = Vec::with_capacity(65_536);
    backend.commit(&store, &changes).expect("warm commit");
    backend.paint_with_store(&store);
    backend.flush(None, &mut ansi);

    assert!(hub.publish_surface(1, frame_b.clone()));
    {
        let mut tx = store.tx();
        tx.edit::<GpuSurface>(node).frame_rev(2);
        tx.commit_into(&mut changes);
    }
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
            hub.publish_surface(1, lease);
            {
                let mut tx = store.tx();
                tx.edit::<GpuSurface>(node).frame_rev((step + 3) as u32);
                tx.commit_into(&mut changes);
            }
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
        "steady-state GpuCanvasTuiSystem ({label}, {protocol:?}) must not allocate"
    );
}

#[test]
fn steady_state_gpu_canvas_tui_paint_is_zero_alloc() {
    let rgba_a = cpu_rgba_lease(1, 16, 12, 1, [40u8, 160, 240, 255].repeat(16 * 12)).unwrap();
    let rgba_b = cpu_rgba_lease(1, 16, 12, 2, [240u8, 120, 60, 255].repeat(16 * 12)).unwrap();
    let bgra_a = padded_bgra_lease(1, 16, 12, [240, 160, 40, 255], 3);
    let bgra_b = padded_bgra_lease(1, 16, 12, [60, 120, 240, 255], 4);

    for proto in [RasterProtocol::default(), RasterProtocol::KittyDirect] {
        run_zero_alloc(proto, rgba_a.clone(), rgba_b.clone(), "tight-rgba8");
        run_zero_alloc(proto, bgra_a.clone(), bgra_b.clone(), "padded-bgra8");
    }
}
