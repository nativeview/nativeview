//! Desktop Skia window runner, [`DebugOverlayHost`] adapter for [`SkiaInspector`], and
//! deterministic headless CPU-Skia smoke verifier for the `nativeview-inspector` showcase.

use std::any::Any;
use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{EventFlags, FrameId, NodeId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::{
    FramePaintLayers, GpuSurface, GpuSurfaceBackend, PaintLayer, PixelBuffer, SkiaBackend,
};
use nativeview_backend_skia_desktop::{
    CoreHostServices, DebugOverlayHost, DesktopApp, DesktopHostBridge, DesktopHostError,
    DesktopPreviewOptions, DesktopWindowHost, ShellSkiaBackend, has_non_uniform_pixels,
    press_test_id,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_inspector::{CompactEdges, InspectorFlags, LayoutWarningFlags};
use nativeview_inspector_skia::SkiaInspector;
use nativeview_layout::ZOrder;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use crate::app::{STAGE_BG, showcase_view};
use crate::state::{
    BOX_CARD_BORDER, BOX_CARD_MARGIN, BOX_CARD_PADDING, DEFAULT_INSPECTOR_FLAGS, InspectorUiBridge,
    STACKING_CARD_Z_INDEX, SampleTarget,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 960;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 680;

/// [`DebugOverlayHost`] adapter bridging [`SkiaInspector`] (`nativeview-inspector-skia`) and
/// [`InspectorUiBridge`] into [`DesktopWindowHost`] / [`ShellSkiaBackend`].
pub struct SkiaInspectorOverlay {
    inspector: SkiaInspector,
    bridge: InspectorUiBridge,
    synced_version: u64,
}

impl SkiaInspectorOverlay {
    /// Creates a new overlay adapter synchronized with `bridge`.
    #[must_use]
    pub fn with_bridge(bridge: InspectorUiBridge) -> Self {
        Self {
            inspector: SkiaInspector::new(),
            bridge,
            synced_version: 0,
        }
    }

    /// Borrows the underlying [`SkiaInspector`].
    #[must_use]
    pub fn inspector(&self) -> &SkiaInspector {
        &self.inspector
    }

    fn sync_from_bridge(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) {
        let ver = self.bridge.version();
        if ver == self.synced_version {
            return;
        }
        self.synced_version = ver;
        let desired_flags = self.bridge.flags();
        self.inspector
            .set_flags_with_store(backend, store, desired_flags);
        let target = self.bridge.target();
        let node = store.find_by_test_id(target.test_id());
        if desired_flags.is_enabled() {
            self.inspector.set_inspected_node(node);
        } else {
            self.bridge.clear_live_snapshot();
        }
    }
}

impl DebugOverlayHost for SkiaInspectorOverlay {
    fn flags_bits(&self) -> u8 {
        self.inspector.flags().bits()
    }

    fn is_pick_mode(&self) -> bool {
        self.inspector.flags().contains(InspectorFlags::PICKER_MODE)
    }

    fn is_shortcut(&self, key: &str, code: &str, modifiers: EventFlags) -> bool {
        InspectorFlags::is_toggle_shortcut(key, code, modifiers)
    }

    fn set_flags_bits(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, bits: u8) {
        let next = InspectorFlags::from_bits_truncate(bits);
        self.inspector.set_flags_with_store(backend, store, next);
        if next.is_enabled()
            && self
                .inspector
                .state()
                .is_some_and(|s| s.active_node().is_none())
        {
            let target = self.bridge.target();
            self.inspector
                .set_inspected_node(store.find_by_test_id(target.test_id()));
        }
        self.bridge.set_flags_from_host(next);
    }

    fn set_flags_bits_no_store(&mut self, backend: &mut ShellSkiaBackend, bits: u8) {
        let next = InspectorFlags::from_bits_truncate(bits);
        self.inspector.set_flags(backend, next);
        self.bridge.set_flags_from_host(next);
    }

    fn flip_enabled(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> u8 {
        let next = if self.inspector.flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_flags_bits(backend, store, next.bits());
        next.bits()
    }

    fn reset(&mut self) {
        self.inspector.reset();
    }

    fn record_commit(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, changes: &ChangeSet) {
        self.inspector.record_commit(backend, store, changes);
    }

    fn hover_at(
        &mut self,
        backend: &mut ShellSkiaBackend,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        self.inspector.hover_at(backend, store, x, y)
    }

    fn hovered_node(&self) -> Option<NodeId> {
        self.inspector.state().and_then(|s| s.hovered_node)
    }

    fn pin_at(
        &mut self,
        backend: &mut ShellSkiaBackend,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<NodeId> {
        let hit = self.inspector.pin_at(backend, store, x, y);
        let next = self.inspector.flags().without(InspectorFlags::PICKER_MODE);
        self.inspector.set_flags_with_store(backend, store, next);
        self.bridge.set_flags_from_host(next);
        hit
    }

    fn handle_escape(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> bool {
        let flags = self.inspector.flags();
        if !flags.is_enabled() {
            return false;
        }
        if flags.contains(InspectorFlags::PICKER_MODE) {
            let next = flags.without(InspectorFlags::PICKER_MODE);
            self.inspector.set_flags_with_store(backend, store, next);
            self.inspector.set_hovered_node(None);
            self.bridge.set_flags_from_host(next);
            return true;
        }
        if self
            .inspector
            .state()
            .is_some_and(|s| s.pinned_node.is_some())
        {
            self.inspector.clear_pin();
            self.inspector.set_hovered_node(None);
            return true;
        }
        false
    }

    fn clear_hover(&mut self) -> bool {
        let Some(state) = self.inspector.state() else {
            return false;
        };
        if state.hovered_node.is_none() {
            return false;
        }
        let had_pin = state.pinned_node.is_some();
        self.inspector.set_hovered_node(None);
        !had_pin
    }

    fn clear_pin(&mut self) {
        self.inspector.clear_pin();
    }

    fn set_selected_node(&mut self, id: Option<NodeId>) {
        self.inspector.set_inspected_node(id);
    }

    fn needs_next_frame(&self) -> bool {
        self.inspector.needs_next_frame()
    }

    fn advance_frame(&mut self) -> bool {
        self.inspector.advance_frame()
    }

    fn prepare_overlays(
        &mut self,
        backend: &mut ShellSkiaBackend,
        store: &NodeStore,
        last_record_us: u64,
    ) {
        self.sync_from_bridge(backend, store);
        if self.inspector.flags().is_enabled() {
            let target = self.bridge.target();
            if let Some(id) = store.find_by_test_id(target.test_id())
                && let Some(snap) = self.inspector.node_snapshot(backend, store, id)
            {
                self.bridge.set_live_snapshot(target, snap);
            }
        } else {
            self.bridge.clear_live_snapshot();
        }
        let _ = self.inspector.build_overlays(backend, store, last_record_us);
    }

    fn overlay_layer(&self) -> Option<&dyn PaintLayer> {
        self.inspector.overlays().map(|o| o as &dyn PaintLayer)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// [`DesktopHostBridge`] installing [`SkiaInspectorOverlay`] on every Skia desktop surface.
pub struct InspectorDesktopBridge {
    core: Arc<CoreHostServices>,
    bridge: InspectorUiBridge,
}

impl InspectorDesktopBridge {
    /// Creates a bridge wired with `CoreHostServices` and a shared [`InspectorUiBridge`].
    #[must_use]
    pub fn with_bridge(bridge: InspectorUiBridge) -> Self {
        Self {
            core: CoreHostServices::new(),
            bridge,
        }
    }
}

impl DesktopHostBridge for InspectorDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn create_debug_overlay(&self) -> Box<dyn DebugOverlayHost> {
        Box::new(SkiaInspectorOverlay::with_bridge(self.bridge.clone()))
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmokeReport {
    pub overlay_diff_pixels: usize,
    pub box_edges_verified: bool,
    pub stacking_z_index: Option<i32>,
    pub overflow_clip_detected: bool,
    pub churn_recompose_count: u32,
    pub active_flashes_after_churn: usize,
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return 0;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    let id = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id '{test_id}'"))?;
    let row = surface
        .store()
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for '{test_id}'"))?;
    Ok(row.text().to_owned())
}

fn render_with_optional_inspector(
    backend: &SkiaBackend,
    store: &NodeStore,
    inspector: &mut SkiaInspector,
    last_frame_us: u64,
) -> Result<Vec<u8>, String> {
    let mut gpu = GpuSurface::new_cpu(WINDOW_WIDTH, WINDOW_HEIGHT)
        .map_err(|e| format!("GpuSurface::new_cpu failed: {e}"))?;
    let mut buf = PixelBuffer::new(WINDOW_WIDTH, WINDOW_HEIGHT);
    let overlays = inspector.build_overlays(backend, store, last_frame_us);
    let mut layer_slice: [&dyn PaintLayer; 1] = [&()];
    let count = if let Some(ov) = overlays {
        layer_slice[0] = ov;
        1
    } else {
        0
    };
    gpu.render_scene_cached_with_overlays(
        backend.scene(),
        1.0,
        STAGE_BG,
        FramePaintLayers::new(None, &layer_slice[..count]),
        Some((store, backend.table_registry())),
    )
    .map_err(|e| format!("render_scene_cached_with_overlays failed: {e}"))?;
    gpu.copy_to_pixel_buffer(&mut buf)
        .map_err(|e| format!("copy_to_pixel_buffer failed: {e}"))?;
    let mut bytes = Vec::with_capacity(buf.pixels().len() * 4);
    for px in buf.pixels() {
        bytes.extend_from_slice(&px.to_le_bytes());
    }
    Ok(bytes)
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Visual Layout Inspector Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        clear_color: STAGE_BG,
        ws_url: None,
        show_hud: false,
        initial_debug_overlay_flags: DEFAULT_INSPECTOR_FLAGS.bits(),
        ..DesktopPreviewOptions::default()
    }
}

/// Executes deterministic CPU-Skia verification proving:
/// 1. Baseline scene (`InspectorFlags::NONE`) renders non-uniform CPU-Skia pixels.
/// 2. Enabling real `InspectorFlags` (`BOX_MODEL | PAINT_FLASHES | STACKING_BADGES | LAYOUT_WARNINGS`)
///    via `SkiaInspector` + `PaintLayer` produces substantial measurable pixel divergence on the
///    exact same scene.
/// 3. Live `SkiaInspector::node_snapshot` resolves exact `CompactEdges` on `sample-box-card`,
///    `ZOrder(4)` stacking context on `sample-stacking-card`, and `LayoutWarningFlags::OVERFLOW_CLIP`
///    on `sample-overflow-card`.
/// 4. Clicking `action-churn` mutates layout/paint, populates `InspectorHeatTracker` active flashes
///    and recomposition counters, and updates live telemetry; toggling `flag-btn-off` and
///    `action-reset` updates flags cleanly.
/// 5. Optional `--screenshot <path>` writes a full-window PNG via `DesktopWindowHost` +
///    `InspectorDesktopBridge` (`SkiaInspectorOverlay`) with live overlays painted.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<SmokeReport, String> {
    let bridge = InspectorUiBridge::new();
    let bridge_for_view = bridge.clone();
    let mut surface =
        ReactiveSurface::new(SurfaceId::ROOT, move || showcase_view(bridge_for_view, None));
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: WINDOW_WIDTH as f32,
            height: WINDOW_HEIGHT as f32,
            scale_factor: 1.0,
        },
    );

    let mut frame_n = 1u64;
    let mut commit_frame = |surface: &mut ReactiveSurface,
                            backend: &mut SkiaBackend,
                            inspector: &mut SkiaInspector|
     -> Result<(), String> {
        let fid = FrameId(frame_n);
        frame_n += 1;
        let _ = surface.reconcile_frame(fid);
        backend
            .commit(surface.store(), surface.last_changes())
            .map_err(|e| format!("SkiaBackend::commit failed: {e}"))?;
        inspector.record_commit(backend, surface.store(), surface.last_changes());
        Ok(())
    };

    let mut inspector = SkiaInspector::new();
    commit_frame(&mut surface, &mut backend, &mut inspector)?;

    // 1. Baseline CPU-Skia frame with InspectorFlags::NONE.
    let off_rgba = render_with_optional_inspector(&backend, surface.store(), &mut inspector, 420)?;
    if !has_non_uniform_pixels(&off_rgba) {
        return Err("baseline CPU-Skia frame rendered uniform/blank pixels".to_owned());
    }

    // 2. Enable real InspectorFlags + pin `sample-box-card` on the EXACT same scene and measure
    //    pixel divergence from the `PaintLayer` overlay pass.
    let box_id = surface
        .store()
        .find_by_test_id(SampleTarget::BoxCard.test_id())
        .ok_or_else(|| "missing sample-box-card".to_owned())?;
    inspector.set_flags_with_store(&mut backend, surface.store(), DEFAULT_INSPECTOR_FLAGS);
    inspector.set_inspected_node(Some(box_id));

    let on_rgba = render_with_optional_inspector(&backend, surface.store(), &mut inspector, 420)?;
    let overlay_diff_pixels = count_diff_pixels(&off_rgba, &on_rgba);
    if overlay_diff_pixels < 1_000 {
        return Err(format!(
            "expected substantial pixel divergence when enabling SkiaInspector PaintLayer, got {overlay_diff_pixels} px"
        ));
    }

    // 3. Verify live `SkiaInspector::node_snapshot` box edges, stacking context, and overflow warning.
    let box_snap = inspector
        .node_snapshot(&backend, surface.store(), box_id)
        .ok_or_else(|| "missing InspectorNodeSnapshot for sample-box-card".to_owned())?;
    let box_edges_verified = box_snap.edges.margin == BOX_CARD_MARGIN
        && box_snap.edges.border == [BOX_CARD_BORDER; 4]
        && box_snap.edges.padding == BOX_CARD_PADDING
        && format!("{}", CompactEdges(box_snap.edges.margin)) == "12/10/8/14"
        && format!("{}", CompactEdges(box_snap.edges.padding)) == "14/18";
    if !box_edges_verified {
        return Err(format!(
            "box-model edges mismatch on sample-box-card: {:?}",
            box_snap.edges
        ));
    }

    let sc_id = surface
        .store()
        .find_by_test_id(SampleTarget::StackingCard.test_id())
        .ok_or_else(|| "missing sample-stacking-card".to_owned())?;
    let sc_snap = inspector
        .node_snapshot(&backend, surface.store(), sc_id)
        .ok_or_else(|| "missing InspectorNodeSnapshot for sample-stacking-card".to_owned())?;
    if !sc_snap.is_real_sc || sc_snap.z_index != Some(ZOrder(STACKING_CARD_Z_INDEX)) {
        return Err(format!(
            "expected real stacking context z={STACKING_CARD_Z_INDEX}, got is_real_sc={} z={:?}",
            sc_snap.is_real_sc, sc_snap.z_index
        ));
    }

    let ov_id = surface
        .store()
        .find_by_test_id(SampleTarget::OverflowCard.test_id())
        .ok_or_else(|| "missing sample-overflow-card".to_owned())?;
    let ov_snap = inspector
        .node_snapshot(&backend, surface.store(), ov_id)
        .ok_or_else(|| "missing InspectorNodeSnapshot for sample-overflow-card".to_owned())?;
    let overflow_clip_detected = ov_snap.warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP);
    if !overflow_clip_detected {
        return Err(format!(
            "expected OVERFLOW_CLIP warning on sample-overflow-card, got {:?} (edges={:?}, border_box={:?})",
            ov_snap.warnings, ov_snap.edges, ov_snap.border_box
        ));
    }

    // 4. Press "Trigger Churn" -> verify real `InspectorHeatTracker` recomposition count & active flashes.
    press_test_id(&mut surface, "action-churn")?;
    commit_frame(&mut surface, &mut backend, &mut inspector)?;
    let churn_id = surface
        .store()
        .find_by_test_id(SampleTarget::ChurnCard.test_id())
        .ok_or_else(|| "missing sample-churn-card".to_owned())?;
    let churn_snap = inspector
        .node_snapshot(&backend, surface.store(), churn_id)
        .ok_or_else(|| "missing InspectorNodeSnapshot for sample-churn-card".to_owned())?;
    let active_flashes_after_churn = inspector
        .state()
        .map_or(0, |s| s.heat.active_flashes().len());
    if churn_snap.recompose_count == 0 || active_flashes_after_churn == 0 {
        return Err(format!(
            "expected churn heat & flashes after action-churn, got recompose={} flashes={}",
            churn_snap.recompose_count, active_flashes_after_churn
        ));
    }
    let heat_txt = text_of(&surface, "telemetry-heat")?;
    if !heat_txt.contains("churn=1") {
        return Err(format!("expected telemetry-heat to show churn=1, got `{heat_txt}`"));
    }

    // 5. Toggle Off and Reset via UI buttons.
    press_test_id(&mut surface, "flag-btn-off")?;
    commit_frame(&mut surface, &mut backend, &mut inspector)?;
    let flags_off_txt = text_of(&surface, "telemetry-flags")?;
    if !flags_off_txt.contains("NONE") {
        return Err(format!(
            "expected NONE in telemetry-flags after flag-btn-off, got `{flags_off_txt}`"
        ));
    }
    press_test_id(&mut surface, "action-reset")?;
    commit_frame(&mut surface, &mut backend, &mut inspector)?;
    let reset_heat_txt = text_of(&surface, "telemetry-heat")?;
    if !reset_heat_txt.contains("churn=0") {
        return Err(format!(
            "expected churn=0 in telemetry-heat after action-reset, got `{reset_heat_txt}`"
        ));
    }

    // 6. Optional full-window PNG screenshot rendered via `DesktopWindowHost` +
    //    `InspectorDesktopBridge` (`SkiaInspectorOverlay` `PaintLayer`) with live overlays active.
    if let Some(path) = screenshot {
        let shot_bridge = InspectorUiBridge::new();
        let view_bridge = shot_bridge.clone();
        let host_bridge = Arc::new(InspectorDesktopBridge::with_bridge(shot_bridge));
        let mut options = default_window_options();
        // Mount Frame 0 cleanly before enabling overlays so initial tree creation does not flood
        // paint-flash borders across every unchanged node.
        options.initial_debug_overlay_flags = 0;
        let mut host = DesktopWindowHost::new_runtime_app_with_bridge(
            ReactiveRuntimeApp::from_view(options.surface_id, move || showcase_view(view_bridge, None)),
            options,
            host_bridge,
        )
        .map_err(|e| format!("DesktopWindowHost screenshot setup failed: {e}"))?;
        host.session_mut()
            .set_debug_overlay_flags_bits(DEFAULT_INSPECTOR_FLAGS.bits());
        let pin_id = host
            .session()
            .store()
            .find_by_test_id(SampleTarget::BoxCard.test_id());
        host.session_mut().debug_overlay_set_node(pin_id);
        // Trigger one churn frame so ONLY mutated cards/telemetry flash while box-model bands,
        // SC z=4 badge, !CLIP warning badge, tooltip, and HUD pill render crisply.
        if let Some(churn_btn) = host.session().store().find_by_test_id("action-churn") {
            let mut batch = nativeview_abi::EventBatchBuf::new();
            batch.push_press(
                SurfaceId::ROOT,
                churn_btn,
                nativeview_abi::TimestampUs(10_000),
                0.0,
                0.0,
            );
            let _ = host
                .session_mut()
                .app_mut()
                .dispatch_events(batch.as_validated());
            let _ = host.session_mut().ingest_frame();
        }
        host.session_mut()
            .write_screenshot(path)
            .map_err(|e| format!("write screenshot {}: {e}", path.display()))?;
    }

    Ok(SmokeReport {
        overlay_diff_pixels,
        box_edges_verified,
        stacking_z_index: sc_snap.z_index.map(|z| z.0),
        overflow_clip_detected,
        churn_recompose_count: churn_snap.recompose_count,
        active_flashes_after_churn,
    })
}

/// Launches the live interactive Skia desktop window wired with [`SkiaInspectorOverlay`].
pub fn run_desktop_window() -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let bridge = InspectorUiBridge::new();
    let view_bridge = bridge.clone();
    let host_bridge = Arc::new(InspectorDesktopBridge::with_bridge(bridge));
    let options = default_window_options();
    let host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(options.surface_id, move || showcase_view(view_bridge, None)),
        options,
        host_bridge,
    )?;
    host.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_skia_smoke_verifies_overlay_pixels_box_edges_warnings_and_heat() {
        let report = run_headless_smoke(None).expect("inspector Skia smoke must succeed");
        assert!(report.overlay_diff_pixels >= 1_000);
        assert!(report.box_edges_verified);
        assert_eq!(report.stacking_z_index, Some(STACKING_CARD_Z_INDEX));
        assert!(report.overflow_clip_detected);
        assert!(report.churn_recompose_count >= 1);
        assert!(report.active_flashes_after_churn >= 1);
    }

    #[test]
    fn host_driven_transitions_sync_reactively_to_ui_telemetry() {
        let bridge = InspectorUiBridge::new();
        let view_bridge = bridge.clone();
        let host_bridge = Arc::new(InspectorDesktopBridge::with_bridge(bridge));
        let options = default_window_options();
        let mut host = DesktopWindowHost::new_runtime_app_with_bridge(
            ReactiveRuntimeApp::from_view(options.surface_id, move || showcase_view(view_bridge, None)),
            options,
            host_bridge,
        )
        .expect("host init");

        fn read_flags<A: DesktopApp>(h: &DesktopWindowHost<A>) -> String {
            let id = h.session().store().find_by_test_id("telemetry-flags").expect("flags node");
            h.session().store().try_row::<TextContent>(id).expect("text").text().to_owned()
        }
        fn pump<A: DesktopApp>(h: &mut DesktopWindowHost<A>) {
            while h.session_mut().app_mut().poll_async_work() {
                h.session_mut().ingest_frame().expect("ingest");
            }
        }

        // 1. F12 flip disables inspector -> UI telemetry-flags syncs to NONE.
        let _ = host.session_mut().flip_debug_overlay();
        pump(&mut host);
        assert!(read_flags(&host).contains("NONE"), "got {}", read_flags(&host));

        // 2. F12 flip re-enables InspectorFlags::ALL (includes PICKER_MODE) -> UI syncs to PICK.
        let _ = host.session_mut().flip_debug_overlay();
        pump(&mut host);
        assert!(read_flags(&host).contains("PICK"), "got {}", read_flags(&host));

        // 3. Escape exits PICKER_MODE -> UI syncs immediately.
        assert!(host.session_mut().debug_overlay_escape());
        pump(&mut host);
        assert!(!read_flags(&host).contains("PICK"), "got {}", read_flags(&host));

        // 4. Re-enter PICKER_MODE and pin a node -> exits PICKER_MODE and syncs UI.
        host.session_mut()
            .set_debug_overlay_flags_bits(InspectorFlags::ALL.bits());
        pump(&mut host);
        assert!(read_flags(&host).contains("PICK"));
        let _ = host.session_mut().debug_overlay_pin_at(160.0, 260.0);
        pump(&mut host);
        assert!(!read_flags(&host).contains("PICK"), "got {}", read_flags(&host));
    }
}
