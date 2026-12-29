//! [`ViewDevToolsPlugin`]: wraps any normal NativeView `view!` closure inside an isolated
//! [`ReactiveSurface`] streaming `NV02` frames over [`nativeview_engine::devtools::DevToolsPlugin`].

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NodeId, PointerEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_engine::Viewport;
use nativeview_engine::devtools::{
    DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc,
    PluginSurfaceFrame, PluginUiEvent, PluginUiEventKind, PluginValue,
};
use nativeview_reactive::{LocalSignal, ScopeId, in_scope};

use super::kit::DtPalette;
use crate::{AnyView, ReactiveSurface};

/// Reactive context passed to a [`ViewDevToolsPlugin`]'s `view!` builder.
///
/// Every signal is owned by the plugin's isolated [`ReactiveSurface`] root scope, so reading them
/// inside closures automatically triggers fine-grained `NV02` delta updates whenever theme,
/// selection, viewport, or manual refresh ticks change.
#[derive(Clone, Copy)]
pub struct PluginUiContext {
    /// Active DevTools dark-mode toggle.
    pub dark_mode: LocalSignal<bool>,
    /// Currently selected node in the DevTools `Elements` tab, if any.
    pub selected_node: LocalSignal<Option<u32>>,
    /// Inspected app surface viewport.
    pub viewport: LocalSignal<Viewport>,
    /// Monotonic counter bumped on every `PollPluginUi` so non-reactive external snapshots refresh.
    pub refresh_tick: LocalSignal<u64>,
}

impl PluginUiContext {
    /// Returns the reactive [`DtPalette`] matching [`Self::dark_mode`].
    #[inline]
    pub fn palette(self) -> DtPalette {
        DtPalette::for_mode(self.dark_mode.get())
    }
}

type UiFactory = Box<dyn Fn(PluginUiContext) -> AnyView>;
type NodeSectionFactory =
    Box<dyn for<'a> Fn(NodeId, &PluginInspectContext<'a>, PluginUiContext) -> Option<AnyView>>;
