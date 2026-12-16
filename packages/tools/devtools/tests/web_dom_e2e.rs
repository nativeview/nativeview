//! WebBackend HTML/CSS E2E test verifying `nativeview-devtools` mounts cleanly on the Web
//! rendering path, preserves zero observer effect on the inspected Web app, and reflects live
//! overrides into emitted Web CSS/HTML.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_devtools::{build_devtools_app, DevToolsCallbacks, DevToolsDockMode, FnTransport};
use nativeview_engine::devtools::{
    DevToolsAgent, DevToolsContext, DevToolsRequest, DevToolsResponse, DevToolsStore, NodeHeatInfo,
    ReadOnlyStore,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_style::TypedStyle;
use nativeview_view::{component, view, Node, ReactiveSurface, Text, View};

#[component]
fn WebHeroCard(title: &'static str) -> impl View {
    Node::new()
        .test_id("web-hero-card")
        .style(
            TypedStyle::new()
                .flex_col()
                .padding(16.0)
                .border_radius(10.0)
                .bg(ColorRgba::rgb(37, 99, 235))
                .text_color(ColorRgba::WHITE),
        )
        .child(Text(title))
}

struct WebAppFixture {
    surface: ReactiveSurface,
    backend: WebBackend,
    agent: DevToolsAgent,
    viewport: Viewport,
}

impl WebAppFixture {
    fn new() -> Self {
        let viewport = Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        };
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
            view! {
                Node(
                    test_id: "web-app-root",
                    style: TypedStyle::new().flex_col().width_px(800.0).height_px(600.0),
                ) {
                    WebHeroCard(title: "Live Web App")
                }
            }
        });
        surface.set_component_trace_enabled(true);
        let mut backend = WebBackend::new();
        backend.set_viewport(SurfaceId::ROOT, viewport);
        surface.commit_to(FrameId(1), &mut backend).expect("web commit");
        Self {
            surface,
            backend,
            agent: DevToolsAgent::new(),
            viewport,
        }
    }

    fn handle(&mut self, req: &DevToolsRequest) -> DevToolsResponse {
        struct WebMut<'a> {
            surface: &'a mut ReactiveSurface,
            backend: &'a mut WebBackend,
        }
        impl DevToolsStore for WebMut<'_> {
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
        let is_mutation = matches!(
            req,
            DevToolsRequest::SetFieldOverride { .. } | DevToolsRequest::ResetOverrides { .. }
        );
        let (resp, _effects) = if is_mutation {
            let mut wm = WebMut {
                surface: &mut self.surface,
                backend: &mut self.backend,
            };
            self.agent.handle(req, &mut wm, &DevToolsContext::noop(vp))
        } else {
            let trace = self.surface.component_trace();
            let ctx = DevToolsContext {
                viewport: vp,
                overlay_flags: 0,
                selected_node: None,
                hovered_node: None,
                layout_of: &|_| None,
                background_of: &|_, _| None,
                diagnostics_of: &|_, _, _| Default::default(),
                hit_test: &|_, _, _| None,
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
        let bytes = resp.to_bytes().expect("encode");
        DevToolsResponse::from_bytes(&bytes).expect("decode")
    }
}

#[test]
fn devtools_ui_emits_valid_web_dom_and_live_override_mutates_inspected_web_css() {
    let fixture = Rc::new(RefCell::new(WebAppFixture::new()));
    let app_nodes_before = fixture.borrow().surface.store().live_nodes().count();

    let fx_t = Rc::clone(&fixture);
    let transport = Rc::new(RefCell::new(FnTransport(move |req: &DevToolsRequest| {
        fx_t.borrow_mut().handle(req)
    })));

    let (mut dt_app, dt_state) = build_devtools_app(
        SurfaceId::from_raw_or_null(0xD702),
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let mut dt_web = WebBackend::new();
    dt_web.set_viewport(
        SurfaceId::from_raw_or_null(0xD702),
        Viewport {
            width: 420.0,
            height: 760.0,
            scale_factor: 1.0,
        },
    );
    dt_app
        .surface_mut()
        .commit_to(FrameId(1), &mut dt_web)
        .expect("devtools web commit");

    // Zero observer effect on the inspected Web app.
    assert_eq!(fixture.borrow().surface.store().live_nodes().count(), app_nodes_before);

    // DevTools UI emits valid HTML + CSS through WebBackend.
    let dt_ssr = dt_web.render_ssr(dt_app.surface().store());
    assert!(dt_ssr.html.contains("data-testid=\"nv-devtools-root\"") || dt_ssr.html.contains("nv-devtools-root"));
    assert!(dt_ssr.html.contains("nv-devtools-toolbar"));
    assert!(dt_ssr.html.contains("nv-devtools-tree-pane"));
    assert!(dt_ssr.html.contains("nv-devtools-inspector-pane"));
    assert!(
        dt_ssr.html.contains("WebHeroCard"),
        "expected WebHeroCard component pill in Web DOM"
    );
    assert!(
        !dt_ssr.style_css.is_empty(),
        "expected non-empty Web CSS for DevTools panel"
    );

    // Select `web-hero-card` and apply a live `#ff0055` background override via DevToolsState.
    let card_id = dt_app.surface().run_in_runtime(|| {
        dt_state
            .tree
            .get()
            .expect("tree")
            .nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some("web-hero-card"))
            .map(|n| n.node_id)
            .expect("web-hero-card id")
    });
    let ok = dt_app.surface().run_in_runtime(|| {
        dt_state.select_node(card_id);
        dt_state.apply_override("nv.visual", "background", "#ff0055")
    });
    assert!(ok, "live background override should succeed");
    dt_app
        .surface_mut()
        .commit_to(FrameId(2), &mut dt_web)
        .expect("devtools web commit 2");

    // Inspected Web app's emitted CSS now reflects rgb(255, 0, 85) / #ff0055.
    let app_ssr = {
        let fx = fixture.borrow();
        fx.backend.render_ssr(fx.surface.store())
    };
    let combined = format!("{}\n{}", app_ssr.style_css, app_ssr.html).to_ascii_lowercase();
    assert!(
        combined.contains("255, 0, 85")
            || combined.contains("255,0,85")
            || combined.contains("ff0055")
            || combined.contains("rgb(255 0 85"),
        "expected inspected Web CSS/HTML to contain #ff0055 override, got:\n{}",
        app_ssr.style_css
    );

    // DevTools Web DOM reflects the `edited` badge and `Reset node` control.
    let dt_ssr_after = dt_web.render_ssr(dt_app.surface().store());
    assert!(dt_ssr_after.html.contains("edited"));
    assert!(dt_ssr_after.html.contains("nv-dt-reset-node"));
}
