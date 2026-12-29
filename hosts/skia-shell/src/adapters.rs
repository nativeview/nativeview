//! Thin module-to-backend adapters for `hosts/skia-shell`:
//! `SkiaInspector` -> [`DebugOverlayHost`], `FallbackClipboard` -> [`TextExchange`], and
//! `AppSceneCommand` -> [`DesktopSceneCommand`].

use std::any::Any;
use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::{
    EventBatchBuf, EventFlags, NodeId, ScrubTarget, SurfaceId, TimestampUs,
    MAX_PASTE_FILES, MAX_PASTE_PAYLOAD_BYTES, NV_PASTE_FILE_HEADER_BYTES, NV_PASTE_HEADER_BYTES,
};
use nativeview_app_scene::{
    AppPresence as ModAppPresence, AppSceneCommand, DismissPolicy as ModDismissPolicy,
    FlyoutSizing as ModFlyoutSizing, ScreenRect, SurfaceMaterial as ModSurfaceMaterial,
    SurfaceOpenSpec, SurfaceRole,
};
use nativeview_backend_skia::PaintLayer;
use nativeview_backend_skia_desktop::{
    DebugOverlayHost, DesktopSceneCommand, DesktopSurfaceRole, OverlayInputOutcome,
    ShellSkiaBackend, SurfaceOpenRequest, TextExchange, TransientOverlayHost,
};
use nativeview_clipboard::{ClipboardBackend, FallbackClipboard, NativeClipboard};
use nativeview_engine::{PasteClipboardFile, PasteClipboardSnapshot};
use nativeview_context_menu::ContextMenu;
use nativeview_context_menu_skia::{ContextMenuPaintLayer, ContextMenuSkiaSystem};
use nativeview_inspector_skia::{InspectorFlags, SkiaInspector};
use nativeview_splash::SplashState;
use nativeview_splash_skia::{SkiaSplashHost, SkiaSplashPaintLayer};
use nativeview_interop::{
    AppPresence, BarEdge, DismissPolicy, FlyoutSizing, SurfaceMaterial, WindowRect, WindowState,
};
use nativeview_store::{ChangeSet, NodeStore};

pub(crate) fn screen_to_window_rect(r: ScreenRect) -> WindowRect { WindowRect::new(r.x, r.y, r.width, r.height) }

const PRESENCE_PAIRS: [(ModAppPresence, AppPresence); 3] = [
    (ModAppPresence::Standard, AppPresence::Standard),
    (ModAppPresence::Accessory, AppPresence::Accessory),
    (ModAppPresence::Adaptive, AppPresence::Adaptive),
];

pub(crate) fn map_presence_from_mod(p: ModAppPresence) -> AppPresence {
    PRESENCE_PAIRS.iter().find(|&&(m, _)| m == p).map_or(AppPresence::Standard, |&(_, a)| a)
}

pub(crate) fn map_presence_to_mod(p: AppPresence) -> ModAppPresence {
    PRESENCE_PAIRS.iter().find(|&&(_, a)| a == p).map_or(ModAppPresence::Standard, |&(m, _)| m)
}

const MATERIAL_PAIRS: [(ModSurfaceMaterial, SurfaceMaterial); 4] = [
    (ModSurfaceMaterial::Opaque, SurfaceMaterial::Opaque),
    (ModSurfaceMaterial::Transparent, SurfaceMaterial::Transparent),
    (ModSurfaceMaterial::PopoverVibrancy, SurfaceMaterial::PopoverVibrancy),
    (ModSurfaceMaterial::WindowBackdrop, SurfaceMaterial::WindowBackdrop),
];

#[cfg(target_os = "macos")]
pub(crate) fn map_material_to_mod(m: SurfaceMaterial) -> ModSurfaceMaterial {
    MATERIAL_PAIRS.iter().find(|&&(_, s)| s == m).map_or(ModSurfaceMaterial::Opaque, |&(mm, _)| mm)
}