type SyncFn = Box<dyn FnMut(&PluginInspectContext<'_>)>;
type SnapshotFn = Box<dyn FnMut(&PluginInspectContext<'_>) -> PluginValue>;
type ActionFn = Box<
    dyn FnMut(
        &str,
        &[(String, PluginValue)],
        &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String>,
>;

struct MountedPluginSurface {
    surface: ReactiveSurface,
    ctx: PluginUiContext,
    frame_seq: u64,
}

/// Ready-to-register [`DevToolsPlugin`] powered by regular NativeView `view!` + `NV02` wire deltas.
///
/// Works identically across docked Mode B, detached Mode A (`nv-devtools`), Web DOM, and remote
/// `nv pair` devices—plus optional headless `snapshot` / `invoke` callbacks for `nv debug` CLI
/// and `nv mcp` AI agent tools.
pub struct ViewDevToolsPlugin {
    meta: DevToolsPluginMeta,
    ui_factory: Option<UiFactory>,
    node_section_factory: Option<NodeSectionFactory>,
    on_sync: Option<SyncFn>,
    snapshot_fn: Option<SnapshotFn>,
    action_fn: Option<ActionFn>,
    mounted: Option<MountedPluginSurface>,
    node_section_seq: u64,
}

impl ViewDevToolsPlugin {
    /// Creates a new [`ViewDevToolsPlugin`] with a NativeView tab view builder.
    pub fn new(
        mut meta: DevToolsPluginMeta,
        ui: impl Fn(PluginUiContext) -> AnyView + 'static,
    ) -> Self {
        meta.has_ui = true;
        Self {
            meta,
            ui_factory: Some(Box::new(ui)),
            node_section_factory: None,
            on_sync: None,
            snapshot_fn: None,
            action_fn: None,
            mounted: None,
            node_section_seq: 0,
        }
    }

    /// Creates a headless-only plugin (no UI tab; useful for CLI / `nv mcp`-only tooling).
    pub fn headless(mut meta: DevToolsPluginMeta) -> Self {
        meta.has_ui = false;
        Self {
            meta,
            ui_factory: None,
            node_section_factory: None,
            on_sync: None,
            snapshot_fn: None,
            action_fn: None,
            mounted: None,
            node_section_seq: 0,
        }
    }

    /// Attaches a synchronization hook invoked with `&PluginInspectContext` immediately before
    /// mounting, polling, dispatching UI events, or rendering a node inspector section.
    ///
    /// Plugins inspecting live `NodeStore` tables can refresh a shared snapshot here before
    /// reactive UI closures read [`PluginUiContext::refresh_tick`].
    pub fn with_on_sync(mut self, f: impl FnMut(&PluginInspectContext<'_>) + 'static) -> Self {
        self.on_sync = Some(Box::new(f));
        self
    }

    /// Attaches an optional per-node inspector section rendered inside the `Elements` pane whenever
    /// a node is selected.
    pub fn with_node_section(
        self,
        section: impl Fn(NodeId, PluginUiContext) -> Option<AnyView> + 'static,
    ) -> Self {
        self.with_node_section_inspect(move |id, _ctx, ui| section(id, ui))
    }

    /// Attaches an optional per-node inspector section receiving `&PluginInspectContext` so the
    /// section builder can inspect live `NodeStore` tables directly for `node_id`.
    pub fn with_node_section_inspect(
        mut self,
        section: impl for<'a> Fn(NodeId, &PluginInspectContext<'a>, PluginUiContext) -> Option<AnyView>
        + 'static,
    ) -> Self {
        self.meta.has_node_inspector = true;
        self.node_section_factory = Some(Box::new(section));
        self
    }

    /// Attaches a headless structured snapshot callback for `nv debug plugin snapshot` and `nv mcp`.
    pub fn with_snapshot(
        mut self,
        f: impl FnMut(&PluginInspectContext<'_>) -> PluginValue + 'static,
    ) -> Self {
        self.snapshot_fn = Some(Box::new(f));
        self
    }

    /// Attaches a headless action dispatcher for `nv debug plugin invoke` and `nv mcp`.
    pub fn with_action_handler(
        mut self,
        f: impl FnMut(
            &str,
            &[(String, PluginValue)],
            &PluginInspectContext<'_>,
        ) -> Result<PluginValue, String>
        + 'static,
    ) -> Self {
        self.action_fn = Some(Box::new(f));
        self
    }

    fn sync_signals(
        mounted: &MountedPluginSurface,
        ctx: &PluginInspectContext<'_>,
        bump_tick: bool,
    ) {
        let ui = mounted.ctx;
        mounted.surface.run_in_runtime(|| {
            if ui.dark_mode.with_untracked(|v| *v) != ctx.dark_mode {
                ui.dark_mode.set(ctx.dark_mode);
            }
            let sel = ctx.selected_node.map(NodeId::raw);
            if ui.selected_node.with_untracked(|v| *v) != sel {
                ui.selected_node.set(sel);
            }
            if ui.viewport.with_untracked(|v| *v) != ctx.viewport {
                ui.viewport.set(ctx.viewport);
            }
            if bump_tick {
                let next = ui.refresh_tick.with_untracked(|v| *v).wrapping_add(1);
                ui.refresh_tick.set(next);
            }
        });
    }
}

impl DevToolsPlugin for ViewDevToolsPlugin {
    fn meta(&self) -> DevToolsPluginMeta {
        self.meta.clone()
    }

    fn snapshot(&mut self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        match self.snapshot_fn.as_mut() {
            Some(f) => f(ctx),
            None => PluginValue::Null,
        }
    }

    fn invoke(
        &mut self,
        action: &str,
        args: &[(String, PluginValue)],
        ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        match self.action_fn.as_mut() {
            Some(f) => f(action, args, ctx),
            None => Err(format!(
                "plugin `{}` does not handle action `{action}`",
                self.meta.id
            )),
        }
    }

    fn mount_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        if let Some(sync) = self.on_sync.as_mut() {
            sync(ctx);
        }
        let factory = self.ui_factory.as_ref()?;
        let surface_id = SurfaceId::from_raw_or_null(9001);
        let init_dark = ctx.dark_mode;
        let init_sel = ctx.selected_node.map(NodeId::raw);
        let init_vp = ctx.viewport;

        // Build signals inside the new surface's root scope before mounting the root view.
        let ctx_slot: std::rc::Rc<core::cell::Cell<Option<PluginUiContext>>> =
            std::rc::Rc::new(core::cell::Cell::new(None));
        let slot_for_init = std::rc::Rc::clone(&ctx_slot);
        let factory_ptr: *const dyn Fn(PluginUiContext) -> AnyView = factory.as_ref();

        // SAFETY: `factory_ptr` is only dereferenced synchronously during the immediate Frame-0
        // `reconcile` below while `self.ui_factory` remains alive and immovable on the heap.
        let mut surface = ReactiveSurface::new(surface_id, move || {
            let ui_ctx = PluginUiContext {
                dark_mode: LocalSignal::new_in_scope(ScopeId::ROOT, init_dark),
                selected_node: LocalSignal::new_in_scope(ScopeId::ROOT, init_sel),
                viewport: LocalSignal::new_in_scope(ScopeId::ROOT, init_vp),
                refresh_tick: LocalSignal::new_in_scope(ScopeId::ROOT, 0),
            };
            slot_for_init.set(Some(ui_ctx));
            // SAFETY: invoked synchronously inside `mount_ui`'s Frame-0 reconcile below.
            unsafe { (&*factory_ptr)(ui_ctx) }
        });

        let nv02_bytes = surface.render_nv02_slice(FrameId(1)).to_vec();
        let ui_ctx = ctx_slot.get()?;
        self.mounted = Some(MountedPluginSurface {
            surface,
            ctx: ui_ctx,
            frame_seq: 1,
        });
        Some(PluginSurfaceFrame {
            plugin_id: self.meta.id.clone(),
            reset: true,
            revision: 1,
            nv02_bytes,
        })
    }

    fn poll_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        if self.mounted.is_none() {
            return self.mount_ui(ctx);
        }
        if let Some(sync) = self.on_sync.as_mut() {
            sync(ctx);
        }
        let mounted = self.mounted.as_mut()?;
        Self::sync_signals(mounted, ctx, true);
        mounted.frame_seq = mounted.frame_seq.wrapping_add(1).max(1);
        let rev = mounted.frame_seq;
        let nv02_bytes = mounted.surface.render_nv02_slice(FrameId(rev)).to_vec();
        Some(PluginSurfaceFrame {
            plugin_id: self.meta.id.clone(),
            reset: false,
            revision: rev,
            nv02_bytes,
        })
    }

    fn dispatch_ui_event(
        &mut self,
        event: &PluginUiEvent,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        if self.mounted.is_none() {
            let _ = self.mount_ui(ctx);
        }
        if let Some(sync) = self.on_sync.as_mut() {
            sync(ctx);
        }
        let mounted = self.mounted.as_mut()?;
        Self::sync_signals(mounted, ctx, false);

        let target = (!event.node_id.is_null()).then_some(event.node_id)?;
        let surface_id = mounted.surface.surface_id();
        let ts = TimestampUs(mounted.frame_seq.saturating_mul(16_666));
        let mut batch = EventBatchBuf::new();
        match &event.kind {
            PluginUiEventKind::Press => {
                batch.push_press(surface_id, target, ts, 0.0, 0.0);
            }
            PluginUiEventKind::PointerDown { x, y, button } => {
                let mut input = PointerEventInput::at(
                    surface_id,
                    target,
                    ts,
                    InteractionEvent::PointerDown,
                    *x,
                    *y,
                );
                input.buttons = 1u16.checked_shl(u32::from(*button)).unwrap_or(1);
                input.primary = true;
                batch.push_pointer(input);
            }
            PluginUiEventKind::PointerUp { x, y, button } => {
                let mut input = PointerEventInput::at(
                    surface_id,
                    target,
                    ts,
                    InteractionEvent::PointerUp,
                    *x,
                    *y,
                );
                input.buttons = 1u16.checked_shl(u32::from(*button)).unwrap_or(0);
                input.primary = true;
                batch.push_pointer(input);
            }
            PluginUiEventKind::PointerMove { x, y } => {
                let mut input = PointerEventInput::at(
                    surface_id,
                    target,
                    ts,
                    InteractionEvent::PointerMove,
                    *x,
                    *y,
                );
                input.primary = true;
                batch.push_pointer(input);
            }
            PluginUiEventKind::KeyDown { key, modifiers } => {
                let mut flags = EventFlags::EMPTY;
                if (modifiers & 1) != 0 {
                    flags = flags.union(EventFlags::MOD_SHIFT);
                }
                if (modifiers & 2) != 0 {
                    flags = flags.union(EventFlags::MOD_CTRL);
                }
                if (modifiers & 4) != 0 {
                    flags = flags.union(EventFlags::MOD_ALT);
                }
                if (modifiers & 8) != 0 {
                    flags = flags.union(EventFlags::MOD_META);
                }
                batch.push_key_down(KeyEventInput {
                    surface: surface_id,
                    node: target,
                    timestamp: ts,
                    key,
                    code: "",
                    flags,
                    key_code: 0,
                });
            }
            PluginUiEventKind::Scroll { dx, dy } => {
                batch.push_wheel(surface_id, target, ts, *dx, *dy, EventFlags::EMPTY);
            }
            PluginUiEventKind::TextChange { text } => {
                batch.push_custom(
                    surface_id,
                    target,
                    ts,
                    "nv.plugin.text_change",
                    text.as_bytes(),
                );
            }
        }
        let validated = batch.as_validated();
        let _ = mounted.surface.dispatch_events(validated);
        mounted.frame_seq = mounted.frame_seq.wrapping_add(1).max(1);
        let rev = mounted.frame_seq;
        let nv02_bytes = mounted.surface.render_nv02_slice(FrameId(rev)).to_vec();
        Some(PluginSurfaceFrame {
            plugin_id: self.meta.id.clone(),
            reset: false,
            revision: rev,
            nv02_bytes,
        })
    }

    fn render_node_section(
        &mut self,
        node_id: NodeId,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        if let Some(sync) = self.on_sync.as_mut() {
            sync(ctx);
        }
        let factory = self.node_section_factory.as_ref()?;
        let surface_id = SurfaceId::from_raw_or_null(9002);
        let init_dark = ctx.dark_mode;
        let init_vp = ctx.viewport;
        let has_view = std::rc::Rc::new(core::cell::Cell::new(false));
        let has_view_inner = std::rc::Rc::clone(&has_view);
        let factory_ptr: *const dyn for<'a> Fn(
            NodeId,
            &PluginInspectContext<'a>,
            PluginUiContext,
        ) -> Option<AnyView> = factory.as_ref();
        let ctx_ptr: *const PluginInspectContext<'static> =
            (ctx as *const PluginInspectContext<'_>).cast::<PluginInspectContext<'static>>();

        let mut surface = ReactiveSurface::new(surface_id, move || {
            let ui_ctx = in_scope(ScopeId::ROOT, || PluginUiContext {
                dark_mode: LocalSignal::new_in_scope(ScopeId::ROOT, init_dark),
                selected_node: LocalSignal::new_in_scope(ScopeId::ROOT, Some(node_id.raw())),
                viewport: LocalSignal::new_in_scope(ScopeId::ROOT, init_vp),
                refresh_tick: LocalSignal::new_in_scope(ScopeId::ROOT, 0),
            });
            // SAFETY: invoked synchronously once during Frame-0 `reconcile` below while both
            // `self.node_section_factory` and `ctx` remain alive on the stack; the HRTB prevents
            // the closure from retaining any borrow of `ctx` past its return.
            match unsafe { (&*factory_ptr)(node_id, &*ctx_ptr, ui_ctx) } {
                Some(v) => {
                    has_view_inner.set(true);
                    v
                }
                None => crate::IntoAnyView::into_any_view(()),
            }
        });

        let nv02_bytes = surface.render_nv02_slice(FrameId(1)).to_vec();
        if !has_view.get() {
            return None;
        }
        self.node_section_seq = self.node_section_seq.wrapping_add(1).max(1);
        Some(PluginSurfaceFrame {
            plugin_id: self.meta.id.clone(),
            reset: true,
            revision: self.node_section_seq,
            nv02_bytes,
        })
    }
}

/// Looks up an optional named argument in a headless plugin action `args` slice.
#[inline]
pub fn plugin_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// Looks up an optional string argument in a headless plugin action `args` slice.
#[inline]
pub fn plugin_arg_str_opt<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a str> {
    plugin_arg(args, name).and_then(PluginValue::as_str)
}

/// Extracts a required string argument from a headless plugin action `args` slice.
pub fn plugin_arg_str<'a>(
    args: &'a [(String, PluginValue)],
    name: &str,
) -> Result<&'a str, String> {
    plugin_arg_str_opt(args, name)
        .ok_or_else(|| format!("missing required string parameter `{name}`"))
}

