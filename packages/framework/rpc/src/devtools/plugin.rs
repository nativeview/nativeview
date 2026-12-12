//! Runtime NativeView `view!` + headless DevTools plugin (`"nv.rpc"`, title `"RPC"`,
//! category `"network"`) backed by [`RpcDevToolsRecorder`].

use std::sync::Arc;

use nativeview_abi::FlexAlign;
use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_reactive::{untrack, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::{PluginUiContext, ViewDevToolsPlugin};
use nativeview_view::{AnyView, For, IntoAnyView, Node, Show, Text};

use crate::procedure::Effect;
use crate::transport::ReplyKind;

use super::recorder::{RpcDevToolsRecorder, RpcTraceEntry};

/// Builds the runtime RPC DevTools plugin (`id = "nv.rpc"`, `title = "RPC"`,
/// `category = "network"`) for `recorder`.
#[must_use]
pub fn rpc_devtools_plugin(recorder: Arc<RpcDevToolsRecorder>) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: "nv.rpc".to_owned(),
        title: "RPC".to_owned(),
        category: "network".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: action_descriptors(),
    };

    let ui_rec = Arc::clone(&recorder);
    let snap_rec = Arc::clone(&recorder);
    let act_rec = recorder;

    ViewDevToolsPlugin::new(meta, move |ctx| build_rpc_view(Arc::clone(&ui_rec), ctx))
        .with_snapshot(move |_| build_snapshot(&snap_rec))
        .with_action_handler(move |action, args, _| handle_action(&act_rec, action, args))
}

