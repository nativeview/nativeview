//! NativeView DevTools UI for `"nv.filesystem"`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::{FilesystemDevToolsRecorder, FilesystemOpEntry, FilesystemOpKind};

pub(super) fn build_view(ctx: PluginUiContext, recorder: FilesystemDevToolsRecorder) -> AnyView {
    let errors_only = LocalSignal::new(false);
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();

    let rec_clear = recorder.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_chip(
                "fs-filter-all",
                "All Ops",
                move || !errors_only.get(),
                pal,
                move || errors_only.set(false),
            ),
            dt_chip(
                "fs-filter-errors",
                "Errors Only",
                move || errors_only.get(),
                pal,
                move || errors_only.set(true),
            ),
            dt_button("fs-clear-log", "Clear Log", pal, move || {
                rec_clear.clear();
                local_rev.set(local_rev.get().wrapping_add(1));
            }),
        ],
    )
    .into_any_view();

    let rec_key = recorder.clone();
    let rec_body = recorder;
    let dynamic_body = Match::new(
        move || {
            (
                ctx.refresh_tick.get(),
                local_rev.get(),
                errors_only.get(),
                ctx.dark_mode.get(),
                rec_key.revision(),
            )
        },
        move |&(_, _, only_errors, dark_mode, _)| {
            let p = DtPalette::for_mode(dark_mode);
            let stats = rec_body.stats();
            let roots = rec_body.sandbox_roots();
            let entries = rec_body.entries();

            let mut root_rows: Vec<AnyView> = vec![
                dt_kv("Total Ops", stats.total_ops.to_string(), pal),
                dt_kv("Errors", stats.error_count.to_string(), pal),
                dt_kv("Total Bytes", format_bytes(stats.total_bytes), pal),
                dt_kv("Buffer", format!("{} / {}", stats.retained_ops, stats.capacity), pal),
            ];
            if roots.is_empty() {
                root_rows.push(dt_empty("No sandbox roots registered.", pal));
            } else {
                for r in roots {
                    root_rows.push(dt_kv(format!("root:{}", r.name), r.path, pal));
                }
            }

            let filtered: Vec<FilesystemOpEntry> = entries
                .into_iter()
                .rev()
                .filter(|e| !only_errors || e.error.is_some())
                .collect();

            let log_rows: Vec<AnyView> = if filtered.is_empty() {
                vec![dt_empty(
                    if only_errors {
                        "No failed filesystem operations."
                    } else {
                        "No filesystem operations recorded."
                    },
                    pal,
                )]
            } else {
                filtered.into_iter().map(|e| render_op_row(e, p)).collect()
            };

            Node::new()
                .style(TypedStyle::new().flex_col().gap(8.0))
                .child(dt_section("Sandbox Roots & Stats", pal, root_rows))
                .child(dt_section(
                    if only_errors {
                        "Operation Log (Errors)"
                    } else {
                        "Operation Log"
                    },
                    pal,
                    log_rows,
                ))
                .into_any_view()
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, dynamic_body]).into_any_view()
}

fn kind_colors(kind: FilesystemOpKind, has_error: bool, p: DtPalette) -> (ColorRgba, ColorRgba) {
    if has_error {
        return (p.error, p.error_bg);
    }
    match kind {
        FilesystemOpKind::Read | FilesystemOpKind::List | FilesystemOpKind::Stat => {
            (p.tag, p.bg_elevated)
        }
        FilesystemOpKind::Write | FilesystemOpKind::Mkdir => (p.success, p.success_bg),
        FilesystemOpKind::Remove => (p.warn, p.warn_bg),
    }
}

fn render_op_row(entry: FilesystemOpEntry, p: DtPalette) -> AnyView {
    let has_err = entry.error.is_some();
    let (fg, bg) = kind_colors(entry.kind, has_err, p);
    let meta = format!(
        "#{} · {} · {}",
        entry.seq,
        format_bytes(entry.bytes),
        format_duration(entry.duration_us)
    );
    let mut row = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .gap(3.0)
                .padding_xy(6.0, 5.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if has_err { p.error } else { p.border })
                .bg(p.bg_elevated),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(6.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(dt_badge(entry.kind.badge_label(), fg, bg))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().text_color(p.text).font_size(11.0))
                                .child(Text(entry.path)),
                        ),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                        .child(Text(meta)),
                ),
        );

    if let Some(err) = entry.error {
        row = row.child(
            Node::new()
                .style(TypedStyle::new().text_color(p.error).font_size(10.0))
                .child(Text(format!("Error: {err}"))),
        );
    }

    row.into_any_view()
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn format_duration(us: u64) -> String {
    if us < 1000 {
        format!("{us} us")
    } else {
        format!("{:.2} ms", us as f64 / 1000.0)
    }
}