fn map_material_from_mod(m: ModSurfaceMaterial) -> SurfaceMaterial {
    MATERIAL_PAIRS.iter().find(|&&(mm, _)| mm == m).map_or(SurfaceMaterial::Opaque, |&(_, s)| s)
}

pub(crate) fn map_bar_edge(edge: nativeview_desktop_menu::BarEdge) -> BarEdge {
    const EDGES: [(nativeview_desktop_menu::BarEdge, BarEdge); 5] = [
        (nativeview_desktop_menu::BarEdge::Unknown, BarEdge::Unknown),
        (nativeview_desktop_menu::BarEdge::Top, BarEdge::Top),
        (nativeview_desktop_menu::BarEdge::Bottom, BarEdge::Bottom),
        (nativeview_desktop_menu::BarEdge::Left, BarEdge::Left),
        (nativeview_desktop_menu::BarEdge::Right, BarEdge::Right),
    ];
    EDGES.iter().find(|&&(m, _)| m == edge).map_or(BarEdge::Unknown, |&(_, e)| e)
}

fn map_open_spec(spec: SurfaceOpenSpec) -> SurfaceOpenRequest {
    SurfaceOpenRequest {
        surface_key: spec.surface_key,
        initial_props: spec.initial_props,
        role: match spec.role {
            SurfaceRole::Primary | SurfaceRole::Secondary => DesktopSurfaceRole::Standard,
            SurfaceRole::AnchoredFlyout => DesktopSurfaceRole::AnchoredFlyout,
            SurfaceRole::FloatingPanel => DesktopSurfaceRole::FloatingPanel,
            SurfaceRole::PictureInPicture => DesktopSurfaceRole::PictureInPicture,
            SurfaceRole::Sheet => DesktopSurfaceRole::Other,
        },
        sizing: match spec.sizing { ModFlyoutSizing::Fixed => FlyoutSizing::Fixed, ModFlyoutSizing::Intrinsic => FlyoutSizing::Intrinsic },
        dismiss: match spec.dismiss { ModDismissPolicy::Manual => DismissPolicy::Manual, ModDismissPolicy::Transient => DismissPolicy::Transient },
        material: map_material_from_mod(spec.material),
        follow_active_space: spec.follow_active_space,
        initial_bounds: screen_to_window_rect(spec.initial_bounds),
        min_size: spec.min_size.map(|s| (s.width, s.height)),
        max_size: spec.max_size.map(|s| (s.width, s.height)),
    }
}

pub(crate) fn map_app_scene_command(cmd: AppSceneCommand) -> DesktopSceneCommand {
    match cmd {
        AppSceneCommand::SetPresence { effective, .. } => {
            DesktopSceneCommand::SetPresence(map_presence_from_mod(effective))
        }
        AppSceneCommand::RequestAppQuit => DesktopSceneCommand::RequestAppQuit,
        AppSceneCommand::OpenSurface { surface_id, spec, presentation, computed_bounds } => {
            DesktopSceneCommand::OpenSurface {
                surface_id,
                spec: map_open_spec(spec),
                presentation,
                computed_bounds: screen_to_window_rect(computed_bounds),
            }
        }
        AppSceneCommand::ShowSurface { surface_id, spec, computed_bounds } => {
            DesktopSceneCommand::ShowSurface {
                surface_id,
                spec: map_open_spec(spec),
                computed_bounds: computed_bounds.map(screen_to_window_rect),
            }
        }
        AppSceneCommand::HibernateSurface { surface_id } => DesktopSceneCommand::HibernateSurface { surface_id },
        AppSceneCommand::CloseSurface { closed_ids, .. } => DesktopSceneCommand::CloseSurface { closed_ids },
        AppSceneCommand::FocusSurface { surface_id } => DesktopSceneCommand::FocusSurface { surface_id },
        AppSceneCommand::SetTitle { surface_id, title } => DesktopSceneCommand::SetTitle { surface_id, title },
        AppSceneCommand::SetBounds { surface_id, bounds } => {
            DesktopSceneCommand::SetBounds { surface_id, bounds: screen_to_window_rect(bounds) }
        }
        AppSceneCommand::ApplyMorphFrame { surface_id, frame } => {
            DesktopSceneCommand::SetBounds { surface_id, bounds: screen_to_window_rect(frame.bounds) }
        }
        AppSceneCommand::SetSceneState { surface_id, state } => DesktopSceneCommand::SetSceneState {
            surface_id,
            state: [
                WindowState::Normal,
                WindowState::Minimized,
                WindowState::Maximized,
                WindowState::Fullscreen,
                WindowState::Hibernated,
            ][state as usize],
        },
        AppSceneCommand::ReanchorFlyout { surface_id, bounds } => {
            DesktopSceneCommand::ReanchorFlyout { surface_id, bounds: screen_to_window_rect(bounds) }
        }
        AppSceneCommand::RespondCloseRequest { allow, closed_ids, .. } => {
            DesktopSceneCommand::RespondCloseRequest { allow, closed_ids }
        }
    }
}

