//! `"nv.router"` runtime DevTools plugin (`devtools` feature).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::NodeId;
use nativeview_engine::devtools::{
    DevToolsPlugin, DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc,
    PluginSurfaceFrame, PluginUiEvent, PluginValue,
};
use nativeview_view::devtools::ViewDevToolsPlugin;

use crate::deeplink::{DeepLinkConfig, DeepLinkOrigin};
use crate::route::Routable;

use super::handle::{IntoRouterHandle, RouterDevToolsHandle};
use super::inspect::{inspect_router_node, RouterNodeKind, RouterNodeMeta, RouterSnapshotData};
use super::ui::{node_inspector_section, router_tab_view};

/// Stable DevTools plugin identifier for `nativeview-router`.
pub const ROUTER_PLUGIN_ID: &str = "nv.router";

/// Runtime [`DevToolsPlugin`] for `nativeview-router`, powered by [`ViewDevToolsPlugin`] + `NV02`
/// frames with a node-attached `Elements` inspector section and headless `snapshot()` / `invoke()`
/// actions.
pub struct RouterDevToolsPlugin {
    inner: ViewDevToolsPlugin,
    local_tracked_nodes: Rc<RefCell<Vec<(NodeId, RouterNodeMeta)>>>,
    pending_node_meta: Rc<RefCell<Option<RouterNodeMeta>>>,
}

impl RouterDevToolsPlugin {
    /// Explicitly associates `node_id` in the inspected app `NodeStore` with router metadata for
    /// this plugin's `Elements` node inspector section.
    pub fn track_node(
        &self,
        node_id: NodeId,
        kind: RouterNodeKind,
        target_path: Option<String>,
    ) {
        if node_id.is_null() {
            return;
        }
        let mut nodes = self.local_tracked_nodes.borrow_mut();
        if let Some((_, existing)) = nodes.iter_mut().find(|(id, _)| *id == node_id) {
            existing.kind = kind;
            existing.target_path = target_path;
        } else {
            nodes.push((
                node_id,
                RouterNodeMeta {
                    kind,
                    target_path,
                    test_id: None,
                },
            ));
        }
    }

    /// Removes an explicitly tracked `node_id` from this plugin instance.
    pub fn untrack_node(&self, node_id: NodeId) {
        self.local_tracked_nodes
            .borrow_mut()
            .retain(|(id, _)| *id != node_id);
    }
}

impl DevToolsPlugin for RouterDevToolsPlugin {
    fn meta(&self) -> DevToolsPluginMeta {
        self.inner.meta()
    }

    fn snapshot(&mut self, ctx: &PluginInspectContext<'_>) -> PluginValue {
        self.inner.snapshot(ctx)
    }

    fn invoke(
        &mut self,
        action: &str,
        args: &[(String, PluginValue)],
        ctx: &PluginInspectContext<'_>,
    ) -> Result<PluginValue, String> {
        self.inner.invoke(action, args, ctx)
    }

    fn mount_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.inner.mount_ui(ctx)
    }

    fn poll_ui(&mut self, ctx: &PluginInspectContext<'_>) -> Option<PluginSurfaceFrame> {
        self.inner.poll_ui(ctx)
    }

    fn dispatch_ui_event(
        &mut self,
        event: &PluginUiEvent,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        self.inner.dispatch_ui_event(event, ctx)
    }

    fn render_node_section(
        &mut self,
        node_id: NodeId,
        ctx: &PluginInspectContext<'_>,
    ) -> Option<PluginSurfaceFrame> {
        let meta = inspect_router_node(node_id, ctx.store, &self.local_tracked_nodes.borrow())?;
        *self.pending_node_meta.borrow_mut() = Some(meta);
        let frame = self.inner.render_node_section(node_id, ctx);
        *self.pending_node_meta.borrow_mut() = None;
        frame
    }
}

/// Builds the `"nv.router"` [`RouterDevToolsPlugin`] bound to a live router state
/// (`Rc<RefCell<RouterState<R>>>`, [`super::ReactiveRouterHandle<R>`], or
/// `Rc<RefCell<TabRouterState<T, R>>>`).
pub fn router_devtools_plugin<S: IntoRouterHandle>(source: S) -> RouterDevToolsPlugin {
    build_router_plugin(source.into_router_handle(), None)
}

/// Builds the `"nv.router"` [`RouterDevToolsPlugin`] with an attached [`DeepLinkConfig`] for
/// `test_deeplink(url)` diagnostics.
pub fn router_devtools_plugin_with_deeplink<S: IntoRouterHandle>(
    source: S,
    deeplink: DeepLinkConfig,
) -> RouterDevToolsPlugin {
    build_router_plugin(source.into_router_handle(), Some(deeplink))
}

