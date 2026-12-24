//! Thin `accesskit_winit` + `nativeview-accessibility` adapter implementing
//! [`nativeview_backend_skia_desktop::A11yWindowAdapter`] for `hosts/skia-shell`.

use std::any::Any;
use std::borrow::Cow;

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, Affine, DeactivationHandler, TreeUpdate};
use nativeview_abi::NodeId;
use nativeview_accessibility::{
    transform_2d_to_affine, A11yGeometryProvider, A11yOverlayInfo, AccessKitTreeBridge,
};
use nativeview_backend_skia::RetainedEditHost;
use nativeview_backend_skia_desktop::{
    A11yEventOutcome, A11yWindowAdapter, HostWakeEvent, ShellSkiaBackend,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::ResolvedOverlay;
use nativeview_store::{ChangeSet, NodeStore};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

fn to_a11y_overlay(ro: &ResolvedOverlay) -> A11yOverlayInfo {
    A11yOverlayInfo {
        node: ro.node, origin_x: ro.origin_x, origin_y: ro.origin_y,
        width: ro.width, height: ro.height, is_modal: ro.is_modal,
    }
}

/// Zero-copy [`A11yGeometryProvider`] adapter over `(&NodeStore, &ShellSkiaBackend)`.
pub(crate) struct SkiaA11yGeometry<'a> {
    store: &'a NodeStore,
    backend: &'a ShellSkiaBackend,
    scale_factor: f32,
    root_has_layout: bool,
}

impl<'a> SkiaA11yGeometry<'a> {
    #[inline]
    pub(crate) fn new(store: &'a NodeStore, backend: &'a ShellSkiaBackend, scale_factor: f32) -> Self {
        let root_has_layout = backend.layout_tree().layout_of(NodeId::ROOT).is_some();
        Self { store, backend, scale_factor, root_has_layout }
    }
}

impl A11yGeometryProvider for SkiaA11yGeometry<'_> {
    #[inline] fn scale_factor(&self) -> f32 { self.scale_factor }
    #[inline] fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> { self.backend.layout_tree().layout_of(id) }
    #[inline] fn scroll_offset(&self, id: NodeId) -> (f32, f32) { self.backend.scroll_offset(id) }
    #[inline] fn visual_scroll_shift(&self, id: NodeId) -> Option<(f32, f32)> { Some(self.backend.visual_scroll_shift(self.store, id)) }
    #[inline] fn scroll_content_size(&self, id: NodeId) -> Option<(f32, f32)> { self.backend.scroll_content_size(self.store, id) }
    #[inline] fn sticky_delta(&self, id: NodeId) -> (f32, f32) { self.backend.layout_tree().compute_sticky_delta(self.store, id) }
    #[inline] fn focused_node(&self) -> Option<NodeId> { self.backend.focused_node() }
    #[inline] fn text_input_value(&self, id: NodeId) -> Option<Cow<'_, str>> { self.backend.editable_node_value(self.store, id).map(Cow::Owned) }
    #[inline] fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool { self.backend.is_node_display_contents_effective(store, id) }
    #[inline] fn inline_node_bounds(&self, paragraph_id: NodeId, inline_id: NodeId) -> Option<LayoutRect> { self.backend.inline_node_bounds(self.store, paragraph_id, inline_id) }
    #[inline] fn paragraph_text(&self, paragraph_id: NodeId) -> Option<&str> { self.backend.paragraph_text(self.store, paragraph_id) }
    #[inline] fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> { self.backend.owner_paragraph(id) }
    #[inline] fn open_overlay_count(&self) -> usize { self.backend.layout_tree().scene().open_overlays().len() }
    #[inline] fn topmost_modal(&self) -> Option<NodeId> { self.backend.layout_tree().scene().topmost_modal() }
    #[inline] fn open_overlay_at(&self, index: usize) -> Option<A11yOverlayInfo> { self.backend.layout_tree().scene().open_overlays().get(index).map(to_a11y_overlay) }
    #[inline] fn resolved_overlay(&self, id: NodeId) -> Option<A11yOverlayInfo> { self.backend.layout_tree().scene().resolved_overlay(id).map(|ro| to_a11y_overlay(&ro)) }

    #[inline]
    fn node_affine(&self, store: &NodeStore, id: NodeId) -> Option<Affine> {
        let tf = self.backend.effective_transform(store, id)?;
        Some(transform_2d_to_affine(tf, self.backend.layout_tree().layout_of(id)?))
    }

    #[inline]
    fn text_selection_bytes(&self, id: NodeId) -> Option<(usize, usize)> {
        self.backend.editable_selection_bytes(id)
    }

    #[inline]
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        if id == NodeId::ROOT { return false; }
        if self.backend.is_node_display_none_effective(store, id) { return true; }
        if self.backend.is_node_display_contents_effective(store, id) || store.is_inline(id) { return false; }
        self.root_has_layout && self.backend.layout_tree().layout_of(id).is_none()
    }
}

