//! Collapsible facet group and checkbox/radio option row rendering for [`super::FacetRail`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_reactive::{Callback, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, CursorKind};
use nativeview_view::{AriaProps, For, ModifierList, Node, Show, Text, View};

use crate::components::interactive::{InteractionProps, with_pressable_states};
use crate::components::pagination::facet_state::{FacetGroup, FacetOption, FacetRailHandle};
use crate::components::roles::{checkbox_colors, radio_colors};
use crate::parts::is_activation_key;
use crate::theme::{FontStack, use_theme};

/// Renders one collapsible facet group with checkbox/radio options for [`super::FacetRail`].
pub fn render_facet_group(
    rail: FacetRailHandle,
    group_sig: ReadSignal<FacetGroup>,
    facet_href: Option<Callback<(String, String, bool), String>>,
    toggle_opt: impl Fn(String, String) + Copy + 'static,
    clear_group: impl Fn(String) + Copy + 'static,
) -> impl View {
    let group_snap = group_sig.get();
    let gid = group_snap.id.clone();
    let multi_select = group_snap.multi_select;
    let body_id = format!("facet-group-body-{gid}");

    let gid_exp = gid.clone();
    let gid_chev = gid.clone();
    let gid_toggle = gid.clone();
    let gid_toggle_key = gid.clone();
    let gid_clear_show = gid.clone();
    let gid_clear_press = gid.clone();
    let gid_clear_key = gid.clone();
    let gid_body_show = gid.clone();
    let gid_opts = gid.clone();
    let gid_empty = gid.clone();

    let clear_group_btn = Show::new(
        move || rail.with_state(|s| s.group_active_count(&gid_clear_show) > 0),
        move || {
            let gp = gid_clear_press.clone();
            let gk = gid_clear_key.clone();
            let tid = format!("facet-group-clear-{gp}");
            Node::new()
                .test_id(tid)
                .aria(AriaProps::new().role(AriaRole::Button).label("Clear group"))
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |cx| {
                    cx.stop_propagation();
                    clear_group(gp.clone());
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        clear_group(gk.clone());
                    }
                })
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding_xy(6.0, 1.0)
                        .radius(t.radius.sm)
                        .color(t.text.link)
                        .font_size(t.typography.caption.size)
                        .font_weight(500)
                        .cursor(CursorKind::Pointer)
                        .on_focus_visible_with(|p| {
                            p.outline(2.0, t.border.focus).outline_offset(2.0)
                        })
                })
                .child(Text("Clear"))
        },
    );

    let header = Node::new()
        .test_id(format!("facet-group-header-{gid}"))
        .data_slot("facet-group-header")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.xs)
                .width_pct(100.0)
        })
        .child(
            Node::new()
                .test_id(format!("facet-group-toggle-{gid}"))
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .controls(body_id.clone())
                        .expanded(move || {
                            Some(if rail.with_state(|s| s.is_group_collapsed(&gid_exp)) {
                                AriaTriState::False
                            } else {
                                AriaTriState::True
                            })
                        }),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| {
                    let _ = rail.toggle_group_collapsed(&gid_toggle);
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        let _ = rail.toggle_group_collapsed(&gid_toggle_key);
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let base = TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                        .flex_grow(1.0)
                        .padding_xy(4.0, 4.0)
                        .radius(t.radius.sm)
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .font_weight(600);
                    with_pressable_states(base, &t, ColorRgba::TRANSPARENT, false)
                })
                .child(Text(move || {
                    if rail.with_state(|s| s.is_group_collapsed(&gid_chev)) {
                        "▸"
                    } else {
                        "▾"
                    }
                }))
                .child(Text(move || group_sig.get().label)),
        )
        .child(clear_group_btn);

    let body = Show::new(
        move || !rail.with_state(|s| s.is_group_collapsed(&gid_body_show)),
        move || {
            let g_for_list = gid_opts.clone();
            let g_for_item = gid_opts.clone();
            let g_for_empty = gid_empty.clone();
            let opt_rows = For::new(
                move || {
                    rail.with_state(|s| {
                        s.visible_options(&g_for_list)
                            .cloned()
                            .collect::<Vec<FacetOption>>()
                    })
                },
                |o: &FacetOption| o.value.clone(),
                move |opt_sig: ReadSignal<FacetOption>| {
                    render_facet_option(
                        rail,
                        g_for_item.clone(),
                        multi_select,
                        opt_sig,
                        facet_href,
                        toggle_opt,
                    )
                },
            );
            let empty_group = Show::new(
                move || rail.with_state(|s| s.visible_options(&g_for_empty).next().is_none()),
                move || {
                    Text("No matching options").style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .padding_xy(t.spacing.xs, 2.0)
                            .color(t.text.tertiary)
                            .font_size(t.typography.caption.size)
                    })
                },
            );
            Node::new()
                .debug_id(body_id.clone())
                .test_id(body_id.clone())
                .data_slot("facet-group-body")
                .aria(AriaProps::new().role(AriaRole::Group))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Column)
                        .gap(2.0)
                        .padding_top(t.spacing.xs)
                })
                .child(empty_group)
                .child(opt_rows)
        },
    );

    Node::new()
        .test_id(format!("facet-group-{gid}"))
        .data_slot("facet-group")
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .padding_bottom(t.spacing.xs)
                .border_bottom_width(1.0)
                .border_bottom_color(t.border.subtle)
        })
        .child(header)
        .child(body)
}