/// Callback signature for handling headless DevTools recorder plugin actions.
pub type RecorderActionHandler<R> =
    fn(&R, &str, &[(String, PluginValue)]) -> Result<PluginValue, String>;

/// Wires a recorder-backed [`ViewDevToolsPlugin`] with UI, snapshot, and action callbacks.
pub fn dt_build_recorder_plugin<R: Clone + 'static>(
    meta: DevToolsPluginMeta,
    recorder: R,
    build_ui: fn(PluginUiContext, R) -> AnyView,
    build_snapshot: fn(&R) -> PluginValue,
    handle_action: RecorderActionHandler<R>,
) -> ViewDevToolsPlugin {
    let ui_rec = recorder.clone();
    let snap_rec = recorder.clone();
    let act_rec = recorder;
    ViewDevToolsPlugin::new(meta, move |ctx| build_ui(ctx, ui_rec.clone()))
        .with_snapshot(move |_ctx| build_snapshot(&snap_rec))
        .with_action_handler(move |action, args, _ctx| handle_action(&act_rec, action, args))
}

/// Extracts a required boolean argument from a headless plugin action `args` slice.
pub fn plugin_arg_bool(args: &[(String, PluginValue)], name: &str) -> Result<bool, String> {
    plugin_arg(args, name)
        .and_then(PluginValue::as_bool)
        .ok_or_else(|| format!("missing bool argument `{name}`"))
}

/// Extracts a required floating-point argument from a headless plugin action `args` slice.
pub fn plugin_arg_f32(args: &[(String, PluginValue)], name: &str) -> Result<f32, String> {
    plugin_arg(args, name)
        .and_then(PluginValue::as_f64)
        .map(|v| v as f32)
        .ok_or_else(|| format!("missing float argument `{name}`"))
}

/// Builds a [`PluginActionDesc`] descriptor for [`DevToolsPluginMeta`].
pub fn plugin_action(
    name: &str,
    description: &str,
    params: Vec<PluginParamDesc>,
) -> PluginActionDesc {
    PluginActionDesc {
        name: name.to_owned(),
        description: description.to_owned(),
        params,
    }
}

/// Builds a [`PluginParamDesc`] descriptor for [`PluginActionDesc`].
pub fn plugin_param(name: &str, kind: &str, required: bool, description: &str) -> PluginParamDesc {
    PluginParamDesc {
        name: name.to_owned(),
        kind: kind.to_owned(),
        required,
        description: description.to_owned(),
    }
}
