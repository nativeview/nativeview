//! Opt-in NativeView DevTools simulator plugin for `nativeview-share` (`nv.share`).

use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;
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

use crate::{MemoryShare, ShareAsyncBackend, ShareBackend, ShareOutcome, SharePayload, ShareResult};

/// Stable DevTools plugin identifier for share-sheet inspection & simulation.
pub const SHARE_PLUGIN_ID: &str = "nv.share";

struct ShareSimMeta {
    outcome_label: &'static str,
}

impl Default for ShareSimMeta {
    fn default() -> Self {
        Self {
            outcome_label: "Completed",
        }
    }
}

fn simulate_share_inner(
    backend: &MemoryShare,
    payload: SharePayload,
) -> Result<String, String> {
    let slot = Arc::new(Mutex::new(None));
    let out = Arc::clone(&slot);
    backend.share(
        payload,
        Box::new(move |res| {
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
        }),
    );
    match slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        Some(Ok(r)) => Ok(format!("{:?}", r.outcome)),
        Some(Err(st)) => Err(format!("share failed: {st:?}")),
        None => Err("share did not settle".to_owned()),
    }
}

fn build_snapshot(backend: &MemoryShare, sim: &Mutex<ShareSimMeta>) -> PluginValue {
    let can_share = backend.can_share().unwrap_or(false);
    let payloads = backend.shared_payloads();
    let cancelled = backend.cancelled_requests();
    let outcome = sim.lock().unwrap_or_else(|e| e.into_inner()).outcome_label;

    PluginValue::map([
        ("can_share", PluginValue::Bool(can_share)),
        ("next_outcome", PluginValue::str(outcome)),
        ("shared_count", PluginValue::Int(payloads.len() as i64)),
        ("cancelled_count", PluginValue::Int(cancelled.len() as i64)),
        (
            "payloads",
            PluginValue::list(payloads.iter().map(|p| {
                PluginValue::map([
                    (
                        "title",
                        p.title.as_deref().map(PluginValue::str).unwrap_or(PluginValue::Null),
                    ),
                    (
                        "text",
                        p.text.as_deref().map(PluginValue::str).unwrap_or(PluginValue::Null),
                    ),
                    (
                        "url",
                        p.url.as_deref().map(PluginValue::str).unwrap_or(PluginValue::Null),
                    ),
                    ("files", PluginValue::Int(p.file_paths.len() as i64)),
                ])
            })),
        ),
    ])
}

