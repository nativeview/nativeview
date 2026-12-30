//! Test-only harness re-exporting [`nativeview_backend_skia_desktop`] + [`crate::host_services`]
//! helpers for `hosts/skia-shell`'s end-to-end capability integration tests.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use accesskit::TreeUpdate;
use nativeview_abi::{
    NodeId, NvHostCallbacks, SurfaceToken, NV_DIRECT_EVENT_FLAG_RETAINED,
};
use nativeview_accessibility::{AccessKitTreeBridge, ResolvedA11yAction as ModResolvedA11yAction};
use nativeview_app_scene::{AppSceneService, HostAppScene, ResolvedStatusAnchor, ScreenRect};
pub(crate) use nativeview_backend_skia_desktop::{
    physical_size, write_pixel_buffer_png, write_pixel_buffer_ppm, CoreHostServices, DesktopApp,
    DesktopHostBridge, DesktopHostError, DesktopHostEvent, DesktopPreviewOptions, DesktopSession,
    DesktopWindowHost, HotAppSlot, HotReloadClient, LayoutEngineChoice, RuntimeAppDesktopBridge,
};
use nativeview_camera_skia::CameraFrameHub;
use nativeview_desktop_menu::DesktopMenuService;
use nativeview_host_services::{HostServiceProvider, ServiceSlots, TypedEventBus};
use nativeview_inspector_skia::{InspectorFlags, InspectorNodeSnapshot};
use nv_runtime::direct::nv_runtime_direct_event_sink;
use nativeview_system_env::{
    emit_system_env_locale_changed, encode_locale_changed_event, LocaleSnapshot, SystemEnvService,
    SystemEnvBridge, ThemeSnapshot, EVENT_LOCALE_CHANGED, NV_MOD_SYSTEM_ENV_SERVICE_ID,
};

use crate::a11y_adapter::SkiaA11yGeometry;
use crate::services::{SkiaHostServices, SkiaSystemEnvBackend};
use crate::adapters::{map_bar_edge, ContextMenuOverlayAdapter, SkiaInspectorOverlay};

pub(crate) mod multi_window {
    pub(crate) use super::headless_multi_window_tests::HeadlessMultiWindowHost;
    pub(crate) use nativeview_backend_skia_desktop::multi_window::{
        CloseVetoHandler, SecondaryAppFactory,
    };
}

pub(crate) mod session {
    use std::path::Path;
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_engine::{Frame0Footer, Frame0Meta, StoreWireReplica, Viewport};
    use nativeview_layout::DynLayoutEngine;
    pub(crate) use nativeview_backend_skia_desktop::session::{
        DesktopSession, ShellSkiaBackend,
    };
    use nativeview_backend_skia_desktop::{DesktopHostBridge, DesktopHostError, LayoutEngineChoice};

    pub(crate) fn new_shell_skia_replica_with_layout(
        surface_id: SurfaceId,
        viewport: Viewport,
        layout: DynLayoutEngine,
    ) -> StoreWireReplica<ShellSkiaBackend> {
        let mut replica = nativeview_backend_skia_desktop::session::new_shell_skia_replica_with_layout(
            surface_id,
            viewport,
            layout,
        );
        crate::services::register_shell_skia_capabilities(replica.backend_mut());
        replica
    }

    struct TablesOnlyBridge {
        core: std::sync::Arc<nativeview_backend_skia_desktop::CoreHostServices>,
    }

    impl DesktopHostBridge for TablesOnlyBridge {
        fn core_services(&self) -> &std::sync::Arc<nativeview_backend_skia_desktop::CoreHostServices> {
            &self.core
        }
        fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
            crate::services::register_shell_skia_capabilities(backend);
        }
    }

    pub(crate) fn prewarm_frame0_into_replica(
        path: &Path,
        expected: Frame0Meta,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        layout_choice: LayoutEngineChoice,
    ) -> Result<
        (StoreWireReplica<ShellSkiaBackend>, nativeview_backend_skia::PixelBuffer, Frame0Footer),
        DesktopHostError,
    > {
        let bridge = TablesOnlyBridge {
            core: nativeview_backend_skia_desktop::CoreHostServices::new(),
        };
        nativeview_backend_skia_desktop::session::prewarm_frame0_into_replica(
            path,
            expected,
            surface_id,
            viewport,
            clear_color,
            layout_choice,
            Some(&bridge),
        )
    }
}

