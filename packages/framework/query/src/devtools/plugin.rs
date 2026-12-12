//! Runtime NativeView `view!` + headless DevTools plugin (`"nv.query"`, title `"Query"`,
//! category `"state"`) backed by [`QueryClient`] / [`crate::ErasedQueryClient`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_engine::devtools::{
    DevToolsPluginMeta, PluginActionDesc, PluginParamDesc, PluginValue,
};
use nativeview_reactive::{untrack, LocalSignal, ReadSignal};
use nativeview_rpc::Tag64;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::{PluginUiContext, ViewDevToolsPlugin};
use nativeview_view::{AnyView, For, IntoAnyView, Node, Show, Text};

use crate::engine::QueryClient;

use super::inspect::{QueryCacheSnapshot, QueryEntrySnapshot, QueryEntryState};

/// Builds the runtime Query Cache DevTools plugin (`id = "nv.query"`, `title = "Query"`,
/// `category = "state"`) inspecting `client` (works with both [`QueryClient`] and
/// [`crate::ErasedQueryClient`]).
#[must_use]
pub fn query_devtools_plugin<T: 'static, C: 'static>(
    client: QueryClient<T, C>,
) -> ViewDevToolsPlugin {
    let meta = DevToolsPluginMeta {
        id: "nv.query".to_owned(),
        title: "Query".to_owned(),
        category: "state".to_owned(),
        has_ui: true,
        has_node_inspector: false,
        actions: action_descriptors(),
    };

    let ui_client = client.clone();
    let snap_client = client.clone();
    let act_client = client;

    ViewDevToolsPlugin::new(meta, move |ctx| build_query_view(ui_client.clone(), ctx))
        .with_snapshot(move |_| build_snapshot(&snap_client.inspect_cache()))
        .with_action_handler(move |action, args, _| handle_action(&act_client, action, args))
}

fn action_descriptors() -> Vec<PluginActionDesc> {
    vec![
        PluginActionDesc {
            name: "invalidate_all".to_owned(),
            description: "Invalidate all cached query slots (bumps wildcard epoch).".to_owned(),
            params: Vec::new(),
        },
        PluginActionDesc {
            name: "invalidate_tag".to_owned(),
            description: "Invalidate all query slots attached to a Tag64 (static name or hex hash).".to_owned(),
            params: vec![PluginParamDesc {
                name: "tag".to_owned(),
                kind: "string".to_owned(),
                required: true,
                description: "Static tag name (e.g. \"issues.list\"), 16-hex Tag64, or \"0x...\" hex value.".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "gc_sweep".to_owned(),
            description: "Run a bounded GC sweep to evict expired inactive cache slots.".to_owned(),
            params: vec![PluginParamDesc {
                name: "max_steps".to_owned(),
                kind: "int".to_owned(),
                required: false,
                description: "Maximum slab slots to inspect (defaults to all live slots).".to_owned(),
            }],
        },
        PluginActionDesc {
            name: "invalidate_entry".to_owned(),
            description: "Invalidate a single query cache slot by its packed handle_id.".to_owned(),
            params: vec![PluginParamDesc {
                name: "handle_id".to_owned(),
                kind: "int".to_owned(),
                required: true,
                description: "Packed 64-bit handle_id from snapshot().entries[].handle_id.".to_owned(),
            }],
        },
    ]
}

fn build_snapshot(snap: &QueryCacheSnapshot) -> PluginValue {
    let entries = snap.entries.iter().map(entry_to_value);
    PluginValue::map([
        ("now_ms", PluginValue::Int(snap.now_ms as i64)),
        ("wildcard_epoch", PluginValue::Int(i64::from(snap.wildcard_epoch))),
        ("total", PluginValue::Int(snap.total as i64)),
        ("fresh", PluginValue::Int(snap.fresh as i64)),
        ("stale", PluginValue::Int(snap.stale as i64)),
        ("fetching", PluginValue::Int(snap.fetching as i64)),
        ("error", PluginValue::Int(snap.error as i64)),
        ("pending", PluginValue::Int(snap.pending as i64)),
        ("active", PluginValue::Int(snap.active as i64)),
        ("entries", PluginValue::list(entries)),
    ])
}

fn entry_to_value(e: &QueryEntrySnapshot) -> PluginValue {
    let tags = e.tags.iter().map(|t| PluginValue::str(t.to_string()));
    PluginValue::map([
        ("handle_id", PluginValue::Int(e.handle_id as i64)),
        ("procedure", PluginValue::str(e.procedure.clone())),
        ("key_hash", PluginValue::str(format!("0x{:016x}", e.key_hash))),
        ("state", PluginValue::str(e.state.as_str())),
        ("observers", PluginValue::Int(i64::from(e.observers))),
        ("fetch_count", PluginValue::Int(i64::from(e.fetch_count))),
        (
            "optimistic_layers",
            PluginValue::Int(e.optimistic_layers as i64),
        ),
        ("age_ms", PluginValue::Int(e.age_ms as i64)),
        ("stale_time_ms", PluginValue::Int(i64::from(e.stale_time_ms))),
        ("is_invalidated", PluginValue::Bool(e.is_invalidated)),
        ("tags", PluginValue::list(tags)),
        ("subscribed_all", PluginValue::Bool(e.subscribed_all)),
    ])
}

fn find_arg<'a>(args: &'a [(String, PluginValue)], name: &str) -> Option<&'a PluginValue> {
    args.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn parse_tag_arg(val: &PluginValue) -> Result<Tag64, String> {
    match val {
        PluginValue::Int(n) => Ok(Tag64::from_raw(*n as u64)),
        PluginValue::Str(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err("`tag` must be non-empty".to_owned());
            }
            if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
                let raw = u64::from_str_radix(hex, 16)
                    .map_err(|_| format!("invalid hex Tag64 `{trimmed}`"))?;
                return Ok(Tag64::from_raw(raw));
            }
            if let Some(tag) = Tag64::from_hex(trimmed) {
                return Ok(tag);
            }
            Ok(Tag64::of(trimmed))
        }
        other => Err(format!("invalid `tag` arg {other:?}: expected string or int")),
    }
}

