//! Opt-in NativeView DevTools inspector plugin for `nativeview-webview` (`nv.webview`).
//!
//! Inspects live [`WebView`] nodes directly from [`PluginInspectContext::store`], enriches them
//! with optional [`MemoryWebView`] navigation state, records JS bridge messages, and renders a
//! node-attached inspector section inside the `Elements` tab for any selected `WebView` node.

use std::sync::{Arc, Mutex};

use nativeview_abi::NodeId;
use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginInspectContext, PluginParamDesc, PluginValue,
    register_global_devtools_plugin,
};
use nativeview_reactive::LocalSignal;
use nativeview_store::NodeStore;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node};

use crate::{MemoryWebView, WebView, WebViewSessionId};

/// Stable DevTools plugin identifier for embedded WebView inspection.
pub const WEBVIEW_PLUGIN_ID: &str = "nv.webview";

const MAX_BRIDGE_MESSAGES: usize = 64;

/// Recorded JavaScript bridge message observed by [`WebViewDevToolsRecorder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewBridgeMessage {
    /// Owning WebView session id.
    pub session_id: WebViewSessionId,
    /// Direction label (`"in"` for page -> app, `"out"` for app -> page).
    pub direction: &'static str,
    /// Message payload text.
    pub body: String,
}

#[derive(Clone)]
struct InspectedWebViewNode {
    node_id: u32,
    session_id: u32,
    scrollable: bool,
    url: String,
    title: Option<String>,
    is_loading: bool,
    can_go_back: bool,
    can_go_forward: bool,
    progress_bps: u32,
}

#[derive(Default)]
struct RecorderInner {
    messages: Vec<WebViewBridgeMessage>,
    titles: Vec<(u32, String)>,
    live_nodes: Vec<InspectedWebViewNode>,
}

/// Shared JS bridge message log & optional page-title recorder for `nv.webview`.
#[derive(Default)]
pub struct WebViewDevToolsRecorder {
    inner: Mutex<RecorderInner>,
}

impl WebViewDevToolsRecorder {
    /// Creates an empty recorder.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a JS bridge message (`direction`: `"in"` or `"out"`).
    pub fn record_message(
        &self,
        session_id: u32,
        direction: &'static str,
        body: impl Into<String>,
    ) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if st.messages.len() >= MAX_BRIDGE_MESSAGES {
            let _ = st.messages.remove(0);
        }
        st.messages.push(WebViewBridgeMessage {
            session_id: WebViewSessionId(session_id),
            direction,
            body: body.into(),
        });
    }

    /// Associates a page title with `session_id` for inspector display.
    pub fn set_title(&self, session_id: u32, title: impl Into<String>) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let title = title.into();
        if let Some((_, existing)) = st.titles.iter_mut().find(|(id, _)| *id == session_id) {
            *existing = title;
        } else {
            st.titles.push((session_id, title));
        }
    }

    /// Returns a cloned snapshot of recorded JS bridge messages.
    #[must_use]
    pub fn messages(&self) -> Vec<WebViewBridgeMessage> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .messages
            .clone()
    }

    /// Clears all recorded JS bridge messages.
    pub fn clear_log(&self) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .messages
            .clear();
    }

    fn scan_store(&self, store: &NodeStore, backend: Option<&MemoryWebView>) -> Vec<InspectedWebViewNode> {
        let titles = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .titles
            .clone();
        let mut nodes = Vec::new();
        for id in store.live_nodes() {
            let Some(row) = store.try_row::<WebView>(id) else {
                continue;
            };
            let session_id = row.session_id().0;
            let snap = backend.and_then(|b| (session_id != 0).then(|| b.session_snapshot(session_id)).flatten());
            let (url, is_loading, can_go_back, can_go_forward, progress_bps) = match snap {
                Some(s) => (
                    if s.current_url.is_empty() {
                        row.initial_url().to_owned()
                    } else {
                        s.current_url
                    },
                    s.is_loading,
                    s.allows_back_forward && s.history_index.0 > 0,
                    s.allows_back_forward && s.history_index.0 + 1 < s.history.len(),
                    s.progress_bps,
                ),
                None => (row.initial_url().to_owned(), false, false, false, 0),
            };
            let title = titles
                .iter()
                .find(|(sid, _)| *sid == session_id)
                .map(|(_, t)| t.clone());
            nodes.push(InspectedWebViewNode {
                node_id: id.raw(),
                session_id,
                scrollable: row.scrollable(),
                url,
                title,
                is_loading,
                can_go_back,
                can_go_forward,
                progress_bps,
            });
        }
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).live_nodes = nodes.clone();
        nodes
    }
}

