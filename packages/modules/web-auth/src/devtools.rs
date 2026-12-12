//! Opt-in NativeView DevTools simulator plugin for `nativeview-web-auth` (`nv.web_auth`).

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

use crate::{MemoryAuthMode, MemoryWebAuth, WebAuthBackend};

/// Stable DevTools plugin identifier for browser OAuth/OIDC simulation.
pub const WEB_AUTH_PLUGIN_ID: &str = "nv.web_auth";

struct AuthSimMeta {
    mode_label: &'static str,
}

impl Default for AuthSimMeta {
    fn default() -> Self {
        Self {
            mode_label: "ImmediateComplete",
        }
    }
}

fn apply_mode(
    backend: &MemoryWebAuth,
    sim: &Mutex<AuthSimMeta>,
    raw: &str,
    callback_url: Option<String>,
) -> Result<&'static str, String> {
    let mut st = sim.lock().unwrap_or_else(|e| e.into_inner());
    match raw.trim().to_ascii_lowercase().as_str() {
        "complete" | "immediate_complete" => {
            st.mode_label = "ImmediateComplete";
            backend.set_mode(MemoryAuthMode::ImmediateComplete(callback_url));
        }
        "cancel" | "immediate_cancel" => {
            st.mode_label = "ImmediateCancel";
            backend.set_mode(MemoryAuthMode::ImmediateCancel);
        }
        "deferred" => {
            st.mode_label = "Deferred";
            backend.set_mode(MemoryAuthMode::Deferred);
        }
        other => {
            return Err(format!(
                "invalid web_auth mode `{other}` (expected complete|cancel|deferred)"
            ));
        }
    }
    Ok(st.mode_label)
}