pub(crate) fn locale_to_host_event(locale: &LocaleSnapshot) -> DesktopHostEvent {
    let payload = encode_locale_changed_event(locale).unwrap_or_default();
    DesktopHostEvent::DirectEvent {
        service_id: NV_MOD_SYSTEM_ENV_SERVICE_ID,
        event_id: EVENT_LOCALE_CHANGED,
        flags: NV_DIRECT_EVENT_FLAG_RETAINED,
        payload,
        reduce_animations: None,
        font_scale_x1000: None,
    }
}

/// Drives async work the way a woken host loop does (poll + render) until `done` holds; real
/// `nativeview-timer` delays (tooltip open/close) elapse in wall-clock time. Fails after 5 s without
/// a frame, so an animation is not cut off when debug-build frames are slow, or after 60 s in all.
fn pump_async_until<A: DesktopApp>(session: &mut DesktopSession<A>, what: &str, done: impl Fn(&DesktopSession<A>) -> bool) {
    let start = std::time::Instant::now();
    let mut last_frame = start;
    while !done(session) {
        assert!(last_frame.elapsed().as_secs() < 5, "no frame for 5 s while waiting for {what}");
        assert!(start.elapsed().as_secs() < 60, "timed out waiting for {what}");
        if session.app_mut().poll_async_work() {
            session.render_and_rasterize().expect("async frame");
            last_frame = std::time::Instant::now();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

/// A logically closed overlay stays mounted through its exit animation.
fn wait_for_unmount<A: DesktopApp>(session: &mut DesktopSession<A>, id: &str) {
    use nativeview_tables::TestIdExt;
    pump_async_until(session, id, |s| s.store().find_by_test_id(id).is_none());
}

pub(crate) trait DesktopSessionTestExt {
    fn attach_shell_capabilities(&mut self);
    fn attach_shell_capabilities_with_motion(&mut self, values: nativeview_motion::MotionValues);
    fn inspector_flags(&self) -> InspectorFlags;
    fn set_inspector_flags(&mut self, flags: InspectorFlags);
    fn inspector_set_node(&mut self, id: Option<NodeId>);
    fn inspector_snapshot_of(&self, id: NodeId) -> Option<InspectorNodeSnapshot>;
    fn inspector_state(&self) -> Option<&nativeview_inspector_skia::InspectorState>;
    fn register_camera_preview_hub(&mut self, hub: Arc<CameraFrameHub>);
    fn build_a11y_full_tree(&mut self, bridge: &mut AccessKitTreeBridge, title: &str) -> TreeUpdate;
    fn sync_a11y_incremental(
        &mut self,
        bridge: &mut AccessKitTreeBridge,
        title: &str,
        force: bool,
    ) -> Option<TreeUpdate>;
    fn dispatch_mod_a11y_action(&mut self, resolved: ModResolvedA11yAction) -> Result<bool, DesktopHostError>;
}

impl<A: DesktopApp> DesktopSessionTestExt for DesktopSession<A> {
    fn attach_shell_capabilities(&mut self) {
        self.attach_shell_capabilities_with_motion(nativeview_motion::MotionValues::global());
    }

    fn attach_shell_capabilities_with_motion(&mut self, values: nativeview_motion::MotionValues) {
        crate::services::register_shell_skia_capabilities_with_motion(self.backend_mut(), values);
        let cm = nativeview_context_menu_skia::ContextMenuSkiaSystem::new();
        self.backend_mut().register_table_system(cm.clone());
        let _ = self.report_host_environment();
        self.set_debug_overlay(Box::new(SkiaInspectorOverlay::new()));
        self.set_transient_overlay(Some(Box::new(ContextMenuOverlayAdapter::new(cm))));
    }

    fn inspector_flags(&self) -> InspectorFlags {
        InspectorFlags::from_bits_truncate(self.debug_overlay_flags_bits())
    }

    fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        self.set_debug_overlay_flags_bits(flags.bits());
    }

    fn inspector_set_node(&mut self, id: Option<NodeId>) {
        self.debug_overlay_set_node(id);
    }

    #[expect(clippy::disallowed_methods, reason = "test-only type-erased DebugOverlayHost boundary")]
    fn inspector_snapshot_of(&self, id: NodeId) -> Option<InspectorNodeSnapshot> {
        let overlay = self.debug_overlay().as_any().downcast_ref::<SkiaInspectorOverlay>()?;
        overlay.0.node_snapshot(self.backend(), self.store(), id)
    }

    #[expect(clippy::disallowed_methods, reason = "test-only type-erased DebugOverlayHost boundary")]
    fn inspector_state(&self) -> Option<&nativeview_inspector_skia::InspectorState> {
        let overlay = self.debug_overlay().as_any().downcast_ref::<SkiaInspectorOverlay>()?;
        overlay.0.state()
    }

    fn register_camera_preview_hub(&mut self, hub: Arc<CameraFrameHub>) {
        let _ = nativeview_camera_skia::register_camera_skia(self.backend_mut().table_registry_mut(), hub);
        if self.store().frame() > 0 {
            let (store, backend) = self.replica_mut().store_and_backend_mut();
            let _ = nativeview_engine::StoreBackend::commit(backend, store, &nativeview_store::ChangeSet::default());
            self.mark_pixel_buffer_dirty();
        }
    }

    fn build_a11y_full_tree(&mut self, bridge: &mut AccessKitTreeBridge, title: &str) -> TreeUpdate {
        let geo = SkiaA11yGeometry::new(self.store(), self.backend(), self.viewport().scale_factor);
        let update = bridge.build_full_tree_update(self.store(), &geo, title);
        self.mark_a11y_full_synced();
        update
    }

    fn sync_a11y_incremental(
        &mut self,
        bridge: &mut AccessKitTreeBridge,
        title: &str,
        force: bool,
    ) -> Option<TreeUpdate> {
        let active = bridge.is_active();
        self.sync_a11y_with(active, force, |store, changes, backend, scale, dirty, f| {
            let geo = SkiaA11yGeometry::new(store, backend, scale);
            bridge.sync_changes_with_dirty(store, changes, &geo, title, dirty, f)
        })
        .flatten()
    }

    fn dispatch_mod_a11y_action(
        &mut self,
        resolved: ModResolvedA11yAction,
    ) -> Result<bool, DesktopHostError> {
        self.dispatch_a11y_action(resolved)
    }
}

impl SkiaHostServices {
    pub(crate) fn with_slots_and_provider(
        slots: ServiceSlots,
        inner: Arc<dyn HostServiceProvider>,
    ) -> Arc<Self> {
        let live_source = slots.get::<SystemEnvService>().cloned();
        let initial_theme = live_source.as_ref().and_then(|e| e.theme_snapshot().ok()).unwrap_or_default();
        let initial_locale = live_source.as_ref().and_then(|e| e.get_locale().ok()).unwrap_or_default();
        let cached_env = Arc::new(SkiaSystemEnvBackend {
            theme: Mutex::new(initial_theme),
            surface_scales: Mutex::new(BTreeMap::new()),
            locale: Mutex::new(initial_locale),
            live_source,
        });
        let app_scene = HostAppScene::new(nv_runtime_direct_event_sink());
        if let Some(menu) = slots.get::<DesktopMenuService>().cloned() {
            app_scene.set_anchor_resolver(Some(Arc::new(move |tray_id| {
                let anchor = menu.get_tray_anchor_rect(tray_id).ok().flatten()?;
                Some(ResolvedStatusAnchor {
                    rect: ScreenRect { x: anchor.x, y: anchor.y, width: anchor.width, height: anchor.height },
                    bar_edge: map_bar_edge(anchor.bar_edge),
                    display_id: nativeview_app_scene::coordinator::DisplayId(anchor.display_id),
                })
            })));
        }
        let mut slots = slots.with_override(Arc::new(SystemEnvService::new(Arc::clone(&cached_env))));
        if slots.get::<AppSceneService>().is_none() {
            slots = slots.with_override(Arc::new(AppSceneService::new(Arc::clone(&app_scene))));
        }
        Self::assemble(
            CoreHostServices::with_provider(inner),
            slots, app_scene, cached_env, None, None, None, None, Arc::new(CameraFrameHub::new()), true,
        )
    }

    pub(crate) fn with_provider(inner: Arc<dyn HostServiceProvider>) -> Arc<Self> {
        let cached_env = Arc::new(SkiaSystemEnvBackend {
            theme: Mutex::new(ThemeSnapshot::default()),
            surface_scales: Mutex::new(BTreeMap::new()),
            locale: Mutex::new(LocaleSnapshot::default()),
            live_source: None,
        });
        let app_scene = HostAppScene::new(nv_runtime_direct_event_sink());
        let slots = ServiceSlots::builder()
            .set_value(SystemEnvService::new(Arc::clone(&cached_env)))
            .set_value(AppSceneService::new(Arc::clone(&app_scene)))
            .build();
        Self::assemble(
            CoreHostServices::with_provider(inner),
            slots, app_scene, cached_env, None, None, None, None, Arc::new(CameraFrameHub::new()), false,
        )
    }

    pub(crate) fn slots(&self) -> &ServiceSlots { &self.slots }
    pub(crate) fn typed_events(&self) -> &Arc<TypedEventBus> { self.core.typed_events() }
    pub(crate) fn app_scene(&self) -> &Arc<HostAppScene> { &self.app_scene }
    pub(crate) fn callbacks(&self) -> NvHostCallbacks { self.core.callbacks() }
    pub(crate) fn take_pending_inspector(&self) -> Option<(u64, Option<u8>)> { self.core.take_pending_overlay() }
    pub(crate) fn update_locale(&self, locale: LocaleSnapshot) -> LocaleSnapshot {
        *self.cached_env.locale.lock().unwrap_or_else(|e| e.into_inner()) = locale.clone();
        SystemEnvBridge::publish_locale_snapshot(self.core.typed_events(), locale.clone());
        let _ = emit_system_env_locale_changed(nv_runtime_direct_event_sink(), SurfaceToken::NULL, locale.clone());
        locale
    }
}

impl HostServiceProvider for SkiaHostServices {
    fn invoke_raw_with_id(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<nativeview_host_services::InvokeResult, nativeview_host_services::ServiceError> {
        self.core.invoke_raw_with_id(service_id, method_id, request_id, request)
    }

    fn invoke_raw_with_id_for_owner(
        &self,
        owner_tag: u64,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        request: &[u8],
    ) -> Result<nativeview_host_services::InvokeResult, nativeview_host_services::ServiceError> {
        self.core
            .invoke_raw_with_id_for_owner(owner_tag, service_id, method_id, request_id, request)
    }

    fn channel_publish(
        &self,
        channel_id: u32,
        retain: bool,
        payload: &[u8],
    ) -> Result<(), nativeview_host_services::ServiceError> {
        self.core.channel_publish(channel_id, retain, payload)
    }

    fn poll_host_events(&self) -> Vec<nativeview_host_services::HostEvent> {
        self.core.poll_host_events()
    }

    fn typed_event_bus(&self) -> Option<&TypedEventBus> {
        self.core.typed_event_bus()
    }

    fn host_completion_sink(&self) -> Option<&nativeview_host_services::CompletionSink> {
        self.core.host_completion_sink()
    }

    fn typed_service(
        &self,
        service_id: u32,
        method_id: u32,
        type_id: std::any::TypeId,
    ) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.core.typed_service(service_id, method_id, type_id)
    }

    fn take_async_response(
        &self,
        request_id: u64,
    ) -> Option<Result<Vec<u8>, nativeview_host_services::ServiceError>> {
        self.core.take_async_response(request_id)
    }

    fn cancel_pending(&self) -> usize {
        self.core.cancel_pending()
    }

    fn discard_pending(&self) -> usize {
        self.core.discard_pending()
    }

    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.core.discard_pending_for_owner(owner_tag)
    }
}

mod a11y_tests;
mod app_scene_tests;
mod camera_preview_tests;
mod conformance_tests;
mod context_menu_tests;
mod context_menu_touch_tests;
mod headless_multi_window_tests;
mod hidpi_isolation_tests;
mod env_tests;
mod reload_tests;
mod services_tests;
mod inspector_e2e_tests;
mod key_routing_tests;
mod kitchen_sink;
mod multi_window_tests;
mod reactive_app_tests;
mod tests;
mod virtualization_tests;
