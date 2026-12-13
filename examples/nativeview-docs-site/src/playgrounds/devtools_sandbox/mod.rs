//! Interactive `"devtools-sandbox"` docs playground: runs an isolated mini-app (`OrderCardApp`)
//! side-by-side with a live embedded `nativeview-devtools` panel (`devtools_view`) connected over
//! `DevToolsTransport`, including built-in `Theme & Env`, `Router`, `Console`, and custom `Cart`
//! `ViewDevToolsPlugin` tabs streamed over `NV02`.

mod app;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{
    EventBatchBuf, FlexAlign, FlexJustify, FrameId, NodeId, SurfaceId, TimestampUs,
};
#[cfg(not(target_arch = "wasm32"))]
use nativeview_backend_headless::HeadlessBackend;
use nativeview_devtools::{
    devtools_view, DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport,
};
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore, NodeHeatInfo,
    PluginSurfaceFrame, PluginUiEvent, PluginUiEventKind, ReadOnlyStore,
};
#[cfg(target_arch = "wasm32")]
use nativeview_engine::{BackendApplyStats, BackendError};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_interop::traits::{
    BuiltinTraits, HostToolkit, PlatformOs, ReactiveTraitStore, ScaleFactor, TraitStore,
};
use nativeview_layout::{ResolvedBoxEdges, compute_node_diagnostics};
use nativeview_reactive::LocalSignal;
use nativeview_router::devtools::router_devtools_plugin;
use nativeview_router::RouterState;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_style::{ThemeValues, TypedStyle};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::Overflow;
use nativeview_tables::{RowPatch, StylePatchExt};
use nativeview_ui::use_theme;
use nativeview_view::devtools::{
    console_devtools_plugin, theme_env_devtools_plugin, DevToolsConsoleLog, PluginSurfaceView,
    ThemeEnvDevToolsHandle,
};
use nativeview_view::{component, Node, ReactiveSurface, Text, View};

use app::{build_cart_plugin, MiniAppSignals, MiniRoute, OrderCardApp, SandboxData};

pub const DEVTOOLS_SANDBOX_SOURCE: &str = r#"use nativeview_engine::devtools::{DevToolsPluginMeta, PluginActionDesc, PluginValue};
use nativeview_reactive::LocalSignal;
use nativeview_view::devtools::kit::{dt_badge, dt_button, dt_kv, dt_scroll_pane, dt_section, dt_toolbar};
use nativeview_view::devtools::{console_devtools_plugin, theme_env_devtools_plugin, ViewDevToolsPlugin};
use nativeview_view::{IntoAnyView, Text};

// 1. Build a custom runtime DevTools plugin with regular NativeView views + kit helpers:
let cart_plugin = ViewDevToolsPlugin::new(
    DevToolsPluginMeta {
        id: "demo.cart".into(),
        title: "Cart".into(),
        category: "state".into(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![PluginActionDesc {
            name: "add_item".into(),
            description: "Increment demo cart count".into(),
            params: vec![],
        }],
    },
    move |ctx| {
        let pal = move || ctx.palette();
        let rev = LocalSignal::new(0u64);
        let shared = Rc::clone(&cart_state);
        dt_scroll_pane(pal, vec![
            dt_toolbar(pal, vec![
                dt_badge("CUSTOM PLUGIN", pal().accent_fg, pal().accent),
                dt_button("cart-add", "+ Add Item", pal, move || {
                    shared.borrow_mut().cart_items += 1;
                    rev.set(rev.get() + 1);
                }),
            ]).into_any_view(),
            dt_section("Cart State", pal, vec![
                dt_kv("Plugin ID", "demo.cart", pal),
                Text(move || { let _ = (ctx.refresh_tick.get(), rev.get()); format!("Items: {}", cart_state.borrow().cart_items) }).into_any_view(),
            ]).into_any_view(),
        ]).into_any_view()
    },
)
.with_snapshot(move |_| PluginValue::map([("items", PluginValue::Int(cart_snap.borrow().cart_items as i64))]))
.with_action_handler(move |action, _args, _ctx| match action {
    "add_item" => {
        let mut s = cart_act.borrow_mut();
        s.cart_items += 1;
        Ok(PluginValue::Int(s.cart_items as i64))
    }
    other => Err(format!("unknown action `{other}`")),
});

// 2. Register built-in & custom plugins (zero release bloat behind `features = ["devtools"]`):
session.register_devtools_plugin(Box::new(theme_env_devtools_plugin(theme_handle)));
session.register_devtools_plugin(Box::new(console_devtools_plugin(console_log)));
session.register_devtools_plugin(Box::new(cart_plugin));"#;

/// Native builds run `HeadlessBackend` (Taffy layout + hit-testing); `wasm32` builds use a
/// zero-cost no-op `StoreBackend` so the browser docs bundle never links `taffy` (`[INV:web-no-taffy]`),
/// while `PluginSurfaceView` renders the mini-app directly in the live browser DOM.
struct SandboxBackend {
    #[cfg(not(target_arch = "wasm32"))]
    inner: HeadlessBackend,
}

impl SandboxBackend {
    fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            inner: HeadlessBackend::new(),
        }
    }

    fn box_edges_of(&self, _id: NodeId) -> Option<ResolvedBoxEdges> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.layout_engine().box_edges_of(_id)
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    fn hit_test_painted(&self, _store: &NodeStore, _x: f32, _y: f32) -> Option<NodeId> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.scene().hit_test_painted(_store, _x, _y)
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }
}