fn build_snapshot(backend: &MemoryWebAuth, sim: &Mutex<AuthSimMeta>) -> PluginValue {
    let can_auth = backend.can_authenticate().unwrap_or(false);
    let active = backend.active_request();
    let reqs = backend.recorded_requests();
    let mode = sim.lock().unwrap_or_else(|e| e.into_inner()).mode_label;
    PluginValue::map([
        ("can_authenticate", PluginValue::Bool(can_auth)),
        ("mode", PluginValue::str(mode)),
        ("has_active_session", PluginValue::Bool(active.is_some())),
        (
            "active_url",
            active
                .as_ref()
                .map(|r| PluginValue::str(&r.url))
                .unwrap_or(PluginValue::Null),
        ),
        ("request_count", PluginValue::Int(reqs.len() as i64)),
        (
            "cancel_session_count",
            PluginValue::Int(backend.cancel_session_count() as i64),
        ),
        (
            "requests",
            PluginValue::list(reqs.iter().map(|r| {
                PluginValue::map([
                    ("url", PluginValue::str(&r.url)),
                    ("callback_scheme", PluginValue::str(&r.callback_scheme)),
                    ("ephemeral", PluginValue::Bool(r.ephemeral_session)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.web_auth`) backed by `backend`.
pub fn web_auth_devtools_plugin(backend: Arc<MemoryWebAuth>) -> ViewDevToolsPlugin {
    let sim = Arc::new(Mutex::new(AuthSimMeta::default()));
    let meta = DevToolsPluginMeta {
        id: WEB_AUTH_PLUGIN_ID.to_owned(),
        title: "Web Auth".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "set_mode".into(),
                description: "Set MemoryWebAuth completion mode (complete|cancel|deferred)".into(),
                params: vec![
                    PluginParamDesc {
                        name: "mode".into(),
                        kind: "string".into(),
                        required: true,
                        description: "complete|cancel|deferred".into(),
                    },
                    PluginParamDesc {
                        name: "callback_url".into(),
                        kind: "string".into(),
                        required: false,
                        description: "Optional custom callback URL for complete mode".into(),
                    },
                ],
            },
            PluginActionDesc {
                name: "complete_pending".into(),
                description: "Complete an active deferred auth session with a callback URL".into(),
                params: vec![PluginParamDesc {
                    name: "callback_url".into(),
                    kind: "string".into(),
                    required: false,
                    description: "Optional callback URL (synthesized when omitted)".into(),
                }],
            },
            PluginActionDesc {
                name: "cancel_pending".into(),
                description: "Cancel an active deferred auth session".into(),
                params: vec![],
            },
            PluginActionDesc {
                name: "clear_history".into(),
                description: "Clear recorded web-auth requests".into(),
                params: vec![],
            },
        ],
    };

    let b_ui = Arc::clone(&backend);
    let s_ui = Arc::clone(&sim);
    let b_snap = Arc::clone(&backend);
    let s_snap = Arc::clone(&sim);
    let b_act = Arc::clone(&backend);
    let s_act = Arc::clone(&sim);

    ViewDevToolsPlugin::new(meta, move |ctx| {
        let rev = LocalSignal::new(0u64);
        let pal = move || ctx.palette();
        let bump = move || rev.set(rev.get().wrapping_add(1));

        let (b1, s1) = (Arc::clone(&b_ui), Arc::clone(&s_ui));
        let (b2, s2) = (Arc::clone(&b_ui), Arc::clone(&s_ui));
        let b3 = Arc::clone(&b_ui);
        let b4 = Arc::clone(&b_ui);
        let (b_body, s_body) = (Arc::clone(&b_ui), Arc::clone(&s_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-wa-mode-complete", "Mode: Complete", pal, move || {
                    let _ = apply_mode(&b1, &s1, "complete", None);
                    bump();
                }),
                dt_button("nv-wa-mode-deferred", "Mode: Deferred", pal, move || {
                    let _ = apply_mode(&b2, &s2, "deferred", None);
                    bump();
                }),
                dt_button("nv-wa-complete-pending", "Complete Pending", pal, move || {
                    if let Some(req) = b3.active_request() {
                        let cb = format!("{}://callback?code=devtools-ok", req.callback_scheme);
                        let _ = b3.complete_pending(cb);
                    }
                    bump();
                }),
                dt_button("nv-wa-clear", "Clear History", pal, move || {
                    b4.clear_history();
                    bump();
                }),
            ],
        )
        .into_any_view();

        let body = Match::new(
            move || (ctx.refresh_tick.get(), rev.get()),
            move |_: &(u64, u64)| {
                let p = pal();
                let avail = b_body.can_authenticate().unwrap_or(false);
                let active = b_body.active_request();
                let mode = s_body.lock().unwrap_or_else(|e| e.into_inner()).mode_label;
                let reqs = b_body.recorded_requests();

                let rows: Vec<AnyView> = if reqs.is_empty() {
                    vec![dt_empty("No web-auth sessions recorded yet.", pal)]
                } else {
                    reqs.iter()
                        .rev()
                        .take(12)
                        .enumerate()
                        .map(|(i, r)| {
                            dt_kv(
                                format!("#{} [{}]", reqs.len() - i, r.callback_scheme),
                                r.url.clone(),
                                pal,
                            )
                        })
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Web Auth Status",
                            pal,
                            vec![
                                dt_badge(
                                    if active.is_some() {
                                        "PENDING"
                                    } else if avail {
                                        "READY"
                                    } else {
                                        "UNAVAILABLE"
                                    },
                                    if active.is_some() {
                                        p.warn
                                    } else if avail {
                                        p.success
                                    } else {
                                        p.error
                                    },
                                    if active.is_some() {
                                        p.warn_bg
                                    } else if avail {
                                        p.success_bg
                                    } else {
                                        p.error_bg
                                    },
                                ),
                                dt_kv("Mode", mode, pal),
                                dt_kv("Recorded Requests", reqs.len().to_string(), pal),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Auth Request Log", pal, rows).into_any_view())
                    .into_any_view()
            },
        )
        .into_any_view();

        dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
    })
    .with_snapshot(move |_| build_snapshot(&b_snap, &s_snap))
    .with_action_handler(move |action, args, _| {
        let arg_str = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_str())
        };
        match action {
            "set_mode" => {
                let raw = arg_str("mode").ok_or("missing required argument `mode`")?;
                let label = apply_mode(
                    &b_act,
                    &s_act,
                    raw,
                    arg_str("callback_url").map(str::to_owned),
                )?;
                Ok(PluginValue::map([("mode", PluginValue::str(label))]))
            }
            "complete_pending" => {
                let active = b_act
                    .active_request()
                    .ok_or("no active deferred web-auth session")?;
                let cb = arg_str("callback_url")
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        format!("{}://callback?code=devtools-ok", active.callback_scheme)
                    });
                b_act
                    .complete_pending(cb.clone())
                    .map_err(|st| format!("complete_pending failed: {st:?}"))?;
                Ok(PluginValue::map([("callback_url", PluginValue::str(cb))]))
            }
            "cancel_pending" => {
                let cancelled = b_act.cancel_pending();
                Ok(PluginValue::map([("cancelled", PluginValue::Bool(cancelled))]))
            }
            "clear_history" => {
                b_act.clear_history();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown web_auth action `{other}`")),
        }
    })
}

/// Registers the `nv.web_auth` DevTools plugin globally on the current UI thread.
pub fn register_web_auth_devtools(backend: Arc<MemoryWebAuth>) {
    register_global_devtools_plugin(WEB_AUTH_PLUGIN_ID, move || {
        Box::new(web_auth_devtools_plugin(Arc::clone(&backend)))
    });
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_engine::devtools::{DevToolsPlugin, PluginInspectContext, PluginValue};
    use nativeview_store::NodeStore;
    use nativeview_view::devtools::PluginTestHost;

    use crate::{WebAuthAsyncBackend, WebAuthOutcome, WebAuthRequest};

    use super::*;

    #[test]
    fn web_auth_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryWebAuth::new());
        let mut plugin = web_auth_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("set_mode", &[("mode".into(), PluginValue::str("deferred"))], &pctx)
            .expect("set_mode deferred");

        let settled = Arc::new(Mutex::new(None));
        let settled_cb = Arc::clone(&settled);
        backend.authenticate(
            WebAuthRequest::new("https://accounts.example.com/authorize", "myapp"),
            Box::new(move |res| *settled_cb.lock().unwrap() = Some(res)),
        );
        assert_eq!(
            plugin.snapshot(&pctx).get("has_active_session").and_then(PluginValue::as_bool),
            Some(true)
        );

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-wa-complete-pending", &mut plugin, &pctx);
        assert!(!backend.has_active_session());
        let auth = settled.lock().unwrap().take().unwrap().unwrap();
        assert_eq!(auth.outcome, WebAuthOutcome::Completed);
        assert!(host.has_text("READY"));
    }
}