fn handle_action<T, C>(
    client: &QueryClient<T, C>,
    action: &str,
    args: &[(String, PluginValue)],
) -> Result<PluginValue, String> {
    match action {
        "invalidate_all" => {
            let active = client.invalidate_all();
            Ok(PluginValue::map([
                ("active_invalidated", PluginValue::Int(active.len() as i64)),
                ("cache", build_snapshot(&client.inspect_cache())),
            ]))
        }
        "invalidate_tag" => {
            let raw = find_arg(args, "tag")
                .ok_or_else(|| "missing required arg `tag`".to_owned())?;
            let tag = parse_tag_arg(raw)?;
            let active = client.invalidate_tags(&[tag]);
            Ok(PluginValue::map([
                ("tag", PluginValue::str(tag.to_string())),
                ("active_invalidated", PluginValue::Int(active.len() as i64)),
                ("cache", build_snapshot(&client.inspect_cache())),
            ]))
        }
        "gc_sweep" => {
            let max_steps = match find_arg(args, "max_steps") {
                None | Some(PluginValue::Null) => usize::MAX,
                Some(PluginValue::Int(n)) if *n >= 0 => usize::try_from(*n).unwrap_or(usize::MAX),
                Some(other) => {
                    return Err(format!("invalid `max_steps` arg {other:?}: expected non-negative int"));
                }
            };
            let evicted = client.gc_sweep(max_steps);
            Ok(PluginValue::map([
                ("evicted", PluginValue::Int(evicted as i64)),
                ("cache", build_snapshot(&client.inspect_cache())),
            ]))
        }
        "invalidate_entry" => {
            let raw = find_arg(args, "handle_id")
                .and_then(PluginValue::as_i64)
                .ok_or_else(|| "missing required int arg `handle_id`".to_owned())?;
            let invalidated = client.invalidate_handle_id(raw as u64);
            Ok(PluginValue::map([
                ("invalidated", PluginValue::Bool(invalidated)),
                ("cache", build_snapshot(&client.inspect_cache())),
            ]))
        }
        _ => Err(format!("unknown nv.query action `{action}`")),
    }
}

fn build_query_view<T: 'static, C: 'static>(
    client: QueryClient<T, C>,
    ctx: PluginUiContext,
) -> AnyView {
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();
    let rev = move || ctx.refresh_tick.get().wrapping_add(local_rev.get());
    let bump = move || local_rev.set(local_rev.with_untracked(|v| v.wrapping_add(1)));

    let stats_bar = build_stats_bar(client.clone(), rev, pal);
    let controls_bar = build_controls_bar(client.clone(), bump, pal);

    let c_empty = client.clone();
    let c_list = client.clone();
    let c_row = client;
    let entries_section = dt_section(
        "Cache Entries",
        pal,
        vec![
            Show::new(
                move || {
                    let _ = rev();
                    c_empty.live_slot_count() == 0
                },
                move || dt_empty("No cached queries.", pal),
            )
            .into_any_view(),
            For::new(
                move || {
                    let _ = rev();
                    c_list.inspect_entries()
                },
                |e: &QueryEntrySnapshot| e.handle_id,
                move |entry_sig: ReadSignal<QueryEntrySnapshot>| {
                    render_entry_row(c_row.clone(), entry_sig, bump, pal)
                },
            )
            .into_any_view(),
        ],
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![stats_bar, controls_bar, entries_section]).into_any_view()
}