impl StoreBackend for SandboxBackend {
    fn name(&self) -> &'static str {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.name()
        }
        #[cfg(target_arch = "wasm32")]
        {
            "sandbox-wasm"
        }
    }

    fn set_viewport(&mut self, _surface_id: SurfaceId, _viewport: Viewport) {
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.set_viewport(_surface_id, _viewport);
    }

    fn commit(
        &mut self,
        _store: &NodeStore,
        _changes: &ChangeSet,
    ) -> Result<nativeview_engine::BackendApplyStats, nativeview_engine::BackendError> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.commit(_store, _changes)
        }
        #[cfg(target_arch = "wasm32")]
        {
            Ok(BackendApplyStats::default())
        }
    }

    fn layout_of(&self, _node_id: NodeId) -> Option<LayoutRect> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.inner.layout_of(_node_id)
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    fn reset(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.inner.reset();
    }
}

struct SandboxEngine {
    surface: ReactiveSurface,
    backend: SandboxBackend,
    agent: DevToolsAgent,
    viewport: Viewport,
    frame_seq: u64,
    overlay_flags: u8,
    selected: Option<NodeId>,
    hovered: Option<NodeId>,
    shared: Rc<RefCell<SandboxData>>,
    app_signals: Rc<RefCell<Option<MiniAppSignals>>>,
}