/// Registers the global `"nv.router"` DevTools plugin for a mounted `RouterProvider` or `Tabs`
/// scope and schedules automatic unregistration in `on_cleanup`.
pub(crate) fn attach_global_devtools_plugin<R: Routable>(
    scope: nativeview_reactive::ScopeId,
    driver: crate::view_ui::SharedDriver<R>,
    deeplink: Option<DeepLinkConfig>,
    on_sync: impl Fn() + 'static,
) {
    let handle = super::handle::ReactiveRouterHandle::from_parts(scope, driver, on_sync);
    nativeview_engine::devtools::register_global_devtools_plugin(ROUTER_PLUGIN_ID, move || {
        Box::new(build_router_plugin(
            handle.clone().into_router_handle(),
            deeplink.clone(),
        ))
    });
    nativeview_reactive::on_cleanup(|| {
        let _ = nativeview_engine::devtools::unregister_global_devtools_plugin(ROUTER_PLUGIN_ID);
    });
}

fn build_router_plugin<R: Routable>(
    handle: RouterDevToolsHandle<R>,
    deeplink: Option<DeepLinkConfig>,
) -> RouterDevToolsPlugin {
    let local_tracked_nodes: Rc<RefCell<Vec<(NodeId, RouterNodeMeta)>>> =
        Rc::new(RefCell::new(Vec::new()));
    let pending_node_meta: Rc<RefCell<Option<RouterNodeMeta>>> = Rc::new(RefCell::new(None));

    let has_deeplink = deeplink.is_some();
    let h_ui = handle.clone();
    let h_node = handle.clone();
    let h_snap = handle.clone();
    let h_act = handle;
    let node_meta_slot = Rc::clone(&pending_node_meta);

    let inner = ViewDevToolsPlugin::new(router_plugin_meta(), move |ui_ctx| {
        router_tab_view(h_ui.clone(), ui_ctx)
    })
    .with_node_section(move |_node_id, ui_ctx| {
        let meta = node_meta_slot.borrow().clone()?;
        let snap = h_node.snapshot_data();
        Some(node_inspector_section(&meta, &snap, ui_ctx))
    })
    .with_snapshot(move |_ctx| snapshot_to_plugin_value(&h_snap.snapshot_data(), has_deeplink))
    .with_action_handler(move |action, args, _ctx| {
        handle_router_action(&h_act, deeplink.as_ref(), action, args)
    });

    RouterDevToolsPlugin {
        inner,
        local_tracked_nodes,
        pending_node_meta,
    }
}

