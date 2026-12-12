//! NativeView `view!` tab implementation for [`super::storage_devtools_plugin`].

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CursorKind, FlexWrap};
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_chip, dt_empty, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::target::{format_byte_size, StorageDevToolsTarget, StorageRowSnapshot, StorageSnapshot};

#[derive(Clone, PartialEq, Eq)]
struct StorageUiFrame {
    selected_ns: Option<String>,
    status_note: Option<String>,
    snapshot: StorageSnapshot,
}

pub(crate) fn build_storage_view(target: StorageDevToolsTarget, ctx: PluginUiContext) -> AnyView {
    let pal = move || ctx.palette();
    let rev = LocalSignal::new(0u64);
    let selected_ns: LocalSignal<Option<String>> = LocalSignal::new(None);
    let status_note: LocalSignal<Option<String>> = LocalSignal::new(None);

    let bump = move || {
        let next = untrack(|| rev.get()).wrapping_add(1);
        rev.set(next);
    };

    let t_compact = target.clone();
    let t_clear = target.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![
            dt_button("nv-dt-storage-refresh", "Refresh", pal, move || {
                status_note.set(None);
                bump();
            }),
            dt_button("nv-dt-storage-compact", "Compact", pal, move || {
                let ns = untrack(|| selected_ns.get());
                match t_compact.compact_namespace(ns.as_deref()) {
                    Ok((count, before, after)) => {
                        status_note.set(Some(format!(
                            "Compacted {count} ns: {} -> {}",
                            format_byte_size(before),
                            format_byte_size(after)
                        )));
                    }
                    Err(err) => status_note.set(Some(format!("Compact error: {err}"))),
                }
                bump();
            }),
            dt_button("nv-dt-storage-clear", "Clear Namespace", pal, move || {
                let ns = untrack(|| selected_ns.get());
                match t_clear.clear_namespace(ns.as_deref()) {
                    Ok((label, cleared)) => {
                        status_note.set(Some(format!("Cleared {cleared} keys in `{label}`")));
                    }
                    Err(err) => status_note.set(Some(format!("Clear error: {err}"))),
                }
                bump();
            }),
        ],
    )
    .into_any_view();

    let t_snap = target.clone();
    let body = Match::new(
        move || {
            let _ = ctx.refresh_tick.get();
            let _ = rev.get();
            let ns_filter = selected_ns.get();
            let note = status_note.get();
            let snapshot = t_snap.capture_snapshot(ns_filter.as_deref());
            StorageUiFrame {
                selected_ns: ns_filter,
                status_note: note,
                snapshot,
            }
        },
        move |frame: &StorageUiFrame| {
            render_storage_body(target.clone(), frame.clone(), selected_ns, status_note, rev, pal)
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn render_storage_body(
    target: StorageDevToolsTarget,
    frame: StorageUiFrame,
    selected_ns: LocalSignal<Option<String>>,
    status_note: LocalSignal<Option<String>>,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let snap = &frame.snapshot;

    let mut badges: Vec<AnyView> = vec![
        dt_badge(
            format!("Namespaces: {}", snap.namespaces.len()),
            p.tag,
            p.bg_elevated,
        ),
        dt_badge(format!("Keys: {}", snap.total_keys), p.success, p.success_bg),
        dt_badge(
            format!("Data: {}", format_byte_size(snap.total_bytes)),
            p.text,
            p.bg_elevated,
        ),
    ];
    if let Some(wal) = snap.total_wal_bytes {
        badges.push(dt_badge(
            format!("WAL: {}", format_byte_size(wal)),
            p.warn,
            p.warn_bg,
        ));
    }

    let mut summary_row = Node::new()
        .test_id("nv-dt-storage-summary")
        .style(
            TypedStyle::new()
                .flex_row()
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0),
        );
    for badge in badges {
        summary_row = summary_row.child(badge);
    }

    let mut ns_chips: Vec<AnyView> = vec![dt_chip(
        "nv-dt-storage-ns-all",
        "All",
        move || selected_ns.get().is_none(),
        pal,
        move || {
            selected_ns.set(None);
        },
    )];
    for ns in &snap.namespaces {
        let ns_name = ns.name.clone();
        let ns_label = format!("{} ({})", ns.name, ns.key_count);
        let active_ns = ns_name.clone();
        let click_ns = ns_name.clone();
        let test_id = format!("nv-dt-storage-ns-{}", ns.name);
        ns_chips.push(dynamic_chip(
            test_id,
            ns_label,
            move || selected_ns.get().as_deref() == Some(active_ns.as_str()),
            pal,
            move || {
                selected_ns.set(Some(click_ns.clone()));
            },
        ));
    }
    let ns_bar = dt_toolbar(pal, ns_chips).into_any_view();

    let mut children: Vec<AnyView> = vec![summary_row.into_any_view(), ns_bar];

    if let Some(note) = &frame.status_note {
        let note_text = note.clone();
        children.push(
            Node::new()
                .test_id("nv-dt-storage-status")
                .style(move || {
                    let pal_now = pal();
                    TypedStyle::new()
                        .padding_xy(8.0, 4.0)
                        .border_radius(4.0)
                        .bg(pal_now.bg_elevated)
                        .text_color(pal_now.text_muted)
                        .font_size(10.5)
                })
                .child(Text(note_text))
                .into_any_view(),
        );
    }

    let entry_rows: Vec<AnyView> = if snap.entries.is_empty() {
        vec![dt_empty("No stored key-value entries in selection.", pal)]
    } else {
        snap.entries
            .iter()
            .enumerate()
            .map(|(idx, row)| {
                render_entry_row(idx, row, target.clone(), status_note, rev, pal)
            })
            .collect()
    };

    let section_title = match &frame.selected_ns {
        Some(ns) => format!("Entries — {ns} ({})", snap.entries.len()),
        None => format!("Entries ({})", snap.entries.len()),
    };
    children.push(dt_section(section_title, pal, entry_rows).into_any_view());

    let mut container = Node::new().style(TypedStyle::new().flex_col().gap(8.0));
    for child in children {
        container = container.child(child);
    }
    container.into_any_view()
}

fn render_entry_row(
    idx: usize,
    row: &StorageRowSnapshot,
    target: StorageDevToolsTarget,
    status_note: LocalSignal<Option<String>>,
    rev: LocalSignal<u64>,
    pal: impl Fn() -> DtPalette + Copy + 'static,
) -> AnyView {
    let p = pal();
    let ns = row.namespace.clone();
    let raw_key = row.raw_key.clone();
    let key_display = row.key_display.clone();
    let value_preview = row.value_preview.clone();
    let size_label = format_byte_size(row.value_bytes as u64);
    let del_test_id = format!("nv-dt-storage-del-{idx}");
    let del_key_label = key_display.clone();

    let delete_btn = Node::new()
        .test_id(del_test_id)
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .flex_shrink(0.0)
                .padding_xy(6.0, 2.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.error)
                .bg(pal_now.error_bg)
                .text_color(pal_now.error)
                .font_size(10.0)
                .font_weight(600)
        })
        .on_press(move |_| {
            match target.delete_key(Some(&ns), &raw_key) {
                Ok((_, true)) => {
                    status_note.set(Some(format!("Deleted `{del_key_label}`")));
                }
                Ok((_, false)) => {
                    status_note.set(Some(format!("Key `{del_key_label}` already absent")));
                }
                Err(err) => status_note.set(Some(format!("Delete error: {err}"))),
            }
            let next = untrack(|| rev.get()).wrapping_add(1);
            rev.set(next);
        })
        .child(Text("Delete"));

    Node::new()
        .test_id(format!("nv-dt-storage-row-{idx}"))
        .style(move || {
            let pal_now = pal();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(pal_now.border)
                .bg(pal_now.bg)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_col()
                        .flex_grow(1.0)
                        .flex_shrink(1.0)
                        .gap(2.0),
                )
                .child(
                    Node::new()
                        .style(
                            TypedStyle::new()
                                .flex_row()
                                .align_items(FlexAlign::Center)
                                .gap(6.0),
                        )
                        .child(dt_badge(row.namespace.clone(), p.tag, p.bg_elevated))
                        .child(
                            Node::new()
                                .style(move || {
                                    let pal_now = pal();
                                    TypedStyle::new()
                                        .text_color(pal_now.text)
                                        .font_size(11.0)
                                        .font_weight(600)
                                })
                                .child(Text(key_display)),
                        )
                        .child(dt_badge(size_label, p.text_muted, p.bg_elevated)),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let pal_now = pal();
                            TypedStyle::new()
                                .text_color(pal_now.text_muted)
                                .font_size(10.5)
                        })
                        .child(Text(value_preview)),
                ),
        )
        .child(delete_btn)
        .into_any_view()
}

fn dynamic_chip(
    test_id: String,
    label: String,
    active: impl Fn() -> bool + 'static,
    pal: impl Fn() -> DtPalette + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> AnyView {
    Node::new()
        .test_id(test_id)
        .style(move || {
            let p = pal();
            let on = active();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(8.0, 4.0)
                .border_radius(5.0)
                .border_width(1.0)
                .border_color(if on { p.accent } else { p.border })
                .bg(if on { p.accent } else { p.bg_elevated })
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .text_color(if on { p.accent_fg } else { p.text })
                .font_size(11.0)
                .font_weight(if on { 600 } else { 500 })
        })
        .on_press(move |_| on_press())
        .child(Text(label))
        .into_any_view()
}