fn build_stats_bar<T: 'static, C: 'static>(
    client: QueryClient<T, C>,
    rev: impl Fn() -> u64 + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let c_tot = client.clone();
    let c_fresh = client.clone();
    let c_stale = client.clone();
    let c_fetch = client.clone();
    let c_err = client;

    dt_toolbar(
        pal,
        vec![
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Total: {}", c_tot.inspect_cache().total)
                },
                move || {
                    let p = pal();
                    (p.text, p.bg_elevated)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Fresh: {}", c_fresh.inspect_cache().fresh)
                },
                move || {
                    let p = pal();
                    (p.success, p.success_bg)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Stale: {}", c_stale.inspect_cache().stale)
                },
                move || {
                    let p = pal();
                    (p.warn, p.warn_bg)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Fetching: {}", c_fetch.inspect_cache().fetching)
                },
                move || {
                    let p = pal();
                    (p.tag, p.bg_selected)
                },
            ),
            reactive_pill(
                move || {
                    let _ = rev();
                    format!("Error: {}", c_err.inspect_cache().error)
                },
                move || {
                    let p = pal();
                    (p.error, p.error_bg)
                },
            ),
        ],
    )
    .into_any_view()
}

fn build_controls_bar<T: 'static, C: 'static>(
    client: QueryClient<T, C>,
    bump: impl Fn() + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let c_inv = client.clone();
    let c_gc = client;

    dt_toolbar(
        pal,
        vec![
            dt_button("nv-query-invalidate-all", "Invalidate All", pal, move || {
                let _ = c_inv.invalidate_all();
                bump();
            }),
            dt_button("nv-query-gc-sweep", "GC Sweep", pal, move || {
                let _ = c_gc.gc_sweep(usize::MAX);
                bump();
            }),
        ],
    )
    .into_any_view()
}

fn state_colors(state: QueryEntryState, p: DtPalette) -> (ColorRgba, ColorRgba) {
    match state {
        QueryEntryState::Fresh => (p.success, p.success_bg),
        QueryEntryState::Stale => (p.warn, p.warn_bg),
        QueryEntryState::Fetching => (p.tag, p.bg_selected),
        QueryEntryState::Error => (p.error, p.error_bg),
        QueryEntryState::Pending => (p.text_muted, p.bg_elevated),
    }
}

fn render_entry_row<T: 'static, C: 'static>(
    client: QueryClient<T, C>,
    entry_sig: ReadSignal<QueryEntrySnapshot>,
    bump: impl Fn() + Copy + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let initial = untrack(|| entry_sig.get());
    let handle_id = initial.handle_id;
    let handle = initial.handle;
    let key_short = format!("#{:08x}", initial.key_hash & 0xffff_ffff);
    let p_init = pal();

    let status_pill = reactive_pill(
        move || entry_sig.get().state.as_str().to_owned(),
        move || state_colors(entry_sig.get().state, pal()),
    );

    let inv_btn = Node::new()
        .test_id(format!("nv-query-invalidate-{handle_id}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_elevated)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .text_color(p.text)
                .font_size(10.0)
                .font_weight(500)
        })
        .on_press(move |_| {
            client.invalidate_handles(&[handle]);
            bump();
        })
        .child(Text("Invalidate"));

    let top = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(status_pill)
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
                .child(Text(move || {
                    let e = entry_sig.get();
                    format!("{} {key_short}", e.procedure)
                })),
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
                .child(Text(move || {
                    let e = entry_sig.get();
                    if e.optimistic_layers > 0 {
                        format!(
                            "obs:{}  fetches:{}  opt:{}  {}ms",
                            e.observers, e.fetch_count, e.optimistic_layers, e.age_ms
                        )
                    } else {
                        format!("obs:{}  fetches:{}  {}ms", e.observers, e.fetch_count, e.age_ms)
                    }
                })),
        )
        .child(inv_btn);

    let mut row = Node::new()
        .test_id(format!("nv-query-row-{handle_id}"))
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

    if initial.subscribed_all || !initial.tags.is_empty() {
        let mut tags_row = Node::new().style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(4.0),
        );
        if initial.subscribed_all {
            tags_row = tags_row.child(dt_badge("tag:*", p_init.warn, p_init.warn_bg));
        }
        for tag in initial.tags.iter().take(6) {
            tags_row = tags_row.child(dt_badge(
                format!("tag:{tag}"),
                p_init.tag,
                p_init.bg_elevated,
            ));
        }
        row = row.child(tags_row);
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