/// Builds the interactive NativeView DevTools plugin (`nv.share`) backed by `backend`.
pub fn share_devtools_plugin(backend: Arc<MemoryShare>) -> ViewDevToolsPlugin {
    let sim = Arc::new(Mutex::new(ShareSimMeta::default()));
    let meta = DevToolsPluginMeta {
        id: SHARE_PLUGIN_ID.to_owned(),
        title: "Share".to_owned(),
        category: "os".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: vec![
            PluginActionDesc {
                name: "simulate_share".into(),
                description: "Invoke MemoryShare with a text/url payload".into(),
                params: vec![
                    PluginParamDesc {
                        name: "text".into(),
                        kind: "string".into(),
                        required: false,
                        description: "Optional body text".into(),
                    },
                    PluginParamDesc {
                        name: "url".into(),
                        kind: "string".into(),
                        required: false,
                        description: "Optional URL".into(),
                    },
                ],
            },
            PluginActionDesc {
                name: "set_can_share".into(),
                description: "Toggle MemoryShare::can_share availability".into(),
                params: vec![PluginParamDesc {
                    name: "enabled".into(),
                    kind: "bool".into(),
                    required: true,
                    description: "true or false".into(),
                }],
            },
            PluginActionDesc {
                name: "set_outcome".into(),
                description: "Configure next share sheet outcome (completed|dismissed|error)".into(),
                params: vec![PluginParamDesc {
                    name: "outcome".into(),
                    kind: "string".into(),
                    required: true,
                    description: "completed|dismissed|error".into(),
                }],
            },
            PluginActionDesc {
                name: "clear_history".into(),
                description: "Clear recorded share payloads".into(),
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

        let b1 = Arc::clone(&b_ui);
        let b2 = Arc::clone(&b_ui);
        let (b3, s3) = (Arc::clone(&b_ui), Arc::clone(&s_ui));
        let b4 = Arc::clone(&b_ui);
        let (b_body, s_body) = (Arc::clone(&b_ui), Arc::clone(&s_ui));

        let toolbar = dt_toolbar(
            pal,
            vec![
                dt_button("nv-share-sim", "Simulate Share", pal, move || {
                    let _ = simulate_share_inner(
                        &b1,
                        SharePayload::url("https://nativeview.org").with_title("NativeView"),
                    );
                    bump();
                }),
                dt_button("nv-share-toggle-avail", "Toggle Can Share", pal, move || {
                    let cur = b2.can_share().unwrap_or(false);
                    b2.set_can_share(!cur);
                    bump();
                }),
                dt_button("nv-share-toggle-outcome", "Cycle Outcome", pal, move || {
                    let mut st = s3.lock().unwrap_or_else(|e| e.into_inner());
                    match st.outcome_label {
                        "Completed" => {
                            st.outcome_label = "Dismissed";
                            b3.set_next_result(Ok(ShareResult {
                                outcome: ShareOutcome::Dismissed,
                                activity_type: None,
                            }));
                        }
                        "Dismissed" => {
                            st.outcome_label = "Error";
                            b3.set_next_result(Err(NvModStatus::PermissionDenied));
                        }
                        _ => {
                            st.outcome_label = "Completed";
                            b3.set_next_result(Ok(ShareResult {
                                outcome: ShareOutcome::Completed,
                                activity_type: Some("memory.share".into()),
                            }));
                        }
                    }
                    bump();
                }),
                dt_button("nv-share-clear", "Clear History", pal, move || {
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
                let avail = b_body.can_share().unwrap_or(false);
                let outcome = s_body.lock().unwrap_or_else(|e| e.into_inner()).outcome_label;
                let payloads = b_body.shared_payloads();

                let rows: Vec<AnyView> = if payloads.is_empty() {
                    vec![dt_empty("No shared payloads recorded yet.", pal)]
                } else {
                    payloads
                        .iter()
                        .rev()
                        .take(12)
                        .enumerate()
                        .map(|(i, item)| {
                            let desc = item
                                .url
                                .as_deref()
                                .or(item.text.as_deref())
                                .unwrap_or("(files)");
                            dt_kv(format!("#{}", payloads.len() - i), desc.to_owned(), pal)
                        })
                        .collect()
                };

                Node::new()
                    .child(
                        dt_section(
                            "Share Sheet Status",
                            pal,
                            vec![
                                dt_badge(
                                    if avail { "AVAILABLE" } else { "UNAVAILABLE" },
                                    if avail { p.success } else { p.error },
                                    if avail { p.success_bg } else { p.error_bg },
                                ),
                                dt_kv("Next Outcome", outcome, pal),
                                dt_kv("Shared Count", payloads.len().to_string(), pal),
                            ],
                        )
                        .into_any_view(),
                    )
                    .child(dt_section("Shared Payloads", pal, rows).into_any_view())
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
        let arg_bool = |k: &str| {
            args.iter()
                .find(|(name, _)| name == k)
                .and_then(|(_, v)| v.as_bool())
        };
        match action {
            "simulate_share" => {
                let mut payload = SharePayload::empty();
                if let Some(t) = arg_str("text") {
                    payload = payload.with_text(t);
                }
                if let Some(u) = arg_str("url") {
                    payload = payload.with_url(u);
                }
                if payload.text.is_none() && payload.url.is_none() {
                    payload = SharePayload::text("Simulated share payload");
                }
                let outcome = simulate_share_inner(&b_act, payload)?;
                Ok(PluginValue::map([("outcome", PluginValue::str(outcome))]))
            }
            "set_can_share" => {
                let enabled = arg_bool("enabled").ok_or("missing bool argument `enabled`")?;
                b_act.set_can_share(enabled);
                Ok(PluginValue::map([("can_share", PluginValue::Bool(enabled))]))
            }
            "set_outcome" => {
                let raw = arg_str("outcome").ok_or("missing required argument `outcome`")?;
                let mut st = s_act.lock().unwrap_or_else(|e| e.into_inner());
                match raw.trim().to_ascii_lowercase().as_str() {
                    "completed" => {
                        st.outcome_label = "Completed";
                        b_act.set_next_result(Ok(ShareResult {
                            outcome: ShareOutcome::Completed,
                            activity_type: Some("memory.share".into()),
                        }));
                    }
                    "dismissed" => {
                        st.outcome_label = "Dismissed";
                        b_act.set_next_result(Ok(ShareResult {
                            outcome: ShareOutcome::Dismissed,
                            activity_type: None,
                        }));
                    }
                    "error" => {
                        st.outcome_label = "Error";
                        b_act.set_next_result(Err(NvModStatus::PermissionDenied));
                    }
                    other => {
                        return Err(format!(
                            "invalid outcome `{other}` (expected completed|dismissed|error)"
                        ));
                    }
                }
                Ok(PluginValue::map([(
                    "next_outcome",
                    PluginValue::str(st.outcome_label),
                )]))
            }
            "clear_history" => {
                b_act.clear_history();
                Ok(PluginValue::map([("cleared", PluginValue::Bool(true))]))
            }
            other => Err(format!("unknown share action `{other}`")),
        }
    })
}

/// Registers the `nv.share` DevTools plugin globally on the current UI thread.
pub fn register_share_devtools(backend: Arc<MemoryShare>) {
    register_global_devtools_plugin(SHARE_PLUGIN_ID, move || {
        Box::new(share_devtools_plugin(Arc::clone(&backend)))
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
    fn share_plugin_headless_and_nv02_roundtrip() {
        let backend = Arc::new(MemoryShare::new());
        let mut plugin = share_devtools_plugin(Arc::clone(&backend));
        let store = NodeStore::new();
        let pctx = PluginInspectContext {
            store: &store,
            viewport: Viewport::default(),
            selected_node: None,
            dark_mode: true,
        };

        plugin
            .invoke("simulate_share", &[("text".into(), PluginValue::str("Check this out"))], &pctx)
            .expect("simulate_share");
        assert_eq!(
            plugin.snapshot(&pctx).get("shared_count").and_then(PluginValue::as_i64),
            Some(1)
        );
        plugin.invoke("clear_history", &[], &pctx).expect("clear_history");

        let mut host = PluginTestHost::mount(&mut plugin, &pctx);
        host.press("nv-share-sim", &mut plugin, &pctx);
        assert_eq!(backend.shared_payloads().len(), 1);
        assert!(host.has_text("https://nativeview.org"));
    }
}
