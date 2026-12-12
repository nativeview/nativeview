//! Opt-in NativeView DevTools simulator plugin for `nativeview-linking` (`nv.linking`).

use std::sync::{Arc, Mutex};

use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
    register_global_devtools_plugin,
};
use nativeview_reactive::LocalSignal;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::devtools::ViewDevToolsPlugin;
use nativeview_view::{AnyView, IntoAnyView, Match, Node};

use crate::{LinkingBackend, MemoryLinking, validate_linking_url};

/// Stable DevTools plugin identifier for deep-link / URL simulation.
pub const LINKING_PLUGIN_ID: &str = "nv.linking";

const MAX_LOG_ENTRIES: usize = 64;

#[derive(Clone)]
struct UrlLogEntry {
    direction: &'static str,
    url: String,
    ok: bool,
}

#[derive(Default)]
struct LinkingLogState {
    initial_url: Option<String>,
    history: Vec<UrlLogEntry>,
}

impl LinkingLogState {
    fn push(&mut self, direction: &'static str, url: String, ok: bool) {
        if direction == "incoming" && self.initial_url.is_none() {
            self.initial_url = Some(url.clone());
        }
        if self.history.len() >= MAX_LOG_ENTRIES {
            let _ = self.history.remove(0);
        }
        self.history.push(UrlLogEntry { direction, url, ok });
    }
}

fn open_url_inner(
    backend: &MemoryLinking,
    log: &Mutex<LinkingLogState>,
    raw_url: &str,
) -> Result<String, String> {
    let url = validate_linking_url(raw_url).map_err(|e| format!("invalid url: {e}"))?;
    let res = backend.open_url(url);
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push("outgoing", url.to_owned(), res.is_ok());
    res.map_err(|st| format!("open_url failed: {st:?}"))?;
    Ok(url.to_owned())
}

fn simulate_incoming_inner(
    backend: &MemoryLinking,
    log: &Mutex<LinkingLogState>,
    raw_url: &str,
) -> Result<String, String> {
    let url = validate_linking_url(raw_url).map_err(|e| format!("invalid url: {e}"))?;
    backend
        .enqueue_url(url)
        .map_err(|e| format!("enqueue_url failed: {e}"))?;
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push("incoming", url.to_owned(), true);
    Ok(url.to_owned())
}

