//! Interactive NativeView tab view for the Network DevTools plugin (`"nv.http"`).

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_reactive::{LocalSignal, ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::devtools::kit::{
    DtPalette, dt_badge, dt_button, dt_chip, dt_empty, dt_scroll_pane, dt_section, dt_toolbar,
};
use nativeview_view::{AnyView, For, IntoAnyView, Node, Show, Text};

use super::recorder::{HttpDevToolsRecorder, HttpTraceEntry};

pub(super) fn build_network_view(
    recorder: Arc<HttpDevToolsRecorder>,
    ctx: PluginUiContext,
) -> AnyView {
    let local_rev = LocalSignal::new(0u64);
    let errors_only = LocalSignal::new(false);
    let pal = move || ctx.palette();
    let rev = move || ctx.refresh_tick.get().wrapping_add(local_rev.get());
    let bump = move || local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));

    let summary_bar = build_summary_bar(Arc::clone(&recorder), rev, pal);
    let controls_bar = build_controls_bar(Arc::clone(&recorder), rev, errors_only, bump, pal);

    let r_empty = Arc::clone(&recorder);
    let r_list = recorder;
    let list_section = dt_section(
        "Request Waterfall",
        pal,
        vec![
            Show::new(
                move || {
                    let _ = rev();
                    let only_err = errors_only.get();
                    r_empty
                        .entries()
                        .into_iter()
                        .all(|e| only_err && !e.is_error())
                },
                move || {
                    let msg = if errors_only.get() {
                        "No error responses recorded."
                    } else {
                        "No network requests recorded yet."
                    };
                    dt_empty(msg, pal)
                },
            )
            .into_any_view(),
            For::new(
                move || {
                    let _ = rev();
                    let only_err = errors_only.get();
                    let mut rows: Vec<HttpTraceEntry> = r_list
                        .entries()
                        .into_iter()
                        .filter(|e| !only_err || e.is_error())
                        .collect();
                    rows.reverse();
                    rows
                },
                |e: &HttpTraceEntry| e.id,
                move |entry_sig: ReadSignal<HttpTraceEntry>| {
                    let entry = untrack(|| entry_sig.get());
                    render_request_row(entry, pal)
                },
            )
            .into_any_view(),
        ],
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![summary_bar, controls_bar, list_section]).into_any_view()
}

fn build_summary_bar(
    recorder: Arc<HttpDevToolsRecorder>,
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
                    format!("Total: {}", r_tot.len())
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
                    let errs = r_err
                        .entries()
                        .into_iter()
                        .filter(HttpTraceEntry::is_error)
                        .count();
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
                    } else if let Some(code) = f.force_status {
                        format!("FORCE {code}")
                    } else if f.latency_ms > 0 {
                        format!("+{}ms", f.latency_ms)
                    } else {
                        "Online".to_owned()
                    }
                },
                move || {
                    let p = pal();
                    let _ = rev();
                    (p.tag, p.bg_elevated)
                },
            ),
        ],
    )
    .into_any_view()
}

fn build_controls_bar(
    recorder: Arc<HttpDevToolsRecorder>,
    rev: impl Fn() -> u64 + Copy + 'static,
    errors_only: LocalSignal<bool>,
    bump: impl Fn() + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let r_off_a = Arc::clone(&recorder);
    let r_off_p = Arc::clone(&recorder);
    let r_l0_a = Arc::clone(&recorder);
    let r_l0_p = Arc::clone(&recorder);
    let r_l250_a = Arc::clone(&recorder);
    let r_l250_p = Arc::clone(&recorder);
    let r_l1000_a = Arc::clone(&recorder);
    let r_l1000_p = Arc::clone(&recorder);
    let r_f500_a = Arc::clone(&recorder);
    let r_f500_p = Arc::clone(&recorder);
    let r_clr = recorder;

    dt_toolbar(
        pal,
        vec![
            dt_chip(
                "nv-http-offline",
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
                "nv-http-lat-0",
                "0ms",
                move || {
                    let _ = rev();
                    r_l0_a.latency_ms() == 0
                },
                pal,
                move || {
                    r_l0_p.set_latency_ms(0);
                    bump();
                },
            ),
            dt_chip(
                "nv-http-lat-250",
                "250ms",
                move || {
                    let _ = rev();
                    r_l250_a.latency_ms() == 250
                },
                pal,
                move || {
                    r_l250_p.set_latency_ms(250);
                    bump();
                },
            ),
            dt_chip(
                "nv-http-lat-1000",
                "1000ms",
                move || {
                    let _ = rev();
                    r_l1000_a.latency_ms() == 1000
                },
                pal,
                move || {
                    r_l1000_p.set_latency_ms(1000);
                    bump();
                },
            ),
            dt_chip(
                "nv-http-force-500",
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
            dt_chip(
                "nv-http-errors-only",
                "Errors Only",
                move || errors_only.get(),
                pal,
                move || {
                    errors_only.set(!errors_only.with_untracked(|v| *v));
                    bump();
                },
            ),
            dt_button("nv-http-clear", "Clear", pal, move || {
                r_clr.clear();
                bump();
            }),
        ],
    )
    .into_any_view()
}

fn render_request_row(
    entry: HttpTraceEntry,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p_init = pal();
    let (status_label, status_fg, status_bg) = match entry.status {
        Some(code) if (200..300).contains(&code) => {
            (code.to_string(), p_init.success, p_init.success_bg)
        }
        Some(code) if (300..400).contains(&code) => {
            (code.to_string(), p_init.tag, p_init.bg_elevated)
        }
        Some(code) if (400..500).contains(&code) => (code.to_string(), p_init.warn, p_init.warn_bg),
        Some(code) => (code.to_string(), p_init.error, p_init.error_bg),
        None => ("ERR".to_owned(), p_init.error, p_init.error_bg),
    };

    let duration_str = format!("{}ms", entry.duration_ms);
    let size_str = format!(
        "{} / {}",
        format_bytes(entry.req_bytes),
        format_bytes(entry.resp_bytes)
    );
    let detail_line = entry
        .error
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| (!entry.body_preview.is_empty()).then(|| entry.body_preview.clone()));

    let mut top = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(status_label, status_fg, status_bg))
        .child(dt_badge(entry.method, p_init.tag, p_init.bg_elevated));

    if entry.kind == "rpc" {
        top = top.child(dt_badge("RPC", p_init.accent_fg, p_init.accent));
    }

    top = top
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
                .child(Text(entry.url_or_proc)),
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
                .child(Text(duration_str)),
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
                .child(Text(size_str)),
        );

    let mut row = Node::new()
        .test_id(format!("nv-http-row-{}", entry.id))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg)
        })
        .child(top);

    if let Some(detail) = detail_line {
        let is_err = entry.error.is_some();
        row = row.child(
            Node::new()
                .style(move || {
                    let p = pal();
                    TypedStyle::new()
                        .text_color(if is_err { p.error } else { p.text_muted })
                        .font_size(10.0)
                })
                .child(Text(detail)),
        );
    }

    row.into_any_view()
}

fn reactive_pill(
    label: impl Fn() -> String + 'static,
    colors: impl Fn() -> (ColorRgba, ColorRgba) + 'static,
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

fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes}B")
    }
}