enum ProxyA11yEvent {
    InitialTreeRequested,
    ActionRequested(ActionRequest),
    Deactivated,
}

#[derive(Clone)]
struct ProxyHandler(WindowId, EventLoopProxy<HostWakeEvent>);

impl ProxyHandler {
    fn send(&self, ev: ProxyA11yEvent) {
        let _ = self.1.send_event(HostWakeEvent::A11y { window_id: self.0, payload: Box::new(ev) });
    }
}

impl ActivationHandler for ProxyHandler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> { self.send(ProxyA11yEvent::InitialTreeRequested); None }
}
impl ActionHandler for ProxyHandler {
    fn do_action(&mut self, req: ActionRequest) { self.send(ProxyA11yEvent::ActionRequested(req)); }
}
impl DeactivationHandler for ProxyHandler {
    fn deactivate_accessibility(&mut self) { self.send(ProxyA11yEvent::Deactivated); }
}

/// Live `accesskit_winit` + [`AccessKitTreeBridge`] adapter owned by `SurfaceWindow`.
pub(crate) struct AccessKitWinitAdapter {
    adapter: accesskit_winit::Adapter,
    bridge: AccessKitTreeBridge,
}

impl AccessKitWinitAdapter {
    pub(crate) fn new(event_loop: &ActiveEventLoop, window: &Window, proxy: EventLoopProxy<HostWakeEvent>) -> Self {
        let h = ProxyHandler(window.id(), proxy);
        let adapter = accesskit_winit::Adapter::with_direct_handlers(event_loop, window, h.clone(), h.clone(), h);
        Self { adapter, bridge: AccessKitTreeBridge::new() }
    }
}

impl A11yWindowAdapter for AccessKitWinitAdapter {
    fn process_window_event(&mut self, window: &Window, event: &WindowEvent) { self.adapter.process_event(window, event); }
    fn is_active(&self) -> bool { self.bridge.is_active() }
    fn advance_epoch(&mut self) { self.bridge.advance_epoch(); }

    fn sync_incremental(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        backend: &ShellSkiaBackend,
        scale_factor: f32,
        window_title: &str,
        dirty_nodes: &[NodeId],
        force_geometry_or_scroll: bool,
    ) {
        let geo = SkiaA11yGeometry::new(store, backend, scale_factor);
        if let Some(update) = self.bridge.sync_changes_with_dirty(store, changes, &geo, window_title, dirty_nodes, force_geometry_or_scroll) {
            self.adapter.update_if_active(|| update);
        }
    }

    fn handle_event(
        &mut self,
        payload: Box<dyn Any + Send>,
        store: &NodeStore,
        backend: &ShellSkiaBackend,
        scale_factor: f32,
        window_title: &str,
        store_generation_changed: bool,
    ) -> A11yEventOutcome {
        let Ok(ev) = payload.downcast::<ProxyA11yEvent>() else { return A11yEventOutcome::None; };
        match *ev {
            ProxyA11yEvent::InitialTreeRequested => {
                self.bridge.activate();
                let geo = SkiaA11yGeometry::new(store, backend, scale_factor);
                let update = self.bridge.build_full_tree_update(store, &geo, window_title);
                self.adapter.update_if_active(|| update);
                A11yEventOutcome::Activated
            }
            ProxyA11yEvent::Deactivated => {
                self.bridge.deactivate();
                A11yEventOutcome::Deactivated
            }
            ProxyA11yEvent::ActionRequested(req) if !store_generation_changed => {
                self.bridge.translate_action(&req).map_or(A11yEventOutcome::None, A11yEventOutcome::Action)
            }
            ProxyA11yEvent::ActionRequested(_) => A11yEventOutcome::None,
        }
    }
}