fn router_plugin_meta() -> DevToolsPluginMeta {
    DevToolsPluginMeta {
        id: ROUTER_PLUGIN_ID.to_owned(),
        title: "Router".to_owned(),
        category: "navigation".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![
            PluginActionDesc {
                name: "navigate".to_owned(),
                description: "Parse URI path and push onto the router history stack".to_owned(),
                params: vec![PluginParamDesc {
                    name: "path".to_owned(),
                    kind: "string".to_owned(),
                    required: true,
                    description: "Relative URI path (e.g. \"/issues/42?tab=comments\")".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "replace".to_owned(),
                description: "Parse URI path and replace the active route entry in place"
                    .to_owned(),
                params: vec![PluginParamDesc {
                    name: "path".to_owned(),
                    kind: "string".to_owned(),
                    required: true,
                    description: "Relative URI path to replace current route".to_owned(),
                }],
            },
            PluginActionDesc {
                name: "back".to_owned(),
                description: "Move history cursor backward by one entry (preserving forward stack)"
                    .to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "forward".to_owned(),
                description: "Move history cursor forward by one entry".to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "pop_modal".to_owned(),
                description: "Dismiss the top-most active modal overlay".to_owned(),
                params: vec![],
            },
            PluginActionDesc {
                name: "test_deeplink".to_owned(),
                description:
                    "Match URL against DeepLinkConfig (or R::parse_uri) and optionally navigate"
                        .to_owned(),
                params: vec![
                    PluginParamDesc {
                        name: "url".to_owned(),
                        kind: "string".to_owned(),
                        required: true,
                        description: "Deep-link URL or relative path to test".to_owned(),
                    },
                    PluginParamDesc {
                        name: "navigate".to_owned(),
                        kind: "bool".to_owned(),
                        required: false,
                        description: "When true, apply the matched deep link to the router"
                            .to_owned(),
                    },
                ],
            },
            PluginActionDesc {
                name: "clear_log".to_owned(),
                description: "Clear the bounded navigation and guard event log".to_owned(),
                params: vec![],
            },
        ],
    }
}

fn snapshot_to_plugin_value(snap: &RouterSnapshotData, has_deeplink: bool) -> PluginValue {
    let params = PluginValue::map(
        snap.route
            .path_params
            .iter()
            .map(|(k, v)| (k.clone(), PluginValue::str(v.clone()))),
    );
    let query = PluginValue::map(
        snap.route
            .query_params
            .iter()
            .map(|(k, v)| (k.clone(), PluginValue::str(v.clone()))),
    );
    let history = PluginValue::list(snap.history.iter().map(|e| {
        PluginValue::map([
            ("index", PluginValue::Int(e.index as i64)),
            ("entry_id", PluginValue::Int(e.entry_id as i64)),
            ("path", PluginValue::str(e.path.clone())),
            (
                "title",
                e.title
                    .as_ref()
                    .map_or(PluginValue::Null, |t| PluginValue::str(t.clone())),
            ),
            ("variant", PluginValue::str(e.variant.clone())),
            ("active", PluginValue::Bool(e.active)),
        ])
    }));
    let modals = PluginValue::list(snap.modals.iter().map(|m| {
        PluginValue::map([
            ("index", PluginValue::Int(m.index as i64)),
            ("entry_id", PluginValue::Int(m.entry_id as i64)),
            ("path", PluginValue::str(m.path.clone())),
            (
                "title",
                m.title
                    .as_ref()
                    .map_or(PluginValue::Null, |t| PluginValue::str(t.clone())),
            ),
            ("variant", PluginValue::str(m.variant.clone())),
        ])
    }));
    let events = PluginValue::list(snap.events.iter().map(|ev| {
        PluginValue::map([
            ("seq", PluginValue::Int(ev.seq as i64)),
            ("kind", PluginValue::str(ev.kind.as_str())),
            ("from_path", PluginValue::str(ev.from_path.clone())),
            ("to_path", PluginValue::str(ev.to_path.clone())),
            ("detail", PluginValue::str(ev.detail.clone())),
        ])
    }));

    let mut entries = vec![
        ("current_path".to_owned(), PluginValue::str(snap.route.full_path.clone())),
        (
            "route_title".to_owned(),
            snap.route
                .title
                .as_ref()
                .map_or(PluginValue::Null, |t| PluginValue::str(t.clone())),
        ),
        ("route_variant".to_owned(), PluginValue::str(snap.route.variant.clone())),
        (
            "route_pattern".to_owned(),
            snap.route
                .pattern
                .as_ref()
                .map_or(PluginValue::Null, |p| PluginValue::str(p.clone())),
        ),
        ("params".to_owned(), params),
        ("query".to_owned(), query),
        (
            "fragment".to_owned(),
            snap.route
                .fragment
                .as_ref()
                .map_or(PluginValue::Null, |f| PluginValue::str(f.clone())),
        ),
        ("cursor".to_owned(), PluginValue::Int(snap.cursor as i64)),
        ("depth".to_owned(), PluginValue::Int(snap.depth as i64)),
        ("history_len".to_owned(), PluginValue::Int(snap.history.len() as i64)),
        ("can_go_back".to_owned(), PluginValue::Bool(snap.can_go_back)),
        ("can_go_forward".to_owned(), PluginValue::Bool(snap.can_go_forward)),
        ("modal_depth".to_owned(), PluginValue::Int(snap.modals.len() as i64)),
        ("has_deeplink_config".to_owned(), PluginValue::Bool(has_deeplink)),
        ("history".to_owned(), history),
        ("modals".to_owned(), modals),
        ("events".to_owned(), events),
    ];

    if let Some(tab) = &snap.tab_info {
        entries.push(("active_tab_index".to_owned(), PluginValue::Int(tab.active_index as i64)));
        entries.push(("active_tab_id".to_owned(), PluginValue::str(tab.active_id.clone())));
        entries.push(("tab_count".to_owned(), PluginValue::Int(tab.tab_count as i64)));
    }

    PluginValue::Map(entries)
}

fn find_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn require_str_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Result<&'a str, String> {
    find_arg(args, name)
        .and_then(PluginValue::as_str)
        .ok_or_else(|| format!("missing required string argument `{name}`"))
}

fn handle_router_action<R: Routable>(
    handle: &RouterDevToolsHandle<R>,
    deeplink: Option<&DeepLinkConfig>,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "navigate" => {
            let path = require_str_arg(args, "path")?;
            let route = R::parse_uri(path)
                .ok_or_else(|| format!("invalid or unmatched route URI `{path}`"))?;
            let tr = handle.push(route).map_err(|e| e.to_string())?;
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("path", PluginValue::str(tr.route.to_path())),
                ("entry_id", PluginValue::Int(tr.entry_id as i64)),
                ("depth", PluginValue::Int(i64::from(tr.stack_depth))),
                ("redirect_hops", PluginValue::Int(tr.redirect_hops as i64)),
            ]))
        }
        "replace" => {
            let path = require_str_arg(args, "path")?;
            let route = R::parse_uri(path)
                .ok_or_else(|| format!("invalid or unmatched route URI `{path}`"))?;
            let tr = handle.replace(route).map_err(|e| e.to_string())?;
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("path", PluginValue::str(tr.route.to_path())),
                ("entry_id", PluginValue::Int(tr.entry_id as i64)),
                ("depth", PluginValue::Int(i64::from(tr.stack_depth))),
                ("redirect_hops", PluginValue::Int(tr.redirect_hops as i64)),
            ]))
        }
        "back" => {
            let tr = handle.go(-1).map_err(|e| e.to_string())?;
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("path", PluginValue::str(tr.route.to_path())),
                ("depth", PluginValue::Int(i64::from(tr.stack_depth))),
                ("can_go_back", PluginValue::Bool(tr.can_go_back)),
                ("can_go_forward", PluginValue::Bool(tr.can_go_forward)),
            ]))
        }
        "forward" => {
            let tr = handle.go(1).map_err(|e| e.to_string())?;
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("path", PluginValue::str(tr.route.to_path())),
                ("depth", PluginValue::Int(i64::from(tr.stack_depth))),
                ("can_go_back", PluginValue::Bool(tr.can_go_back)),
                ("can_go_forward", PluginValue::Bool(tr.can_go_forward)),
            ]))
        }
        "pop_modal" => {
            let tr = handle.dismiss_modal().map_err(|e| e.to_string())?;
            let snap = handle.snapshot_data();
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("path", PluginValue::str(tr.route.to_path())),
                ("modal_depth", PluginValue::Int(snap.modals.len() as i64)),
            ]))
        }
        "test_deeplink" => {
            let url = require_str_arg(args, "url")?;
            let should_navigate = find_arg(args, "navigate")
                .and_then(PluginValue::as_bool)
                .unwrap_or(false);
            test_deeplink_action(handle, deeplink, url, should_navigate)
        }
        "clear_log" => {
            handle.clear_event_log();
            Ok(PluginValue::map([
                ("ok", PluginValue::Bool(true)),
                ("cleared", PluginValue::Bool(true)),
            ]))
        }
        other => Err(format!("unknown router plugin action `{other}`")),
    }
}