impl SandboxEngine {
    fn new() -> Self {
        let viewport = Viewport {
            width: 268.0,
            height: 460.0,
            scale_factor: 1.0,
        };

        let mut trait_store = TraitStore::from_builtins(BuiltinTraits::for_platform(
            PlatformOs::Web,
            HostToolkit::WebDom,
        ));
        trait_store.set::<ScaleFactor>(2.0);
        let _ = trait_store.update_viewport(viewport.width, viewport.height);
        let traits = ReactiveTraitStore::new_root(trait_store);

        let initial_theme = ThemeValues::light();
        let shared = Rc::new(RefCell::new(SandboxData {
            cart_items: 2,
            priority: false,
            theme: initial_theme.clone(),
            rtl: false,
        }));

        let router = Rc::new(RefCell::new(RouterState::new(MiniRoute::Overview)));
        let console = DevToolsConsoleLog::shared();
        console.info("app", "Mounted OrderCardApp");
        console.info("devtools", "Registered 4 live plugins over NV02");

        let sh_theme_cb = Rc::clone(&shared);
        let sh_rtl_cb = Rc::clone(&shared);
        let theme_handle = Rc::new(RefCell::new(
            ThemeEnvDevToolsHandle::with_theme(traits, initial_theme)
                .on_theme_change(move |tv| {
                    sh_theme_cb.borrow_mut().theme = tv;
                })
                .on_env_change(move |env| {
                    sh_rtl_cb.borrow_mut().rtl = env.builtins().locale.is_rtl();
                }),
        ));

        let app_signals: Rc<RefCell<Option<MiniAppSignals>>> = Rc::new(RefCell::new(None));
        let sig_slot = Rc::clone(&app_signals);
        let app_shared = Rc::clone(&shared);
        let app_router = Rc::clone(&router);
        let app_console = Arc::clone(&console);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let signals = MiniAppSignals::create_in_current_runtime(&app_shared.borrow());
            *sig_slot.borrow_mut() = Some(signals.clone());
            OrderCardApp::new(
                signals,
                Rc::clone(&app_shared),
                Rc::clone(&app_router),
                Arc::clone(&app_console),
            )
        });
        surface.set_component_trace_enabled(true);

        let mut backend = SandboxBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        let _ = surface.commit_to(FrameId(1), &mut backend);

        let mut agent = DevToolsAgent::new();
        agent.register_plugin(Box::new(theme_env_devtools_plugin(theme_handle)));
        agent.register_plugin(Box::new(router_devtools_plugin(Rc::clone(&router))));
        agent.register_plugin(Box::new(console_devtools_plugin(Arc::clone(&console))));
        agent.register_plugin(Box::new(build_cart_plugin(
            Rc::clone(&shared),
            Arc::clone(&console),
        )));

        Self {
            surface,
            backend,
            agent,
            viewport,
            frame_seq: 1,
            overlay_flags: 0,
            selected: None,
            hovered: None,
            shared,
            app_signals,
        }
    }

    fn sync_app_signals(&mut self) {
        let data = self.shared.borrow();
        let sig_opt = self.app_signals.borrow().clone();
        if let Some(sig) = sig_opt {
            self.surface.run_in_runtime(|| sig.sync_from(&data));
        }
    }

    fn encode_preview_frame(&mut self) -> PluginSurfaceFrame {
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let mut bytes = Vec::new();
        WireEncoder::default().encode_full(self.surface.store(), &mut bytes);
        PluginSurfaceFrame {
            plugin_id: "sandbox.app".to_owned(),
            reset: true,
            revision: self.frame_seq,
            nv02_bytes: bytes,
        }
    }

    fn commit_app(&mut self) -> PluginSurfaceFrame {
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let _ = self
            .surface
            .commit_to(FrameId(self.frame_seq), &mut self.backend);
        self.encode_preview_frame()
    }

    fn dispatch_app_event(&mut self, event: &PluginUiEvent) -> Option<PluginSurfaceFrame> {
        let target = NodeId::from_raw(event.node_id)?;
        if !matches!(event.kind, PluginUiEventKind::Press) {
            return None;
        }
        let ts = TimestampUs(self.frame_seq.saturating_mul(16_666));
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, target, ts, 0.0, 0.0);
        let validated = batch.as_validated();
        let _ = self.surface.dispatch_events(validated);
        Some(self.commit_app())
    }

    fn handle_request(&mut self, req: &DevToolsRequest) -> (DevToolsResponse, bool) {
        struct SurfaceMut<'a> {
            surface: &'a mut ReactiveSurface,
            backend: &'a mut SandboxBackend,
        }
        impl DevToolsStore for SurfaceMut<'_> {
            fn store(&self) -> &NodeStore {
                self.surface.store()
            }
            fn edit(&mut self, f: &mut dyn FnMut(&mut Transaction<'_>)) -> Result<(), String> {
                let mut changes = ChangeSet::default();
                {
                    let mut tx = self.surface.store_mut().tx();
                    f(&mut tx);
                    tx.commit_into(&mut changes);
                }
                if !changes.is_empty() {
                    self.backend
                        .commit(self.surface.store(), &changes)
                        .map_err(|e| e.to_string())?;
                }
                Ok(())
            }
        }

        let vp = self.viewport;
        let overlay_flags = self.overlay_flags;
        let selected = self.selected;
        let hovered = self.hovered;

        let is_store_mutation = matches!(
            req,
            DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. }
        );
        let is_plugin_mutation = matches!(
            req,
            DevToolsRequest::DispatchPluginUiEvent { .. } | DevToolsRequest::InvokePluginAction { .. }
        );

        let (resp, effects) = if is_store_mutation {
            let mut sm = SurfaceMut {
                surface: &mut self.surface,
                backend: &mut self.backend,
            };
            self.agent.handle(req, &mut sm, &DevToolsContext::noop(vp))
        } else {
            let backend = &self.backend;
            let trace = self.surface.component_trace();
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags,
                selected_node: selected,
                hovered_node: hovered,
                layout_of: &|id| backend.layout_of(id),
                diagnostics_of: &|s, id, rect| {
                    compute_node_diagnostics(
                        s,
                        id,
                        rect,
                        vp,
                        backend.box_edges_of(id),
                    )
                },
                hit_test: &|s, x, y| backend.hit_test_painted(s, x, y),
                heat_of: &|_| NodeHeatInfo::default(),
                anchor_of: &|_| 0,
                component_stack_of: &|id| {
                    trace
                        .map(|t| t.component_stack(id).into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                },
                reactivity_graph: &|| self.surface.reactivity_graph_wire(),
                animations: &Vec::new,
            };
            let mut ro = ReadOnlyStore(self.surface.store());
            self.agent.handle(req, &mut ro, &ctx)
        };

        if let Some(f) = effects.overlay_flags {
            self.overlay_flags = f;
        }
        if let Some(sel) = effects.selected_node {
            self.selected = sel;
        }
        if let Some(hov) = effects.hovered_node {
            self.hovered = hov;
        }

        if is_plugin_mutation {
            self.sync_app_signals();
            let _ = self.commit_app();
        }
        (resp, is_store_mutation || is_plugin_mutation)
    }
}

