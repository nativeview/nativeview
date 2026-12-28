//! Regression tests proving `CameraPreviewTable` (`nv.camera.preview`) decodes into its
//! static `NodeStore` slot across `NV02` wire frames, renders live `CameraFrameHub` frames
//! whether the hub is bound before or after Frame 1, and survives hot-reload replica rebuilds.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId, ValidatedEvents};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode, CpuFrameDesc,
    FrameSourceId,
    ExternalFrameLease, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
    NvFramePlane,
};
use nativeview_camera_skia::CameraFrameHub;
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

use super::session::new_shell_skia_replica_with_layout;
use super::{DesktopApp, DesktopHostError, DesktopSession, DesktopSessionTestExt, LayoutEngineChoice};

struct ScriptedCameraWireApp {
    store: NodeStore,
    encoder: WireEncoder,
    changes: ChangeSet,
    preview_node: Option<NodeId>,
    pending_session_id: u32,
    wire_buf: Vec<u8>,
}

impl ScriptedCameraWireApp {
    fn new(initial_session_id: u32) -> Self {
        Self {
            store: NodeStore::new(),
            encoder: WireEncoder::default(),
            changes: ChangeSet::default(),
            preview_node: None,
            pending_session_id: initial_session_id,
            wire_buf: Vec::new(),
        }
    }

    fn set_session_id(&mut self, sid: u32) {
        self.pending_session_id = sid;
    }

    fn reset_wire(&mut self) {
        self.store = NodeStore::new();
        self.encoder = WireEncoder::default();
        self.preview_node = None;
    }
}

impl DesktopApp for ScriptedCameraWireApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        let mut tx = self.store.tx();
        let node = match self.preview_node {
            Some(existing) => existing,
            None => {
                let n = tx.create();
                tx.set_children(NodeId::ROOT, &[n]);
                tx.edit::<Layout>(NodeId::ROOT)
                    .width(Length::points(120.0))
                    .height(Length::points(120.0));
                tx.edit::<Layout>(n)
                    .position(Position::Absolute)
                    .inset_left(Length::points(0.0))
                    .inset_top(Length::points(0.0))
                    .width(Length::points(120.0))
                    .height(Length::points(120.0));
                tx.edit::<Visual>(n).background(Rgba::new(10, 14, 22, 255));
                self.preview_node = Some(n);
                n
            }
        };
        tx.edit::<CameraPreviewTable>(node)
            .session_id(nativeview_camera::CameraSessionId(self.pending_session_id))
            .fit(CameraResizeMode::Fill)
            .mirror(CameraMirrorMode::Never)
            .orientation_lock(CameraOrientationLock::Auto);
        tx.commit_into(&mut self.changes);
        self.wire_buf.clear();
        self.encoder
            .encode(&self.store, &self.changes, &mut self.wire_buf);
        &self.wire_buf
    }

    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool {
        false
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(
        &mut self,
        _new_dylib_path: &Path,
        _surface_id: SurfaceId,
        _generation: u64,
        _base_generation: u64,
        _place_remap: &[u8],
    ) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

fn solid_rgba_lease(source_id: u32, frame_seq: u64, rgba: [u8; 4]) -> ExternalFrameLease {
    let mut pixels = Vec::with_capacity(4 * 4 * 4);
    for _ in 0..16 {
        pixels.extend_from_slice(&rgba);
    }
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 4,
            height: 4,
            pixel_format: FramePixelFormat::Rgba8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            source_id: FrameSourceId(source_id),
            frame_seq,
            timestamp_ns: frame_seq * 16_666_666,
            rotation_deg: 0,
            mirrored: false,
            planes: [
                NvFramePlane {
                    offset: 0,
                    stride_bytes: 16,
                    pixel_stride: 4,
                    _pad: 0,
                },
                NvFramePlane::default(),
                NvFramePlane::default(),
            ],
        },
        pixels.into_boxed_slice(),
    )
    .expect("valid solid RGBA frame lease")
}