fn action_descriptors() -> Vec<PluginActionDesc> {
    vec![
        PluginActionDesc {
            name: "set_offline".to_owned(),
            description: "Toggle simulated offline mode for outbound RPC calls.".to_owned(),
            params: vec![PluginParamDesc {
                name: "offline".to_owned(),
                kind: "bool".to_owned(),
                required: true,
                description: "True to reject RPC calls with TransportError::offline; false to restore.".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "fail_next".to_owned(),
            description: "Arm (or disarm) a one-shot simulated network failure for the next RPC call.".to_owned(),
            params: vec![PluginParamDesc {
                name: "enabled".to_owned(),
                kind: "bool".to_owned(),
                required: false,
                description: "Defaults to true when omitted.".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "set_force_status".to_owned(),
            description: "Force a synthetic HTTP status on RPC replies (null or 0 disables).".to_owned(),
            params: vec![PluginParamDesc {
                name: "status".to_owned(),
                kind: "int".to_owned(),
                required: false,
                description: "HTTP status code (100..=599), or null/0 to disable.".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "clear".to_owned(),
            description: "Clear all recorded RPC call log entries.".to_owned(),
            params: Vec::new(),
        },
    ]
}

fn reply_kind_str(kind: ReplyKind) -> &'static str {
    match kind {
        ReplyKind::Ok => "ok",
        ReplyKind::Domain => "domain",
        ReplyKind::FormValidation => "form_validation",
        ReplyKind::Protocol => "protocol",
    }
}

fn effect_str(effect: Effect) -> &'static str {
    match effect {
        Effect::Query => "query",
        Effect::Action => "action",
    }
}

fn build_snapshot(recorder: &RpcDevToolsRecorder) -> PluginValue {
    let fault = recorder.fault_config();
    let entries = recorder.entries();
    let total = entries.len();
    let error_count = entries.iter().filter(|e| e.is_error()).count();
    let ok_count = total.saturating_sub(error_count);

    PluginValue::map([
        ("offline", PluginValue::Bool(fault.offline)),
        ("fail_next", PluginValue::Bool(fault.fail_next)),
        (
            "force_status",
            fault
                .force_status
                .map_or(PluginValue::Null, |c| PluginValue::Int(i64::from(c))),
        ),
        ("total", PluginValue::Int(total as i64)),
        ("ok_count", PluginValue::Int(ok_count as i64)),
        ("error_count", PluginValue::Int(error_count as i64)),
        ("capacity", PluginValue::Int(recorder.capacity() as i64)),
        (
            "entries",
            PluginValue::list(entries.into_iter().map(entry_to_value)),
        ),
    ])
}

fn entry_to_value(e: RpcTraceEntry) -> PluginValue {
    let tags = e
        .invalidated_tags
        .into_iter()
        .map(|t| PluginValue::str(t.to_string()));
    PluginValue::map([
        ("id", PluginValue::Int(e.id as i64)),
        ("procedure", PluginValue::str(e.procedure)),
        ("effect", PluginValue::str(effect_str(e.effect))),
        (
            "http_status",
            e.http_status
                .map_or(PluginValue::Null, |s| PluginValue::Int(i64::from(s))),
        ),
        (
            "reply_kind",
            e.reply_kind
                .map_or(PluginValue::Null, |k| PluginValue::str(reply_kind_str(k))),
        ),
        ("duration_ms", PluginValue::Int(i64::from(e.duration_ms))),
        ("req_bytes", PluginValue::Int(e.req_bytes as i64)),
        ("resp_bytes", PluginValue::Int(e.resp_bytes as i64)),
        ("invalidated_tags", PluginValue::list(tags)),
        ("invalidate_all", PluginValue::Bool(e.invalidate_all)),
        (
            "error",
            e.error.map_or(PluginValue::Null, PluginValue::str),
        ),
        ("timestamp_ms", PluginValue::Int(e.timestamp_ms as i64)),
    ])
}

fn find_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn handle_action(
    recorder: &RpcDevToolsRecorder,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "set_offline" => {
            let offline = find_arg(args, "offline")
                .and_then(PluginValue::as_bool)
                .ok_or_else(|| "missing required bool arg `offline`".to_owned())?;
            recorder.set_offline(offline);
            Ok(build_snapshot(recorder))
        }
        "fail_next" => {
            let enabled = match find_arg(args, "enabled") {
                None => true,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| "invalid bool arg `enabled`".to_owned())?,
            };
            recorder.set_fail_next(enabled);
            Ok(build_snapshot(recorder))
        }
        "set_force_status" => {
            let next = match find_arg(args, "status") {
                None | Some(PluginValue::Null) | Some(PluginValue::Int(0)) => None,
                Some(PluginValue::Int(n)) if (100..=599).contains(n) => Some(*n as u16),
                Some(other) => {
                    return Err(format!(
                        "invalid `status` value {other:?}: expected 100..=599, 0, or null"
                    ));
                }
            };
            recorder.set_force_status(next);
            Ok(build_snapshot(recorder))
        }
        "clear" => {
            recorder.clear();
            Ok(build_snapshot(recorder))
        }
        _ => Err(format!("unknown nv.rpc action `{action}`")),
    }
}

fn build_rpc_view(recorder: Arc<RpcDevToolsRecorder>, ctx: PluginUiContext) -> AnyView {
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();
    let rev = move || ctx.refresh_tick.get().wrapping_add(local_rev.get());
    let bump = move || local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));

    let summary_bar = build_summary_bar(Arc::clone(&recorder), rev, pal);
    let controls_bar = build_controls_bar(Arc::clone(&recorder), rev, bump, pal);

    let r_empty = Arc::clone(&recorder);
    let r_list = recorder;
    let call_log = dt_section(
        "RPC Calls",
        pal,
        vec![
            Show::new(
                move || {
                    let _ = rev();
                    r_empty.is_empty()
                },
                move || dt_empty("No RPC calls recorded yet.", pal),
            )
            .into_any_view(),
            For::new(
                move || {
                    let _ = rev();
                    let mut rows = r_list.entries();
                    rows.reverse();
                    rows
                },
                |e: &RpcTraceEntry| e.id,
                move |entry_sig: ReadSignal<RpcTraceEntry>| {
                    let entry = untrack(|| entry_sig.get());
                    render_rpc_row(entry, pal)
                },
            )
            .into_any_view(),
        ],
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![summary_bar, controls_bar, call_log]).into_any_view()
}

fn build_summary_bar(
    recorder: Arc<RpcDevToolsRecorder>,
    rev: impl Fn() -> u64 + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let r_tot = Arc::clone(&recorder);
    let r_ok = Arc::clone(&recorder);
    let r_err = Arc::clone(&recorder);
    let r_fault = recorder;

    dt_toolbar(
        pal,
        vec![
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Calls: {}", r_tot.len())
                },
                move || {
                    let p = pal();
                    (p.text, p.bg_elevated)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    let ok = r_ok.entries().into_iter().filter(|e| !e.is_error()).count();
                    format!("OK: {ok}")
                },
                move || {
                    let p = pal();
                    (p.success, p.success_bg)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    let errs = r_err.entries().into_iter().filter(RpcTraceEntry::is_error).count();
                    format!("Errors: {errs}")
                },
                move || {
                    let p = pal();
                    (p.error, p.error_bg)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    let f = r_fault.fault_config();
                    if f.offline {
                        "OFFLINE".to_owned()
                    } else if f.fail_next {
                        "FAIL NEXT".to_owned()
                    } else if let Some(code) = f.force_status {
                        format!("FORCE {code}")
                    } else {
                        "Ready".to_owned()
                    }
                },
                move || {
                    let p = pal();
                    (p.tag, p.bg_elevated)
                },
            ),
        ],
    )
    .into_any_view()
}

