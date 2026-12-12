//! NativeView DevTools UI for `"nv.desktop_menu"`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::CursorKind;
use nativeview_view::devtools::kit::{
    dt_badge, dt_button, dt_empty, dt_kv, dt_scroll_pane, dt_section, dt_toolbar, DtPalette,
};
use nativeview_view::devtools::PluginUiContext;
use nativeview_view::{AnyView, IntoAnyView, Match, Node, Text};

use super::recorder::{
    is_triggerable_item, item_display_label, menu_item_kind_badge, DesktopMenuDevToolsRecorder,
    DesktopMenuLogEntry,
};
use crate::MenuItemSpec;

pub(super) fn build_view(ctx: PluginUiContext, recorder: DesktopMenuDevToolsRecorder) -> AnyView {
    let local_rev = LocalSignal::new(0u64);
    let pal = move || ctx.palette();

    let rec_clear = recorder.clone();
    let toolbar = dt_toolbar(
        pal,
        vec![dt_button("menu-clear-log", "Clear Log", pal, move || {
            rec_clear.clear_log();
            local_rev.set(local_rev.get().wrapping_add(1));
        })],
    )
    .into_any_view();

    let rec_key = recorder.clone();
    let rec_body = recorder;
    let body = Match::new(
        move || {
            (
                ctx.refresh_tick.get(),
                local_rev.get(),
                ctx.dark_mode.get(),
                rec_key.revision(),
            )
        },
        move |&(_, _, dark_mode, _)| {
            let p = DtPalette::for_mode(dark_mode);
            let snap = rec_body.menus_snapshot();
            let log = rec_body.log();

            let app_rows: Vec<AnyView> = if snap.app_menu.is_empty() {
                vec![dt_empty("No application menu items set.", pal)]
            } else {
                snap.app_menu
                    .iter()
                    .map(|item| render_menu_item(item, p, rec_body.clone(), local_rev))
                    .collect()
            };

            let mut container = Node::new()
                .style(TypedStyle::new().flex_col().gap(8.0))
                .child(dt_section("Application Menu Bar", pal, app_rows));

            for (sid, items) in &snap.window_menus {
                let rows: Vec<AnyView> = items
                    .iter()
                    .map(|item| render_menu_item(item, p, rec_body.clone(), local_rev))
                    .collect();
                container = container.child(dt_section(
                    format!("Window Menu (Surface #{sid})"),
                    pal,
                    rows,
                ));
            }

            let tray_rows: Vec<AnyView> = if snap.tray_icons.is_empty() {
                vec![dt_empty("No system tray icons registered.", pal)]
            } else {
                let mut rows = Vec::new();
                for tray in &snap.tray_icons {
                    let vis = if tray.visible { "VISIBLE" } else { "HIDDEN" };
                    let title = if tray.title.is_empty() {
                        format!("Tray #{}", tray.tray_id)
                    } else {
                        format!("Tray #{}: {}", tray.tray_id, tray.title)
                    };
                    rows.push(dt_kv(
                        title,
                        format!("{vis} · {}", tray.tooltip),
                        pal,
                    ));
                    for item in &tray.menu_items {
                        rows.push(render_menu_item(item, p, rec_body.clone(), local_rev));
                    }
                }
                rows
            };
            container = container.child(dt_section("System Tray", pal, tray_rows));

            let log_rows: Vec<AnyView> = if log.is_empty() {
                vec![dt_empty("No menu or tray activations recorded.", pal)]
            } else {
                log.into_iter().rev().map(|e| render_log_row(e, p)).collect()
            };
            container = container.child(dt_section("Recent Activations", pal, log_rows));

            container.into_any_view()
        },
    )
    .into_any_view();

    dt_scroll_pane(pal, vec![toolbar, body]).into_any_view()
}

fn render_menu_item(
    item: &MenuItemSpec,
    p: DtPalette,
    recorder: DesktopMenuDevToolsRecorder,
    local_rev: LocalSignal<u64>,
) -> AnyView {
    let label = item_display_label(item);
    let indent = if item.parent_id == 0 { 6.0 } else { 18.0 };

    let mut left = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(menu_item_kind_badge(item.kind), p.tag, p.bg))
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .text_color(if item.enabled { p.text } else { p.text_muted })
                        .font_size(11.0),
                )
                .child(Text(format!("{label} (#{})", item.id))),
        );

    if !item.accelerator.is_empty() {
        left = left.child(dt_badge(item.accelerator.clone(), p.text_muted, p.bg));
    }
    if item.checked {
        left = left.child(dt_badge("CHECKED", p.success, p.success_bg));
    }
    if !item.enabled {
        left = left.child(dt_badge("DISABLED", p.warn, p.warn_bg));
    }

    let mut row = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(indent, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_elevated),
        )
        .child(left);

    if is_triggerable_item(item) {
        let id = item.id;
        row = row.child(
            Node::new()
                .test_id(format!("menu-trigger-{id}"))
                .style(
                    TypedStyle::new()
                        .cursor(CursorKind::Pointer)
                        .padding_xy(7.0, 3.0)
                        .border_radius(4.0)
                        .border_width(1.0)
                        .border_color(p.accent)
                        .bg(p.accent)
                        .text_color(p.accent_fg)
                        .font_size(10.0)
                        .font_weight(600),
                )
                .on_press(move |_| {
                    let _ = recorder.trigger_item(id);
                    local_rev.set(local_rev.get().wrapping_add(1));
                })
                .child(Text("Trigger")),
        );
    }

    row.into_any_view()
}

fn render_log_row(entry: DesktopMenuLogEntry, p: DtPalette) -> AnyView {
    let mut left = Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(6.0),
        )
        .child(dt_badge(entry.kind.badge_label(), p.success, p.success_bg));

    if entry.simulated {
        left = left.child(dt_badge("SIM", p.accent_fg, p.accent));
    }

    let text = match entry.item_id {
        Some(id) => format!("#{} {} (id={id})", entry.seq, entry.label),
        None => format!("#{} {}", entry.seq, entry.label),
    };
    left = left.child(
        Node::new()
            .style(TypedStyle::new().text_color(p.text).font_size(11.0))
            .child(Text(text)),
    );

    Node::new()
        .style(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(8.0)
                .padding_xy(6.0, 4.0)
                .border_radius(4.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.bg_elevated),
        )
        .child(left)
        .child(
            Node::new()
                .style(TypedStyle::new().text_color(p.text_muted).font_size(10.0))
                .child(Text(entry.detail)),
        )
        .into_any_view()
}
