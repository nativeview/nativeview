//! NativeView DevTools UI for `"nv.assets"`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar,
    DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::{AssetLoadEvent, AssetRecord, AssetsDevToolsRecorder};

pub(super) fn build_view(ctx: PluginUiContext, recorder: AssetsDevToolsRecorder) -> AnyView {
    let errors_only = LocalSignal::new(false);
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();

    let rec_clear = recorder.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_chip(
                "assets-filter-all",
                "All",
                move || !errors_only.get(),
                pal,
                move || errors_only.set(false),
            ),
            dt_chip(
                "assets-filter-errors",
                "Errors Only",
                move || errors_only.get(),
                pal,
                move || errors_only.set(true),
            ),
            dt_button("assets-clear-log", "Clear Log", pal, move || {
                rec_clear.clear_log();
                local_rev.set(local_rev.get().wrapping_add(1));
            }),
        ],
    )
    .into_any_view();

    let rec_key = recorder.clone();
    let rec_body = recorder;
    let body = Match::new(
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
            let assets = rec_body.assets();
            let log = rec_body.log();

            let mut summary_rows = vec![
                dt_kv(
                    "Bundle Root",
                    rec_body
                        .bundle_root()
                        .map_or_else(|| "(none)".to_owned(), |r| r.display().to_string()),
                    pal,
                ),
                dt_kv("Registered Assets", stats.registered_count.to_string(), pal),
                dt_kv("Total Bytes", format_bytes(stats.total_bytes), pal),
                dt_kv(
                    "Cache Hits / Misses",
                    format!(
                        "{} / {} ({:.1}%)",
                        stats.cache_hits, stats.cache_misses, stats.hit_rate_pct
                    ),
                    pal,
                ),
                dt_kv("Load Errors", stats.error_count.to_string(), pal),
            ];
            if let Some(cap) = rec_body.max_bytes() {
                summary_rows.push(dt_kv("Max Asset Size", format_bytes(cap as u64), pal));
            }

            let filtered_assets: Vec<AssetRecord> = assets
                .into_iter()
                .filter(|a| !only_errors || a.last_error.is_some())
                .collect();
            let asset_rows: Vec<AnyView> = if filtered_assets.is_empty() {
                vec![dt_empty(
                    if only_errors {
                        "No assets with load errors."
                    } else {
                        "No assets registered or loaded."
                    },
                    pal,
                )]
            } else {
                filtered_assets
                    .into_iter()
                    .map(|a| render_asset_row(a, p))
                    .collect()
            };

            let filtered_log: Vec<AssetLoadEvent> = log
                .into_iter()
                .rev()
                .filter(|e| !only_errors || e.error.is_some())
                .collect();
            let log_rows: Vec<AnyView> = if filtered_log.is_empty() {
                vec![dt_empty(
                    if only_errors {
                        "No failed asset loads recorded."
                    } else {
                        "No asset load events recorded."
                    },
                    pal,
                )]
            } else {
                filtered_log
                    .into_iter()
                    .map(|e| render_log_row(e, p))
                    .collect()
            };

            Node::new()
                .style(TypedStyle::new().flex_col().gap(8.0))
                .child(dt_section("Bundle & Cache Stats", pal, summary_rows))
                .child(dt_section("Registered & Loaded Assets", pal, asset_rows))
                .child(dt_section("Recent Load Log", pal, log_rows))
                .into_any_view()
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn render_asset_row(asset: AssetRecord, p: DtPalette) -> AnyView {
    let has_err = asset.last_error.is_some();
    let meta = format!(
        "{} · hits:{} miss:{} · {}",
        format_bytes(asset.byte_size),
        asset.cache_hits,
        asset.cache_misses,
        asset.source_name
    );

    let mut left = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(
            asset.kind.badge_label(),
            if has_err { p.error } else { p.tag },
            if has_err { p.error_bg } else { p.bg },
        ))
        .child(
            Node::new()
                .style(TypedStyle::new().text_color(p.text).font_size(11.0))
                .child(Text(asset.id)),
        );
    if has_err {
        left = left.child(dt_badge("ERROR", p.error, p.error_bg));
    }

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
                        .gap(8.0),
                )
                .child(left)
                .child(
                    Node::new()
                        .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                        .child(Text(meta)),
                ),
        );

    if let Some(err) = asset.last_error {
        row = row.child(
            Node::new()
                .style(TypedStyle::new().text_color(p.error).font_size(10.0))
                .child(Text(format!("Error: {err}"))),
        );
    }

    row.into_any_view()
}

fn render_log_row(ev: AssetLoadEvent, p: DtPalette) -> AnyView {
    let (status_lbl, fg, bg) = if ev.error.is_some() {
        ("ERR", p.error, p.error_bg)
    } else if ev.cache_hit {
        ("HIT", p.success, p.success_bg)
    } else {
        ("MISS", p.warn, p.warn_bg)
    };

    let meta = format!(
        "#{} · {} · {}",
        ev.seq,
        format_bytes(ev.byte_size),
        format_duration(ev.duration_us)
    );
    let mut row = Node::new()
        .style(
            TypedStyle::new()
                .flex_col()
                .gap(2.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(if ev.error.is_some() { p.error } else { p.border })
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
                        .child(dt_badge(status_lbl, fg, bg))
                        .child(dt_badge(ev.kind.badge_label(), p.tag, p.bg))
                        .child(
                            Node::new()
                                .style(TypedStyle::new().text_color(p.text).font_size(11.0))
                                .child(Text(ev.id)),
                        ),
                )
                .child(
                    Node::new()
                        .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                        .child(Text(meta)),
                ),
        );

    if let Some(err) = ev.error {
        row = row.child(
            Node::new()
                .style(TypedStyle::new().text_color(p.error).font_size(10.0))
                .child(Text(err)),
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