pub(crate) struct ShellSplashOverlay {
    host: Arc<SkiaSplashHost>,
    layer: SkiaSplashPaintLayer,
    started_at: Instant,
    was_animating: bool,
    first_frame_notified: bool,
}

impl ShellSplashOverlay {
    fn new(host: Arc<SkiaSplashHost>) -> Self {
        let layer = host.paint_layer();
        Self {
            host,
            layer,
            started_at: Instant::now(),
            was_animating: false,
            first_frame_notified: false,
        }
    }

    fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }
}

pub(crate) struct SkiaInspectorOverlay(pub(crate) SkiaInspector, Option<ShellSplashOverlay>);

impl SkiaInspectorOverlay {
    #[cfg(test)]
    pub(crate) fn new() -> Self { Self(SkiaInspector::new(), None) }

    pub(crate) fn with_splash(splash: Arc<SkiaSplashHost>) -> Self {
        Self(SkiaInspector::new(), Some(ShellSplashOverlay::new(splash)))
    }
}

impl DebugOverlayHost for SkiaInspectorOverlay {
    fn flags_bits(&self) -> u8 { self.0.flags().bits() }
    fn is_pick_mode(&self) -> bool { self.0.flags().contains(InspectorFlags::PICKER_MODE) }
    fn is_shortcut(&self, key: &str, code: &str, modifiers: EventFlags) -> bool {
        InspectorFlags::is_toggle_shortcut(key, code, modifiers)
    }
    fn set_flags_bits(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, bits: u8) {
        self.0.set_flags_with_store(backend, store, InspectorFlags::from_bits_truncate(bits));
    }
    fn set_flags_bits_no_store(&mut self, backend: &mut ShellSkiaBackend, bits: u8) {
        self.0.set_flags(backend, InspectorFlags::from_bits_truncate(bits));
    }
    fn flip_enabled(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> u8 {
        let next = if self.0.flags().is_enabled() { InspectorFlags::NONE } else { InspectorFlags::ALL };
        self.0.set_flags_with_store(backend, store, next);
        next.bits()
    }
    fn reset(&mut self) { self.0.reset(); }
    fn record_commit(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, changes: &ChangeSet) {
        self.0.record_commit(backend, store, changes);
        if let Some(splash) = &mut self.1 {
            let vp = backend.viewport();
            splash.host.set_viewport(vp.width, vp.height);
            if !splash.first_frame_notified {
                splash.first_frame_notified = true;
                let _ = splash.host.notify_first_frame();
            }
        }
    }
    fn hover_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.0.hover_at(backend, store, x, y)
    }
    fn hovered_node(&self) -> Option<NodeId> { self.0.state().and_then(|s| s.hovered_node) }
    fn pin_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        let hit = self.0.pin_at(backend, store, x, y);
        let next = self.0.flags().without(InspectorFlags::PICKER_MODE);
        self.0.set_flags_with_store(backend, store, next);
        hit
    }
    fn handle_escape(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> bool {
        let flags = self.0.flags();
        if !flags.is_enabled() { return false; }
        if flags.contains(InspectorFlags::PICKER_MODE) {
            self.0.set_flags_with_store(backend, store, flags.without(InspectorFlags::PICKER_MODE));
            self.0.set_hovered_node(None);
            return true;
        }
        if self.0.state().is_some_and(|s| s.pinned_node.is_some()) {
            self.0.clear_pin();
            self.0.set_hovered_node(None);
            return true;
        }
        false
    }
    fn clear_hover(&mut self) -> bool {
        let Some(state) = self.0.state() else { return false; };
        if state.hovered_node.is_none() { return false; }
        let had_pin = state.pinned_node.is_some();
        self.0.set_hovered_node(None);
        !had_pin
    }
    fn clear_pin(&mut self) { self.0.clear_pin(); }
    fn set_selected_node(&mut self, id: Option<NodeId>) { self.0.set_inspected_node(id); }
    fn selected_node(&self) -> Option<NodeId> { self.0.state().and_then(|s| s.pinned_node) }
    fn set_hovered_node(&mut self, id: Option<NodeId>) { self.0.set_hovered_node(id); }
    fn heat_of(&self, id: NodeId) -> Option<(u32, u32, u32)> {
        self.0
            .state()
            .and_then(|s| s.heat.heat_of(id))
            .map(|h| (h.dirty_commits, h.paint_reemits, h.layout_commits))
    }
    fn needs_next_frame(&self) -> bool {
        self.0.needs_next_frame() || self.1.as_ref().is_some_and(|s| s.host.is_animating())
    }
    fn advance_frame(&mut self) -> bool {
        let mut changed = self.0.advance_frame();
        if let Some(splash) = &mut self.1 {
            let active = splash.was_animating || splash.host.is_animating();
            if active {
                let frame = splash.host.tick(splash.elapsed_ms());
                splash.was_animating = frame.state == SplashState::Hiding;
                changed = true;
            }
        }
        changed
    }
    fn prepare_overlays(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, last_record_us: u64) {
        let _ = self.0.build_overlays(backend, store, last_record_us);
        if let Some(splash) = &mut self.1 {
            let vp = backend.viewport();
            splash.host.set_viewport(vp.width, vp.height);
            if splash.host.is_animating() {
                let frame = splash.host.tick(splash.elapsed_ms());
                splash.was_animating = frame.state == SplashState::Hiding;
            }
        }
    }
    fn overlay_layer(&self) -> Option<&dyn PaintLayer> {
        if let Some(splash) = &self.1
            && splash.host.is_visible()
        {
            return Some(&splash.layer as &dyn PaintLayer);
        }
        self.0.overlays().map(|o| o as &dyn PaintLayer)
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

pub(crate) struct ClipboardTextExchange(pub(crate) FallbackClipboard<Arc<NativeClipboard>>);

fn guess_paste_mime(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("txt" | "md") => "text/plain",
        Some("html" | "htm") => "text/html",
        Some("json") => "application/json",
        _ => "application/octet-stream",
    }
}

impl ClipboardTextExchange {
    fn read_paste_snapshot_once(&self) -> (PasteClipboardSnapshot, bool) {
        use std::io::Read as _;
        let (mut text, mut html) = match self.0.read_rich().ok().flatten() {
            Some(r) => (r.plain_text, r.html),
            None => (self.0.read_text().ok().flatten(), None),
        };
        let mut truncated = false;
        let cap = MAX_PASTE_PAYLOAD_BYTES.saturating_sub(NV_PASTE_HEADER_BYTES as usize);
        if text.as_ref().is_some_and(|t| t.len() > cap) {
            text = None;
            truncated = true;
        }
        let mut budget = cap.saturating_sub(text.as_ref().map_or(0, String::len));
        if html.as_ref().is_some_and(|h| h.len() > budget) {
            html = None;
            truncated = true;
        }
        budget = budget.saturating_sub(html.as_ref().map_or(0, String::len));
        let mut files = Vec::new();
        let mut did_multi_format_read = false;
        if let Ok(Some(paths)) = self.0.read_files() {
            did_multi_format_read |= !paths.is_empty();
            for p_str in paths {
                if files.len() >= MAX_PASTE_FILES {
                    truncated = true;
                    break;
                }
                let path = std::path::Path::new(&p_str);
                let Ok(file) = std::fs::File::open(path) else { continue };
                let Ok(meta) = file.metadata() else { continue };
                if !meta.is_file() { continue; }
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_owned();
                let mime = guess_paste_mime(path).to_owned();
                let overhead = (NV_PASTE_FILE_HEADER_BYTES as usize)
                    .saturating_add(name.len())
                    .saturating_add(mime.len());
                if overhead > budget || meta.len() > (budget - overhead) as u64 {
                    truncated = true;
                    continue;
                }
                let max_bytes = budget - overhead;
                let mut bytes = Vec::with_capacity((meta.len() as usize).min(max_bytes));
                if file.take((max_bytes as u64).saturating_add(1)).read_to_end(&mut bytes).is_err() {
                    continue;
                }
                if bytes.len() > max_bytes {
                    truncated = true;
                    continue;
                }
                budget -= overhead.saturating_add(bytes.len());
                files.push(PasteClipboardFile { name, mime, bytes });
            }
        }
        if files.is_empty()
            && let Ok(Some(png)) = self.0.read_image_png()
            && !png.is_empty()
        {
            did_multi_format_read = true;
            let name = "clipboard.png".to_owned();
            let mime = "image/png".to_owned();
            let need = (NV_PASTE_FILE_HEADER_BYTES as usize)
                .saturating_add(name.len())
                .saturating_add(mime.len())
                .saturating_add(png.len());
            if need <= budget {
                files.push(PasteClipboardFile { name, mime, bytes: png });
            } else {
                truncated = true;
            }
        }
        (PasteClipboardSnapshot { text, html, files, truncated }, did_multi_format_read)
    }
}

impl TextExchange for ClipboardTextExchange {
    fn get_text(&mut self) -> Option<String> { self.0.read_text().ok().flatten() }
    fn set_text(&mut self, text: &str) -> bool { self.0.write_text(text).is_ok() }
    fn get_paste_snapshot(&mut self) -> PasteClipboardSnapshot {
        // Best-effort coherence across OS clipboard APIs without a cross-format atomic
        // transaction: when multi-format sub-reads ran (files/images), verify plain text did not
        // change concurrently mid-read and retry once if it did.
        let (snap, multi) = self.read_paste_snapshot_once();
        if multi && self.0.read_text().ok().flatten() != snap.text {
            return self.read_paste_snapshot_once().0;
        }
        snap
    }
}

pub(crate) struct ContextMenuOverlayAdapter {
    system: ContextMenuSkiaSystem,
    layer: ContextMenuPaintLayer,
}

impl ContextMenuOverlayAdapter {
    pub(crate) fn new(system: ContextMenuSkiaSystem) -> Self {
        Self { system, layer: ContextMenuPaintLayer::new() }
    }
}

impl TransientOverlayHost for ContextMenuOverlayAdapter {
    fn is_open(&self) -> bool { self.system.is_open() }
    fn try_open_at(&mut self, store: &NodeStore, target: NodeId, x: f32, y: f32, view_w: f32, view_h: f32, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf, touch: bool) -> bool {
        self.system.open_for_ancestor(store, target, x, y, view_w, view_h, surface, timestamp, events, touch)
    }
    fn try_open_in_backend(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, target: NodeId, x: f32, y: f32, view_w: f32, view_h: f32, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf, touch: bool) -> bool {
        self.system.open_for_ancestor_in_backend(backend, store, target, x, y, view_w, view_h, surface, timestamp, events, touch)
    }
    fn long_press_trigger(&self) -> Option<fn(&NodeStore, NodeId) -> bool> {
        Some(|store, node| store.try_row::<ContextMenu>(node).is_some_and(|m| !m.disabled()))
    }
    fn handle_pointer_move(&mut self, x: f32, y: f32) -> OverlayInputOutcome {
        if !self.system.is_open() { return OverlayInputOutcome::default(); }
        OverlayInputOutcome { consumed: true, visual_changed: self.system.handle_pointer_move(x, y) }
    }
    fn handle_pointer_move_at(&mut self, x: f32, y: f32, now_ms: u64) -> OverlayInputOutcome {
        if !self.system.is_open() { return OverlayInputOutcome::default(); }
        OverlayInputOutcome {
            consumed: true,
            visual_changed: self.system.handle_pointer_move_at(x, y, now_ms.saturating_mul(1_000)),
        }
    }
    fn next_tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        match self.system.dwell_remaining_ms(now_ms.saturating_mul(1_000)) {
            None => nativeview_engine::TickDemand::Idle,
            Some(0) => nativeview_engine::TickDemand::NextFrame,
            Some(ms) => nativeview_engine::TickDemand::AfterMs(ms),
        }
    }
    fn tick(&mut self, now_ms: u64) -> bool {
        self.system.tick_at(now_ms.saturating_mul(1_000))
    }
    fn handle_pointer_down(&mut self, x: f32, y: f32, _button: u8, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> OverlayInputOutcome {
        let consumed = self.system.handle_pointer_down(x, y, surface, timestamp, events);
        OverlayInputOutcome { consumed, visual_changed: consumed }
    }
    fn handle_pointer_down_in_backend(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, x: f32, y: f32, _button: u8, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> OverlayInputOutcome {
        let consumed = self.system.handle_pointer_down_in_backend(backend, store, x, y, surface, timestamp, events);
        OverlayInputOutcome { consumed, visual_changed: consumed }
    }
    fn scrub_target(&self, x: f32, y: f32) -> Option<ScrubTarget> { self.system.scrub_target(x, y) }
    fn scrub_target_in_backend(&self, backend: &ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<ScrubTarget> {
        self.system.scrub_target_in_backend(backend, store, x, y)
    }
    fn handle_key(&mut self, key: &str, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> OverlayInputOutcome {
        let consumed = self.system.handle_key(key, surface, timestamp, events);
        OverlayInputOutcome { consumed, visual_changed: consumed }
    }
    fn handle_key_in_backend(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, key: &str, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> OverlayInputOutcome {
        let consumed = self.system.handle_key_in_backend(backend, store, key, surface, timestamp, events);
        OverlayInputOutcome { consumed, visual_changed: consumed }
    }
    fn dismiss(&mut self, surface: SurfaceId, timestamp: TimestampUs, events: Option<&mut EventBatchBuf>) -> bool {
        self.system.dismiss(surface, timestamp, events)
    }
    fn sync_after_commit(&mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> bool {
        self.system.sync_from_store_with_events(store, surface, timestamp, events)
    }
    fn sync_after_commit_in_backend(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs, events: &mut EventBatchBuf) -> bool {
        self.system.sync_from_store_in_backend(backend, store, surface, timestamp, events)
    }
    fn prepare_paint(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, default_is_dark: bool) {
        self.layer.prepare_with_backend(&self.system, backend, store, default_is_dark);
    }
    fn paint_layer(&self) -> Option<&dyn PaintLayer> {
        self.layer.is_active().then_some(&self.layer as &dyn PaintLayer)
    }
}