fn render_facet_option(
    rail: FacetRailHandle,
    group_id: String,
    multi_select: bool,
    opt_sig: ReadSignal<FacetOption>,
    facet_href: Option<Callback<(String, String, bool), String>>,
    toggle_opt: impl Fn(String, String) + Copy + 'static,
) -> impl View {
    let opt = opt_sig.get();
    let val = opt.value.clone();
    let resolved_href = opt.href.clone().or_else(|| {
        facet_href.and_then(|cb| {
            cb.try_call((group_id.clone(), val.clone(), opt.selected))
                .filter(|u| !u.is_empty())
        })
    });
    let mods = {
        #[cfg(feature = "linking")]
        {
            if let Some(url) = resolved_href.filter(|u| !u.is_empty()) {
                ModifierList::new().with(crate::components::primitives::link_href_modifier(url))
            } else {
                ModifierList::new()
            }
        }
        #[cfg(not(feature = "linking"))]
        {
            let _ = resolved_href;
            ModifierList::new()
        }
    };

    let gid_chk = group_id.clone();
    let val_chk = val.clone();
    let gid_ind = group_id.clone();
    let val_ind = val.clone();
    let gid_row = group_id.clone();
    let val_row = val.clone();
    let gid_press = group_id.clone();
    let val_press = val.clone();
    let gid_key = group_id.clone();
    let val_key = val.clone();

    let indicator = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let t = use_theme();
            let selected = rail.with_state(|s| s.is_selected(&gid_ind, &val_ind));
            if multi_select {
                let c = checkbox_colors(&t, selected, false);
                TypedStyle::new()
                    .min_width_px(16.0)
                    .min_height_px(16.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .radius(t.radius.sm)
                    .bg(c.bg)
                    .border(c.border_width, c.border)
                    .color(c.fg)
                    .font_size(t.typography.caption.size)
                    .font_weight(700)
            } else {
                let (c, dot) = radio_colors(&t, selected);
                TypedStyle::new()
                    .min_width_px(16.0)
                    .min_height_px(16.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .radius(t.radius.full)
                    .bg(c.bg)
                    .border(c.border_width, c.border)
                    .color(dot)
                    .font_size(t.typography.caption.size)
                    .font_weight(700)
            }
        })
        .child(Text(move || {
            let selected = rail.with_state(|s| s.is_selected(&group_id, &val));
            if !selected {
                ""
            } else if multi_select {
                "✓"
            } else {
                "•"
            }
        }));

    Node::new()
        .test_id(format!("facet-option-{gid_row}-{val_row}"))
        .data_slot("facet-option")
        .with(mods)
        .aria(
            AriaProps::new()
                .role(if multi_select {
                    AriaRole::Checkbox
                } else {
                    AriaRole::Radio
                })
                .checked(move || {
                    let sel = rail.with_state(|s| s.is_selected(&gid_chk, &val_chk));
                    Some(if sel {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                }),
        )
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_press(move |_| toggle_opt(gid_press.clone(), val_press.clone()))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                toggle_opt(gid_key.clone(), val_key.clone());
            }
        })
        .style(move || {
            let t = use_theme();
            let selected = rail.with_state(|s| s.is_selected(&gid_row, &val_row));
            let bg = if selected {
                t.status.accent.subtle
            } else {
                ColorRgba::TRANSPARENT
            };
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
                .width_pct(100.0)
                .padding_xy(t.spacing.xs, 4.0)
                .radius(t.radius.sm)
                .bg(bg)
                .color(if selected {
                    t.status.accent.text
                } else {
                    t.text.primary
                });
            with_pressable_states(base, &t, bg, false)
        })
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                        .flex_grow(1.0)
                        .min_width_px(0.0)
                })
                .child(indicator)
                .child(Text(move || opt_sig.get().label).style(move || {
                    let t = use_theme();
                    TypedStyle::new().font_size(t.typography.ui.size)
                })),
        )
        .child(
            Text(move || format!("{}", opt_sig.get().count))
                .data_slot("facet-option-count")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.tertiary)
                        .font_family(FontStack::Mono.css())
                        .font_size(t.typography.caption.size)
                }),
        )
}