#[component]
pub fn DevToolsSandboxDemo() -> impl View {
    let engine = Rc::new(RefCell::new(SandboxEngine::new()));
    let initial_frame = engine.borrow_mut().encode_preview_frame();
    let app_frame = LocalSignal::new(Some(initial_frame));

    let eng_transport = Rc::clone(&engine);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        let (resp, frame_opt) = {
            let mut eng = eng_transport.borrow_mut();
            let (resp, dirty) = eng.handle_request(req);
            let next = if dirty {
                Some(eng.encode_preview_frame())
            } else {
                None
            };
            (resp, next)
        };
        if let Some(frame) = frame_opt {
            app_frame.set(Some(frame));
        }
        resp
    })));

    let dt_state = DevToolsState::new(
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    dt_state.refresh_plugins();
    if let Some(hero_id) = dt_state.tree.with_untracked(|t| {
        t.as_ref().and_then(|snap| {
            snap.nodes
                .iter()
                .find(|n| n.test_id.as_deref() == Some("order-hero-card"))
                .map(|n| n.node_id)
        })
    }) {
        dt_state.select_node(hero_id);
    }

    let eng_events = Rc::clone(&engine);
    let dt_after_app = dt_state.clone();
    let on_app_event = move |ev: PluginUiEvent| {
        let next = eng_events.borrow_mut().dispatch_app_event(&ev);
        if let Some(frame) = next {
            app_frame.set(Some(frame));
            dt_after_app.refresh();
            dt_after_app.refresh_reactivity();
            dt_after_app.poll_active_plugin();
        }
    };

    let split_style = move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(580.0)
            .flex_row()
            .border(1.0, theme.border.default)
            .radius(10.0)
            .overflow(Overflow::Hidden)
            .bg(theme.surface.base)
            .at(
                MediaQuery::max_width(820),
                RowPatch::new().flex_col().height_px(820.0),
            )
    };

    let left_pane_style = TypedStyle::new()
        .flex_col()
        .width_px(268.0)
        .flex_shrink(0.0)
        .height_pct(100.0)
        .overflow(Overflow::Hidden)
        .at(
            MediaQuery::max_width(820),
            RowPatch::new().width_pct(100.0).height_px(260.0),
        );

    let left_header_style = move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .flex_row()
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::SpaceBetween)
            .padding_xy(10.0, 7.0)
            .bg(theme.surface.subtle)
            .font_size(11.0)
            .font_weight(600)
            .text_color(theme.text.secondary)
    };

    let h_divider_style = move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_pct(100.0)
            .height_px(1.0)
            .flex_shrink(0.0)
            .bg(theme.border.default)
    };

    let v_divider_style = move || {
        let theme = use_theme();
        TypedStyle::new()
            .width_px(1.0)
            .height_pct(100.0)
            .flex_shrink(0.0)
            .bg(theme.border.default)
            .at(
                MediaQuery::max_width(820),
                RowPatch::new().width_pct(100.0).height_px(1.0),
            )
    };

    Node::new()
        .test_id("pg-devtools-root")
        .style(split_style)
        .child(
            Node::new()
                .test_id("pg-devtools-app-pane")
                .style(left_pane_style)
                .child(
                    Node::new()
                        .style(left_header_style)
                        .child(Text("LIVE APP · OrderCardApp")),
                )
                .child(Node::new().style(h_divider_style))
                .child(PluginSurfaceView::new(
                    "pg-devtools-app-preview",
                    app_frame,
                    on_app_event,
                )),
        )
        .child(Node::new().style(v_divider_style))
        .child(
            Node::new()
                .test_id("pg-devtools-panel-pane")
                .style(
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .flex_basis_px(0.0)
                        .min_width_px(0.0)
                        .min_height_px(0.0)
                        .height_pct(100.0)
                        .overflow(Overflow::Hidden),
                )
                .child(devtools_view(dt_state)),
        )
}