fn build_snapshot(backend: &MemoryLinking, log: &Mutex<LinkingLogState>) -> PluginValue {
    let schemes = backend.supported_url_schemes();
    let opened = backend.opened_urls();
    let st = log.lock().unwrap_or_else(|e| e.into_inner());
    PluginValue::map([
        (
            "schemes",
            PluginValue::list(schemes.into_iter().map(PluginValue::str)),
        ),
        (
            "initial_url",
            st.initial_url
                .as_deref()
                .map(PluginValue::str)
                .unwrap_or(PluginValue::Null),
        ),
        (
            "opened_urls",
            PluginValue::list(opened.into_iter().map(PluginValue::str)),
        ),
        (
            "history",
            PluginValue::list(st.history.iter().map(|e| {
                PluginValue::map([
                    ("direction", PluginValue::str(e.direction)),
                    ("url", PluginValue::str(&e.url)),
                    ("ok", PluginValue::Bool(e.ok)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.linking`) backed by `backend`.
pub fn linking_devtools_plugin(backend: Arc<MemoryLinking>) -> ViewDevToolsPlugin {
    let log = Arc::new(Mutex::new(LinkingLogState::default()));
    let meta = DevToolsPluginMeta {
        id: LINKING_PLUGIN_ID.to_owned(),
        title: "Linking".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "open_url".into(),
                description: "Open an external or custom-scheme URL through MemoryLinking".into(),
                params: vec![PluginParamDesc {
                    name: "url".into(),
                    kind: "string".into(),
                    required: true,
                    description: "URL to open".into(),
                }],
            },
            PluginActionDesc {
                name: "simulate_incoming".into(),
                description: "Enqueue a simulated incoming deep-link URL".into(),
                params: vec![PluginParamDesc {
                    name: "url".into(),
                    kind: "string".into(),
                    required: true,
                    description: "Incoming deep-link URL".into(),
                }],
            },
            PluginActionDesc {
                name: "clear_log".into(),
                description: "Clear the DevTools URL history log".into(),
                params: vec![],
            },
        ],
    };

    let b_ui = Arc::clone(&backend);
    let l_ui = Arc::clone(&log);
    let b_snap = Arc::clone(&backend);
    let l_snap = Arc::clone(&log);
    let b_act = Arc::clone(&backend);
    let l_act = Arc::clone(&log);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let (b1, l1) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b2, l2) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let (b3, l3) = (Arc::clone(&b_ui), Arc::clone(&l_ui));
        let l4 = Arc::clone(&l_ui);
        let (b_body, l_body) = (Arc::clone(&b_ui), Arc::clone(&l_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-link-in-home", "Incoming nv://home", pal, move || {
                    let _ = simulate_incoming_inner(&b1, &l1, "nv://home");
                    bump();
                }),
                dt_button("nv-link-in-item", "Incoming nv://item/42", pal, move || {
                    let _ = simulate_incoming_inner(&b2, &l2, "nv://item/42?tab=details");
                    bump();
                }),
                dt_button("nv-link-open-docs", "Open Docs URL", pal, move || {
                    let _ = open_url_inner(&b3, &l3, "https://nativeview.org/docs");
                    bump();
                }),
                dt_button("nv-link-clear", "Clear Log", pal, move || {
                    l4.lock().unwrap_or_else(|e| e.into_inner()).history.clear();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let schemes = b_body.supported_url_schemes();
                let st = l_body.lock().unwrap_or_else(|e| e.into_inner());
                let initial = st.initial_url.clone().unwrap_or_else(|| "(none)".to_owned());
                let history = st.history.clone();
                drop(st);

                let rows: Vec<AnyView> = if history.is_empty() {
                    vec![dt_empty("No incoming or outgoing URLs recorded yet.", pal)]
                } else {
                    history
                        .iter()
                        .rev()
                        .take(16)
                        .map(|e| {
                            dt_kv(
                                format!("{}{}", e.direction, if e.ok { "" } else { " (err)" }),
                                e.url.clone(),
                                pal,
                            )
                        })
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Schemes & Initial URL",
                            pal,
                            vec![
                                dt_badge(format!("{} schemes", schemes.len()), p.accent_fg, p.accent),
                                dt_kv("Registered", schemes.join(", "), pal),
                                dt_kv("Initial URL", initial, pal),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("URL History", pal, rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap, &l_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        match action {
            "open_url" => {
                let raw = arg_str("url").ok_or("missing required argument `url`")?;
                let url = open_url_inner(&b_act, &l_act, raw)?;
                Ok(PluginValue::map([("opened", PluginValue::str(url))]))
            }
            "simulate_incoming" => {
                let raw = arg_str("url").ok_or("missing required argument `url`")?;
                let url = simulate_incoming_inner(&b_act, &l_act, raw)?;
                Ok(PluginValue::map([("enqueued", PluginValue::str(url))]))
            }
            "clear_log" => {
                l_act.lock().unwrap_or_else(|e| e.into_inner()).history.clear();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown linking action `{other}`")),
        }
    })
}

/// Registers the `nv.linking` DevTools plugin globally on the current UI thread.
pub fn register_linking_devtools(backend: Arc<MemoryLinking>) {
    register_global_devtools_plugin(LINKING_PLUGIN_ID, move || {
        Box::new(linking_devtools_plugin(Arc::clone(&backend)))
    });
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginTestHost;

    use super::*;

    #[test]
    fn linking_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryLinking::new());
        let mut plugin = linking_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("open_url", &[("url".into(), PluginValue::str("https://nativeview.org"))], &pctx)
            .expect("open_url");
        assert_eq!(backend.opened_urls(), vec!["https://nativeview.org"]);
        plugin
            .invoke("simulate_incoming", &[("url".into(), PluginValue::str("nv://profile/9"))], &pctx)
            .expect("simulate_incoming");
        assert_eq!(backend.take_pending_url().unwrap().as_deref(), Some("nv://profile/9"));
        assert_eq!(
            plugin.snapshot(&pctx).get("initial_url").and_then(PluginValue::as_str),
            Some("nv://profile/9")
        );

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-link-in-home", &mut plugin, &pctx);
        assert_eq!(backend.take_pending_url().unwrap().as_deref(), Some("nv://home"));
        assert!(host.has_text("nv://home"));
        plugin.invoke("clear_log", &[], &pctx).expect("clear_log");
    }
}