fn build_snapshot(
    ctx: &PluginInspectContext<'_>,
    backend: Option<&MemoryWebView>,
    recorder: &WebViewDevToolsRecorder,
) -> PluginValue {
    let nodes = recorder.scan_store(ctx.store, backend);
    let msgs = recorder.messages();
    PluginValue::map([
        ("node_count", PluginValue::Int(nodes.len() as i64)),
        (
            "nodes",
            PluginValue::list(nodes.into_iter().map(|n| {
                PluginValue::map([
                    ("node_id", PluginValue::Int(i64::from(n.node_id))),
                    ("session_id", PluginValue::Int(i64::from(n.session_id))),
                    ("url", PluginValue::str(n.url)),
                    (
                        "title",
                        n.title.map(PluginValue::str).unwrap_or(PluginValue::Null),
                    ),
                    ("scrollable", PluginValue::Bool(n.scrollable)),
                    ("is_loading", PluginValue::Bool(n.is_loading)),
                    ("can_go_back", PluginValue::Bool(n.can_go_back)),
                    ("can_go_forward", PluginValue::Bool(n.can_go_forward)),
                    ("progress_bps", PluginValue::Int(i64::from(n.progress_bps))),
                ])
            })),
        ),
        (
            "messages",
            PluginValue::list(msgs.into_iter().map(|m| {
                PluginValue::map([
                    ("session_id", PluginValue::Int(i64::from(m.session_id.0))),
                    ("direction", PluginValue::str(m.direction)),
                    ("body", PluginValue::str(m.body)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.webview`) with live `NodeStore` scanning,
/// JS bridge message recording, and a node-attached `Elements` inspector section.
pub fn webview_devtools_plugin(
    backend: Option<Arc<MemoryWebView>>,
    recorder: Arc<WebViewDevToolsRecorder>,
) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: WEBVIEW_PLUGIN_ID.to_owned(),
        title: "WebView".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: true,
        actions: vec![
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear the recorded JavaScript bridge message log".into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "record_message".into(),
                description: "Append a simulated JS bridge message to the recorder log".into(),
                params: vec![
                    PluginParamDesc {
                        name: "body".into(),
                        kind: "string".into(),
                        required: true,
                        description: "Message payload".into(),
                    },
                    PluginParamDesc {
                        name: "session_id".into(),
                        kind: "int".into(),
                        required: false,
                        description: "Optional session id (defaults to 1)".into(),
                    },
                ],
            },
        ],
    };

    let r_ui = Arc::clone(&recorder);
    let b_sync = backend.clone();
    let r_sync = Arc::clone(&recorder);
    let r_node = Arc::clone(&recorder);
    let b_snap = backend.clone();
    let r_snap = Arc::clone(&recorder);
    let r_act = Arc::clone(&recorder);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let r1 = Arc::clone(&r_ui);
        let r2 = Arc::clone(&r_ui);
        let r_body = Arc::clone(&r_ui);

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-wv-sim-msg", "Simulate Bridge Msg", pal, move || {
                    r1.record_message(1, "in", "{\"type\":\"ping\"}");
                    bump();
                }),
                dt_button("nv-wv-clear", "Clear Log", pal, move || {
                    r2.clear_log();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let st = r_body.inner.lock().unwrap_or_else(|e| e.into_inner());
                let nodes = st.live_nodes.clone();
                let msgs = st.messages.clone();
                drop(st);

                let node_rows: Vec<AnyView> = if nodes.is_empty() {
                    vec![dt_empty("No live WebView nodes mounted in NodeStore.", pal)]
                } else {
                    nodes
                        .iter()
                        .map(|n| {
                            let nav = format!(
                                "{} (sid={} back={} fwd={} loading={})",
                                n.url, n.session_id, n.can_go_back, n.can_go_forward, n.is_loading
                            );
                            dt_kv(format!("#{}", n.node_id), nav, pal)
                        })
                        .collect()
                };
                let msg_rows: Vec<AnyView> = if msgs.is_empty() {
                    vec![dt_empty("No JS bridge messages recorded yet.", pal)]
                } else {
                    msgs.iter()
                        .rev()
                        .take(16)
                        .map(|m| {
                            dt_kv(
                                format!("[{}] s{}", m.direction, m.session_id),
                                m.body.clone(),
                                pal,
                            )
                        })
                        .collect()
                };

                Node::new()
                    .child(dt_section("Live WebView Nodes", pal, node_rows).into_any_view())
                    .child(dt_section("JS Bridge Messages", pal, msg_rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_on_sync(move |ctx| {
        let _ = r_sync.scan_store(ctx.store, b_sync.as_deref());
    })
    .with_node_section(move |node_id: NodeId, ui_ctx| {
        let st = r_node.inner.lock().unwrap_or_else(|e| e.into_inner());
        let info = st.live_nodes.iter().find(|n| n.node_id == node_id.raw())?.clone();
        let msg_count = st
            .messages
            .iter()
            .filter(|m| m.session_id.0 == info.session_id)
            .count();
        drop(st);

        let pal = move || ui_ctx.palette();
        let p = pal();
        let mut rows = vec![
            dt_badge(
                if info.is_loading { "LOADING" } else { "READY" },
                if info.is_loading { p.warn } else { p.success },
                if info.is_loading { p.warn_bg } else { p.success_bg },
            ),
            dt_kv("Session", info.session_id.to_string(), pal),
            dt_kv("URL", info.url, pal),
            dt_kv("Scrollable", info.scrollable.to_string(), pal),
            dt_kv(
                "Navigation",
                format!("back={} fwd={}", info.can_go_back, info.can_go_forward),
                pal,
            ),
            dt_kv("Bridge Msgs", msg_count.to_string(), pal),
        ];
        if let Some(title) = info.title {
            rows.insert(2, dt_kv("Title", title, pal));
        }
        Some(dt_section("WebView Inspector", pal, rows).into_any_view())
    })
    .with_snapshot(move |ctx| build_snapshot(ctx, b_snap.as_deref(), &r_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        let arg_i64 = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_i64())
        };
        match action {
            "clear_log" => {
                r_act.clear_log();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            "record_message" => {
                let body = arg_str("body").ok_or("missing required argument `body`")?;
                let sid = arg_i64("session_id").unwrap_or(1).max(0) as u32;
                r_act.record_message(sid, "in", body);
                Ok(PluginValue::map([
                    ("session_id", PluginValue::Int(i64::from(sid))),
                    ("recorded", PluginValue::Bool(true)),
                ]))
            }
            other => Err(format!("unknown webview action `{other}`")),
        }
    })
}

/// Registers the `nv.webview` DevTools plugin globally on the current UI thread.
pub fn register_webview_devtools(
    backend: Option<Arc<MemoryWebView>>,
    recorder: Arc<WebViewDevToolsRecorder>,
) {
    register_global_devtools_plugin(WEBVIEW_PLUGIN_ID, move || {
        Box::new(webview_devtools_plugin(
            backend.clone(),
            Arc::clone(&recorder),
        ))
    });
}

#[cfg(test)]
mod tests {
    use nativeview_abi::SurfaceToken;
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_view::devtools::PluginTestHost;

    use crate::{WebViewBackend, WebViewConfig};

    use super::*;

    #[test]
    fn webview_plugin_inspects_live_nodes_node_section_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryWebView::new());
        let sid = backend
            .create_session(
                SurfaceToken::NULL,
                WebViewConfig {
                    initial_url: "https://example.com".into(),
                    allows_back_forward: true,
                    javascript_enabled: true,
                    user_agent: None,
                    data_partition: None,
                    ephemeral: false,
                },
            )
            .unwrap();
        backend
            .navigate(SurfaceToken::NULL, sid, "https://example.com/docs")
            .unwrap();

        let recorder = Arc::new(WebViewDevToolsRecorder::new());
        recorder.set_title(sid, "Example Docs");
        recorder.record_message(sid, "out", "{\"cmd\":\"ready\"}");

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (wv_node, plain_node) = {
            let mut tx = store.tx();
            let wv = tx.create();
            tx.append_child(NodeId::ROOT, wv);
            tx.edit::<WebView>(wv)
                .session_id(WebViewSessionId(sid))
                .scrollable(true)
                .initial_url("https://example.com");
            let plain = tx.create();
            tx.append_child(NodeId::ROOT, plain);
            tx.commit_into(&mut changes);
            (wv, plain)
        };

        let mut plugin = webview_devtools_plugin(Some(Arc::clone(&backend)), Arc::clone(&recorder));
        assert!(plugin.meta().has_node_inspector);
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: Some(wv_node),
            dark_mode: true,
        };

        assert_eq!(plugin.snapshot(&pctx).get("node_count").and_then(PluginValue::as_i64), Some(1));
        assert!(plugin.render_node_section(plain_node, &pctx).is_none());
        let section = plugin.render_node_section(wv_node, &pctx).expect("WebView node section");
        assert!(section.reset && !section.nv02_bytes.is_empty());

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        assert!(host.contains_text("https://example.com/docs"));
        host.press("nv-wv-clear", &mut plugin, &pctx);
        assert!(recorder.messages().is_empty());
        plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
    }
}