fn format_origin(origin: &DeepLinkOrigin) -> String {
    match origin {
        DeepLinkOrigin::CustomScheme(s) => format!("custom_scheme:{s}"),
        DeepLinkOrigin::UniversalLink { scheme, host } => {
            format!("universal_link:{scheme}://{host}")
        }
        DeepLinkOrigin::WebPath => "web_path".to_owned(),
    }
}

fn test_deeplink_action<R: Routable>(
    handle: &RouterDevToolsHandle<R>,
    deeplink: Option<&DeepLinkConfig>,
    url: &str,
    should_navigate: bool,
) -> Result<PluginValue, String> {
    let matched: Result<(R, String, String), String> = match deeplink {
        Some(cfg) => cfg
            .match_uri::<R>(url)
            .map(|m| (m.route, m.normalized_path, format_origin(&m.origin)))
            .map_err(|e| e.to_string()),
        None => R::parse_uri(url)
            .map(|r| {
                let p = r.to_path();
                (r, p, "uri".to_owned())
            })
            .ok_or_else(|| format!("no route matched URI `{url}`")),
    };

    match matched {
        Ok((route, normalized_path, origin)) => {
            let route_path = route.to_path();
            let title = route.title().map(str::to_owned);
            let mut fields = vec![
                ("matched".to_owned(), PluginValue::Bool(true)),
                ("url".to_owned(), PluginValue::str(url)),
                ("normalized_path".to_owned(), PluginValue::str(normalized_path)),
                ("route_path".to_owned(), PluginValue::str(route_path)),
                (
                    "title".to_owned(),
                    title.map_or(PluginValue::Null, PluginValue::str),
                ),
                ("origin".to_owned(), PluginValue::str(origin)),
            ];
            if should_navigate {
                match handle.apply_deep_link(route) {
                    Ok(tr) => {
                        fields.push(("navigated".to_owned(), PluginValue::Bool(true)));
                        fields.push((
                            "final_path".to_owned(),
                            PluginValue::str(tr.route.to_path()),
                        ));
                        fields.push((
                            "redirect_hops".to_owned(),
                            PluginValue::Int(tr.redirect_hops as i64),
                        ));
                    }
                    Err(err) => {
                        fields.push(("navigated".to_owned(), PluginValue::Bool(false)));
                        fields.push((
                            "navigation_error".to_owned(),
                            PluginValue::str(err.to_string()),
                        ));
                    }
                }
            } else {
                fields.push(("navigated".to_owned(), PluginValue::Bool(false)));
            }
            Ok(PluginValue::Map(fields))
        }
        Err(err) => Ok(PluginValue::map([
            ("matched", PluginValue::Bool(false)),
            ("url", PluginValue::str(url)),
            ("error", PluginValue::str(err)),
            ("navigated", PluginValue::Bool(false)),
        ])),
    }
}