fn build_controls_bar(
    recorder: Arc<RpcDevToolsRecorder>,
    rev: impl Fn() -> u64 + Copy + 'static,
    bump: impl Fn() + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let r_off_a = Arc::clone(&recorder);
    let r_off_p = Arc::clone(&recorder);
    let r_fn_a = Arc::clone(&recorder);
    let r_fn_p = Arc::clone(&recorder);
    let r_f500_a = Arc::clone(&recorder);
    let r_f500_p = Arc::clone(&recorder);
    let r_clr = recorder;

    dt_toolbar(
        pal,
        vec![
            dt_chip(
                "nv-rpc-offline",
                "Offline",
                move || {
                    let _ = rev();
                    r_off_a.is_offline()
                },
                pal,
                move || {
                    r_off_p.set_offline(!r_off_p.is_offline());
                    bump();
                },
            ),
            dt_chip(
                "nv-rpc-fail-next",
                "Fail Next",
                move || {
                    let _ = rev();
                    r_fn_a.is_fail_next()
                },
                pal,
                move || {
                    r_fn_p.set_fail_next(!r_fn_p.is_fail_next());
                    bump();
                },
            ),
            dt_chip(
                "nv-rpc-force-500",
                "Force 500",
                move || {
                    let _ = rev();
                    r_f500_a.force_status() == Some(500)
                },
                pal,
                move || {
                    let next = if r_f500_p.force_status() == Some(500) {
                        None
                    } else {
                        Some(500)
                    };
                    r_f500_p.set_force_status(next);
                    bump();
                },
            ),
            dt_button("nv-rpc-clear", "Clear", pal, move || {
                r_clr.clear();
                bump();
            }),
        ],
    )
    .into_any_view()
}

fn render_rpc_row(
    entry: RpcTraceEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p_init = pal();
    let (status_label, status_fg, status_bg) = match (entry.http_status, entry.reply_kind) {
        (Some(code), Some(ReplyKind::Ok)) if (200..300).contains(&code) => {
            (format!("{code} OK"), p_init.success, p_init.success_bg)
        }
        (Some(code), Some(ReplyKind::Domain | ReplyKind::FormValidation)) => {
            (format!("{code} DOM"), p_init.warn, p_init.warn_bg)
        }
        (Some(code), _) => (format!("{code} ERR"), p_init.error, p_init.error_bg),
        (None, _) => ("ERR".to_owned(), p_init.error, p_init.error_bg),
    };

    let effect_label = match entry.effect {
        Effect::Query => "QUERY",
        Effect::Action => "ACTION",
    };
    let meta_str = format!(
        "{}ms  {}B -> {}B",
        entry.duration_ms, entry.req_bytes, entry.resp_bytes
    );

    let top = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(status_label, status_fg, status_bg))
        .child(dt_badge(effect_label, p_init.tag, p_init.bg_elevated))
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                        .text_color(p.text)
                        .font_size(11.0)
                })
                .child(Text(entry.procedure)),
        )
        .child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .flex_shrink(0.0)
                        .text_color(p.text_muted)
                        .font_size(10.0)
                })
                .child(Text(meta_str)),
        );

    let mut row = Node::new()
        .test_id(format!("nv-rpc-row-{}", entry.id))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(3.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg)
        })
        .child(top);

    if entry.invalidate_all || !entry.invalidated_tags.is_empty() {
        let mut tags_row = Node::new().style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(4.0),
        );
        if entry.invalidate_all {
            tags_row = tags_row.child(dt_badge("INVALIDATE *", p_init.warn, p_init.warn_bg));
        }
        for tag in entry.invalidated_tags.iter().take(6) {
            tags_row = tags_row.child(dt_badge(
                format!("tag:{tag}"),
                p_init.tag,
                p_init.bg_elevated,
            ));
        }
        if entry.invalidated_tags.len() > 6 {
            tags_row = tags_row.child(dt_badge(
                format!("+{} tags", entry.invalidated_tags.len() - 6),
                p_init.text_muted,
                p_init.bg_elevated,
            ));
        }
        row = row.child(tags_row);
    }

    if let Some(err) = entry.error {
        row = row.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new().text_color(p.error).font_size(10.0)
                })
                .child(Text(err)),
        );
    }

    row.into_any_view()
}

fn reactive_pill(
    label: impl Fn() -> String + 'static,
    colors: impl Fn() -> (nativeview_abi::ColorRgba, nativeview_abi::ColorRgba) + 'static,
) -> AnyView {
    Node::new()
        .style(move || {
            let (fg, bg) = colors();
            TypedStyle::new()
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .bg(bg)
                .text_color(fg)
                .font_size(10.0)
                .font_weight(600)
        })
        .child(Text(label))
        .into_any_view()
}
