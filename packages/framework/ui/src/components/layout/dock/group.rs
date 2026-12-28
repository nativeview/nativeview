//! Tabbed panel-group view builder for [`super::DockLayout`].

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaOrientation, AriaRole, AriaTriState, CursorKind, Overflow};
use nativeview_view::{AnyView, AriaProps, Match, Node, Text};

use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::theme::use_theme;

use super::state::{DockAction, DockGroupId, DockPanel};
use super::view::DockRenderCtx;

pub(super) fn render_group<K: Clone + Eq + 'static>(
    ctx: DockRenderCtx<K>,
    base_id: &str,
    group_id: DockGroupId,
    panels: Vec<DockPanel<K>>,
) -> AnyView {
    let group_dom_id = format!("{base_id}-group-{}", group_id.0);
    let tablist_dom_id = format!("{base_id}-tablist-{}", group_id.0);
    let tablist_label = format!("Dock group {} panels", group_id.0);
    let tabpanel_dom_id = format!("{base_id}-panel-{}", group_id.0);
    let max_btn_dom_id = format!("{base_id}-maximize-{}", group_id.0);
    let panel_count = panels.len();

    let active_idx_memo = Memo::new(move || {
        let _ = ctx.dock.tab_rev_signal().get();
        ctx.dock.active_tab_index(group_id)
    });

    let is_group_maximized = Memo::new(move || {
        let _ = ctx.dock.maximize_rev_signal().get();
        ctx.dock.maximized_group() == Some(group_id)
    });

    let active_tab_id_prefix = format!("{base_id}-tab-{}-", group_id.0);
    let active_tab_id_for_panel = active_tab_id_prefix.clone();

    let mut tab_nodes: Vec<AnyView> = Vec::with_capacity(panel_count);
    for (idx, panel) in panels.iter().enumerate() {
        let tab_dom_id = format!("{active_tab_id_prefix}{idx}");
        let close_dom_id = format!("{base_id}-close-{}-{idx}", group_id.0);
        let panel_id = panel.id.clone();
        let panel_id_for_key_close = panel.id.clone();
        let panel_id_for_close = panel.id.clone();
        let panel_title = panel.title.clone();
        let close_label = format!("Close {}", panel.title);
        let closable = panel.closable;
        let controls_panel_id = tabpanel_dom_id.clone();

        let is_active = Memo::new(move || active_idx_memo.get() == idx);

        let tab_btn = Node::new()
            .debug_id(tab_dom_id.clone())
            .test_id(tab_dom_id)
            .aria(
                AriaProps::new()
                    .role(AriaRole::Tab)
                    .selected(move || {
                        Some(if is_active.get() {
                            AriaTriState::True
                        } else {
                            AriaTriState::False
                        })
                    })
                    .controls(controls_panel_id),
            )
            .with(
                InteractionProps::new()
                    .focusable(true)
                    .tab_index(move || if is_active.get() { 0i16 } else { -1i16 }),
            )
            .style(move || {
                let theme = use_theme();
                let active = is_active.get();
                let bg = if active {
                    theme.surface.base
                } else {
                    theme.surface.subtle
                };
                with_pressable_states(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .padding_xy(theme.spacing.sm, theme.spacing.xs)
                        .background(bg)
                        .cursor(CursorKind::Pointer)
                        .font_size(theme.typography.label.size)
                        .color(if active {
                            theme.text.primary
                        } else {
                            theme.text.secondary
                        }),
                    &theme,
                    bg,
                    false,
                )
            })
            .on_press(move |_| {
                if ctx.dock.select_tab(group_id, idx) {
                    ctx.emit(DockAction::Activated {
                        group: group_id,
                        panel: panel_id.clone(),
                    });
                }
            })
            .on_key(InteractionEvent::KeyDown, move |ev_cx| {
                let ev = ev_cx.event();
                if ev.is_composing() || ev.meta() || ev.alt() {
                    return;
                }
                let key = ev.key();
                if closable
                    && ((key == "Delete" && !ev.ctrl())
                        || ((key == "w" || key == "W") && ev.ctrl()))
                {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    if ctx.dock.close_panel(&panel_id_for_key_close) {
                        ctx.emit(DockAction::Closed {
                            panel: panel_id_for_key_close.clone(),
                        });
                    }
                    return;
                }
                if ev.ctrl() {
                    return;
                }
                let cur = ctx.dock.active_tab_index(group_id);
                let next_idx = match key {
                    "ArrowRight" if panel_count > 1 => Some((cur + 1) % panel_count),
                    "ArrowLeft" if panel_count > 1 => Some((cur + panel_count - 1) % panel_count),
                    "Home" => Some(0),
                    "End" if panel_count > 0 => Some(panel_count - 1),
                    _ => None,
                };
                if let Some(target_idx) = next_idx {
                    ev_cx.prevent_default();
                    ev_cx.stop_propagation();
                    if ctx.dock.select_tab(group_id, target_idx)
                        && let Some(pid) = ctx.dock.active_panel(group_id)
                    {
                        ctx.emit(DockAction::Activated {
                            group: group_id,
                            panel: pid,
                        });
                    }
                }
            })
            .child(Text(panel_title));

        let mut tab_item = Node::new()
            .aria(AriaProps::new().role(AriaRole::Presentation))
            .style(move || {
                let theme = use_theme();
                let bg = if is_active.get() {
                    theme.surface.base
                } else {
                    theme.surface.subtle
                };
                TypedStyle::new()
                    .flex_row()
                    .align_items(FlexAlign::Center)
                    .gap(2.0)
                    .background(bg)
            })
            .child(tab_btn);

        if closable {
            let close_btn = Node::new()
                .debug_id(close_dom_id.clone())
                .test_id(close_dom_id)
                .aria(AriaProps::new().role(AriaRole::Button).label(close_label))
                .with(InteractionProps::new().focusable(true).tab_index(-1i16))
                .style(move || {
                    let theme = use_theme();
                    with_pressable_states(
                        TypedStyle::new()
                            .padding_xy(4.0, 2.0)
                            .border_radius(theme.radius.sm)
                            .cursor(CursorKind::Pointer)
                            .font_size(theme.typography.caption.size)
                            .color(theme.text.tertiary),
                        &theme,
                        theme.surface.subtle,
                        false,
                    )
                })
                .on_press(move |ev_cx| {
                    ev_cx.stop_propagation();
                    if ctx.dock.close_panel(&panel_id_for_close) {
                        ctx.emit(DockAction::Closed {
                            panel: panel_id_for_close.clone(),
                        });
                    }
                })
                .child(Text("×"));
            tab_item = tab_item.child(close_btn);
        }
        tab_nodes.push(AnyView::new(tab_item));
    }

    let maximize_btn = Node::new()
        .debug_id(max_btn_dom_id.clone())
        .test_id(max_btn_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(move || {
                    Some(if is_group_maximized.get() {
                        "Restore dock group"
                    } else {
                        "Maximize dock group"
                    })
                })
                .pressed(move || {
                    Some(if is_group_maximized.get() {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            with_pressable_states(
                TypedStyle::new()
                    .padding_xy(theme.spacing.xs, 2.0)
                    .border_radius(theme.radius.sm)
                    .cursor(CursorKind::Pointer)
                    .font_size(theme.typography.caption.size)
                    .color(theme.text.tertiary),
                &theme,
                theme.surface.subtle,
                false,
            )
        })
        .on_press(move |_| {
            if ctx.dock.toggle_maximize(group_id) {
                ctx.emit(DockAction::Maximized {
                    group: ctx.dock.maximized_group(),
                });
            }
        })
        .child(Match::new(is_group_maximized, |&maximized| {
            if maximized {
                AnyView::new(Text("Restore"))
            } else {
                AnyView::new(Text("Maximize"))
            }
        }));

    let mut tablist = Node::new()
        .debug_id(tablist_dom_id.clone())
        .test_id(tablist_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabList)
                .label(tablist_label)
                .orientation(AriaOrientation::Horizontal),
        )
        .with(InteractionProps::new().roving_focus_group(true))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .gap(2.0)
                .flex_grow(1.0)
                .min_width_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.subtle)
        });
    for tab in tab_nodes {
        tablist = tablist.child(tab);
    }

    let header = Node::new()
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .width_pct(100.0)
                .flex_shrink(0.0)
                .padding_xy(theme.spacing.xs, 0.0)
                .background(theme.surface.subtle)
                .border_width(1.0)
                .border_color(theme.border.subtle)
        })
        .child(tablist)
        .child(maximize_btn);

    let panels_for_body = panels;
    let active_panel_memo = Memo::new(move || {
        let idx = active_idx_memo.get();
        panels_for_body.get(idx).map(|p| p.id.clone())
    });

    let body = Node::new()
        .debug_id(tabpanel_dom_id.clone())
        .test_id(tabpanel_dom_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::TabPanel)
                .labelled_by(move || {
                    Some(format!(
                        "{active_tab_id_for_panel}{}",
                        active_idx_memo.get()
                    ))
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_col()
                .flex_grow(1.0)
                .width_pct(100.0)
                .min_width_px(0.0)
                .min_height_px(0.0)
                .overflow_mode(Overflow::Hidden)
                .background(theme.surface.base)
        })
        .child(Match::new(
            active_panel_memo,
            move |maybe_id| match maybe_id {
                Some(pid) => ctx.render_panel.render(pid.clone()),
                None => AnyView::empty(),
            },
        ));

    AnyView::new(
        Node::new()
            .debug_id(group_dom_id.clone())
            .test_id(group_dom_id)
            .style(move || {
                TypedStyle::new()
                    .flex_col()
                    .width_pct(100.0)
                    .height_pct(100.0)
                    .min_width_px(0.0)
                    .min_height_px(0.0)
                    .overflow_mode(Overflow::Hidden)
                    .background(use_theme().surface.base)
            })
            .child(header)
            .child(body),
    )
}