fn center_rgb(session: &DesktopSession<ScriptedCameraWireApp>) -> (u8, u8, u8) {
    let buf = session.pixel_buffer();
    let x = buf.width() / 2;
    let y = buf.height() / 2;
    let px = buf.pixels()[(y * buf.width() + x) as usize];
    (((px >> 16) & 0xFF) as u8, ((px >> 8) & 0xFF) as u8, (px & 0xFF) as u8)
}

#[test]
fn camera_preview_decodes_into_static_slot_and_renders_live_frames() {
    let vp = Viewport {
        width: 120.0,
        height: 120.0,
        scale_factor: 1.0,
    };
    let hub = Arc::new(CameraFrameHub::new());
    let mut session = DesktopSession::new(
        ScriptedCameraWireApp::new(0),
        SurfaceId::ROOT,
        vp,
        ColorRgba::rgba(10, 14, 22, 255),
        false,
    );
    session.register_camera_preview_hub(Arc::clone(&hub));

    // Frame 1 (idle, session_id = 0): CameraPreviewTable MUST decode into its static slot,
    // not a dynamic slot, so `try_row::<CameraPreviewTable>` sees it immediately.
    session.ingest_frame().expect("ingest frame 1");
    let preview_id = session.app().preview_node.expect("preview node");
    let row = session
        .store()
        .try_row::<CameraPreviewTable>(preview_id)
        .expect("CameraPreviewTable must decode into static slot");
    assert_eq!(row.session_id().0, 0);
    assert!(!session.has_external_texture_ops());

    // Frame 2 (user starts camera -> session_id = 7): live frame paints into the viewport.
    session.app_mut().set_session_id(7);
    assert!(hub.publish_session(7, solid_rgba_lease(7, 1, [235, 30, 40, 255])));
    session.render_and_rasterize().expect("render frame 2");
    assert!(session.has_external_texture_ops());
    let (r, g, b) = center_rgb(&session);
    assert!(
        r > 220 && g < 45 && b < 55,
        "expected red camera frame in preview center, got ({r}, {g}, {b})"
    );
}

#[test]
fn late_camera_hub_registration_and_hot_reload_preserve_live_preview() {
    let vp = Viewport {
        width: 120.0,
        height: 120.0,
        scale_factor: 1.0,
    };
    let hub = Arc::new(CameraFrameHub::new());
    let mut session = DesktopSession::new(
        ScriptedCameraWireApp::new(9),
        SurfaceId::ROOT,
        vp,
        ColorRgba::rgba(10, 14, 22, 255),
        false,
    );

    // Late registration (e.g. `from_primary_session` after initial `ingest_frame`) MUST still
    // decode into the static slot and re-sync the retained scene so live frames render.
    session.ingest_frame().expect("ingest before hub registration");
    session.register_camera_preview_hub(Arc::clone(&hub));
    assert!(session.has_external_texture_ops());
    assert!(hub.publish_session(9, solid_rgba_lease(9, 1, [25, 220, 45, 255])));
    session.rasterize_current();
    let (r, g, b) = center_rgb(&session);
    assert!(
        r < 40 && g > 205 && b < 60,
        "expected green camera frame after late hub registration, got ({r}, {g}, {b})"
    );

    // Simulate a Tier-2 hot-reload replica rebuild (`hot_reload_client.rs` path).
    session.app_mut().reset_wire();
    session.app_mut().set_session_id(11);
    session.set_replica(new_shell_skia_replica_with_layout(
        SurfaceId::ROOT,
        vp,
        LayoutEngineChoice::Taffy
            .build_layout_engine()
            .expect("taffy layout"),
    ));
    session.register_camera_preview_hub(Arc::clone(&hub));
    assert!(hub.publish_session(11, solid_rgba_lease(11, 2, [30, 55, 235, 255])));
    session
        .render_and_rasterize()
        .expect("render after hot-reload replica rebuild");
    assert!(session.has_external_texture_ops());
    let (r, g, b) = center_rgb(&session);
    assert!(
        r < 45 && g < 70 && b > 220,
        "expected blue camera frame after hot-reload replica rebuild, got ({r}, {g}, {b})"
    );
}
