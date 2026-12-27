//! Individual revision stop tile and status token mapping for [`super::VersionTimeline`].

use nativeview_abi::{ColorRgba, FlexAlign, FlexDirection, InteractionEvent};
use nativeview_reactive::{untrack, CopyProp, Memo, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaCurrent, AriaRole, AriaTriState, BorderStyle};
use nativeview_tables::LayoutDirection;
use nativeview_view::{AriaProps, ModifierList, Node, Show, Text, View};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::components::roles::{accent_indicator, ControlColors};
use crate::components::version_timeline::handle::VersionTimelineHandle;
use crate::components::version_timeline::state::{
    RevisionStatus, RevisionStop, VersionTimelineAction, VersionTimelineMode,
};
use crate::parts::{is_activation_key, use_is_rtl};
use crate::theme::{use_theme, FontStack, Theme};

/// Renders one interactive, accessible revision stop tab node for [`super::VersionTimeline`],
/// deriving status styling and optional `nv.link` (`href`) reactively from `entry_sig`.
pub fn render_stop_node(
    tl: VersionTimelineHandle,
    entry_sig: ReadSignal<(usize, RevisionStop)>,
    direction: CopyProp<Option<LayoutDirection>>,
    dispatch: impl Fn(VersionTimelineAction) + Copy + 'static,
    notify_after: impl Fn(Option<usize>, Option<(usize, usize)>, VersionTimelineMode) + Copy + 'static,
) -> impl View {
    let idx = untrack(|| entry_sig.with(|(i, _)| *i));

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct StopVisualKey {
        status: RevisionStatus,
        selected: bool,
        compare_base: bool,
        in_span: bool,
        compare_mode: bool,
    }
    let visual_key = Memo::new(move || StopVisualKey {
        status: entry_sig.with(|(_, st)| st.status),
        selected: tl.selected_index() == Some(idx),
        compare_base: tl.compare_index() == Some(idx),
        in_span: tl.with_state(|s| s.is_in_compare_span(idx)),
        compare_mode: tl.mode() == VersionTimelineMode::Compare,
    });

    // Reactively attach, replace, or detach `nv.link` whenever `stop.href` changes on the same key.
    let href_mod = {
        #[cfg(feature = "linking")]
        {
            use nativeview_linking::{Link as LinkTable, LinkRel, LinkTarget, LinkValue};
            use nativeview_view::table_effect;
            ModifierList::new().with(table_effect(
                move || {
                    entry_sig.with(|(_, st)| {
                        st.href
                            .as_deref()
                            .filter(|u| !u.is_empty())
                            .map(str::to_owned)
                    })
                },
                |tx, node, href: &Option<String>| {
                    if let Some(url) = href {
                        LinkValue {
                            href: url.clone(),
                            target: LinkTarget::Default,
                            rel: LinkRel::EMPTY,
                        }
                        .write(tx, node);
                    } else if tx.store().has::<LinkTable>(node) {
                        tx.detach::<LinkTable>(node);
                    }
                },
            ))
        }
        #[cfg(not(feature = "linking"))]
        {
            ModifierList::new()
        }
    };

    // Push-Pull Memo + last-written Copy tuple guard: unchanged stops allocate 0 bytes and skip
    // rebuilding `HtmlDataAttrs` when selection moves elsewhere on the timeline.
    let data_mod = {
        #[cfg(feature = "web-html")]
        {
            use std::cell::Cell;
            use nativeview_view::table_effect;
            use nativeview_web_html::{DataAttrList, HtmlDataAttrs};
            let data_key = Memo::new(move || {
                let vk = visual_key.with(|v| *v);
                let role_tag = if vk.selected {
                    "target"
                } else if vk.compare_base {
                    "baseline"
                } else {
                    "idle"
                };
                (vk.status, role_tag)
            });
            let last_key: Cell<Option<(RevisionStatus, &'static str)>> = Cell::new(None);
            ModifierList::new().with(table_effect(
                move || data_key.with(|k| *k),
                move |tx, node, next: &(RevisionStatus, &'static str)| {
                    if last_key.get() == Some(*next) {
                        return;
                    }
                    last_key.set(Some(*next));
                    let (status, role_tag) = *next;
                    let list = DataAttrList::from_pairs(vec![
                        ("status".to_owned(), status.as_str().to_owned()),
                        ("selection".to_owned(), role_tag.to_owned()),
                    ]);
                    tx.edit::<HtmlDataAttrs>(node).entries(Some(&list));
                },
            ))
        }
        #[cfg(not(feature = "web-html"))]
        {
            ModifierList::new()
        }
    };

    let activate = move |shift_held: bool| {
        if shift_held && untrack(|| tl.with_state(|s| s.can_compare())) {
            let prev_sel = untrack(|| tl.selected_index());
            let prev_pair = untrack(|| tl.ordered_compare_pair());
            let prev_mode = untrack(|| tl.mode());
            if tl.select_compare(idx) {
                notify_after(prev_sel, prev_pair, prev_mode);
            }
        } else {
            dispatch(VersionTimelineAction::Select(idx));
        }
    };

    let indicator_bar = Node::new()
        .data_slot("version-timeline-indicator")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let t = use_theme();
            let vk = visual_key.with(|v| *v);
            let color = stop_indicator_color(&t, vk.status, vk.selected, vk.compare_base);
            TypedStyle::new()
                .width_pct(100.0)
                .height_px(3.0)
                .radius(t.radius.full)
                .bg(color)
        });

    let role_pill = Show::new(
        move || visual_key.with(|v| v.compare_mode && (v.selected || v.compare_base)),
        move || {
            Node::new()
                .test_id(format!("version-timeline-role-{idx}"))
                .data_slot("version-timeline-role-pill")
                .style(move || {
                    let t = use_theme();
                    let is_base = visual_key.with(|v| v.compare_base);
                    let tone = if is_base {
                        t.status.info
                    } else {
                        t.status.accent
                    };
                    let colors = ControlColors::solid(&t, tone);
                    TypedStyle::new()
                        .padding_xy(5.0, 1.0)
                        .radius(t.radius.full)
                        .bg(colors.bg)
                        .border(colors.border_width, colors.border)
                        .color(colors.fg)
                        .font_size(t.typography.caption.size)
                        .font_weight(600)
                })
                .child(Text(move || {
                    if visual_key.with(|v| v.compare_base) {
                        "Base"
                    } else {
                        "Target"
                    }
                }))
        },
    );

    let custom_badge = Show::new(
        move || entry_sig.with(|(_, st)| st.badge.as_deref().is_some_and(|b| !b.is_empty())),
        move || {
            Node::new()
                .data_slot("version-timeline-badge")
                .style(move || {
                    let t = use_theme();
                    let status = entry_sig.with(|(_, st)| st.status);
                    let (bg, fg, border) = status_badge_colors(&t, status);
                    TypedStyle::new()
                        .padding_xy(6.0, 1.0)
                        .radius(t.radius.full)
                        .bg(bg)
                        .border(1.0, border)
                        .color(fg)
                        .font_size(t.typography.caption.size)
                        .font_weight(500)
                })
                .child(Text(move || {
                    entry_sig.with(|(_, st)| st.badge.clone().unwrap_or_default())
                }))
        },
    );

    let date_caption = Text(move || {
        entry_sig.with(|(_, st)| {
            if st.date_iso.is_empty() {
                "Date unknown".to_owned()
            } else if let Some(end) = st.end_date_iso.as_deref().filter(|e| !e.is_empty()) {
                format!("{} – {}", st.date_iso, end)
            } else {
                st.date_iso.clone()
            }
        })
    })
    .data_slot("version-timeline-date")
    .style(move || {
        let t = use_theme();
        TypedStyle::new()
            .color(t.text.tertiary)
            .font_family(FontStack::Mono.css())
            .font_size(t.typography.caption.size)
    });

    Node::new()
        .test_id(format!("version-timeline-stop-{idx}"))
        .data_slot("version-timeline-stop")
        .with(href_mod)
        .with(data_mod)
        .aria(
            AriaProps::new()
                .role(AriaRole::Tab)
                .label(move || {
                    entry_sig.with(|(_, st)| {
                        let date_part = if st.date_iso.is_empty() {
                            "unknown date"
                        } else {
                            st.date_iso.as_str()
                        };
                        format!("{}, {}, {}", st.label, date_part, st.status.label())
                    })
                })
                .selected(move || {
                    let selected = visual_key.with(|v| v.selected || v.compare_base);
                    Some(if selected {
                        AriaTriState::True
                    } else {
                        AriaTriState::False
                    })
                })
                .current(move || visual_key.with(|v| v.selected).then_some(AriaCurrent::Date)),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(move || {
                    Some(if visual_key.with(|v| v.selected) {
                        0i16
                    } else {
                        -1i16
                    })
                }),
        )
        .on_press(move |cx| activate(cx.event().shift()))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            if is_activation_key(ev) {
                let shift = ev.shift();
                cx.stop_propagation();
                activate(shift);
                return;
            }
            let rtl = untrack(|| use_is_rtl(direction.get()));
            let prev_sel = untrack(|| tl.selected_index());
            let prev_pair = untrack(|| tl.ordered_compare_pair());
            let prev_mode = untrack(|| tl.mode());
            if tl.handle_key(ev.key(), rtl).is_some() {
                cx.stop_propagation();
                notify_after(prev_sel, prev_pair, prev_mode);
            }
        })
        .style(move || {
            let t = use_theme();
            let vk = visual_key.with(|v| *v);
            let (bg, fg, border, border_style) =
                stop_surface_tokens(&t, vk.status, vk.selected, vk.compare_base, vk.in_span);
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .align_items(FlexAlign::FlexStart)
                .gap(t.spacing.xs)
                .min_width_px(132.0)
                .flex_shrink(0.0)
                .padding_xy(t.spacing.sm, t.spacing.xs)
                .radius(t.radius.md)
                .bg(bg)
                .border(1.0, border)
                .border_style(border_style)
                .color(fg);
            with_pressable_states(base, &t, bg, false)
        })
        .child(indicator_bar)
        .child(
            Node::new()
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                        .width_pct(100.0)
                })
                .child(
                    Text(move || entry_sig.with(|(_, st)| st.label.clone())).style(move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .font_size(t.typography.ui.size)
                            .font_weight(if visual_key.with(|v| v.selected) {
                                600
                            } else {
                                500
                            })
                    }),
                )
                .child(role_pill)
                .child(custom_badge),
        )
        .child(date_caption)
}

fn stop_indicator_color(
    t: &Theme,
    status: RevisionStatus,
    selected: bool,
    compare_base: bool,
) -> ColorRgba {
    if selected {
        accent_indicator(t)
    } else if compare_base {
        t.status.info.text
    } else {
        match status {
            RevisionStatus::Active => t.status.success.text,
            RevisionStatus::Historical => t.border.strong,
            RevisionStatus::Upcoming => t.status.info.border,
            RevisionStatus::Unknown => t.border.subtle,
        }
    }
}

fn status_badge_colors(t: &Theme, status: RevisionStatus) -> (ColorRgba, ColorRgba, ColorRgba) {
    match status {
        RevisionStatus::Active => (
            t.status.success.subtle,
            t.status.success.text,
            t.status.success.border,
        ),
        RevisionStatus::Historical => (t.surface.subtle, t.text.secondary, t.border.default),
        RevisionStatus::Upcoming => (
            t.status.info.subtle,
            t.status.info.text,
            t.status.info.border,
        ),
        RevisionStatus::Unknown => (t.surface.sunken, t.text.tertiary, t.border.subtle),
    }
}

fn stop_surface_tokens(
    t: &Theme,
    status: RevisionStatus,
    selected: bool,
    compare_base: bool,
    in_span: bool,
) -> (ColorRgba, ColorRgba, ColorRgba, BorderStyle) {
    let border_style = match status {
        RevisionStatus::Upcoming => BorderStyle::Dashed,
        RevisionStatus::Unknown => BorderStyle::Dotted,
        RevisionStatus::Historical | RevisionStatus::Active => BorderStyle::Solid,
    };
    if selected {
        return (
            t.status.accent.subtle,
            t.status.accent.text,
            t.status.accent.border,
            border_style,
        );
    }
    if compare_base {
        return (
            t.status.info.subtle,
            t.status.info.text,
            t.status.info.border,
            border_style,
        );
    }
    if in_span {
        return (
            t.state.selected,
            t.text.primary,
            t.status.accent.border,
            border_style,
        );
    }
    match status {
        RevisionStatus::Active => (
            t.surface.raised,
            t.text.primary,
            t.border.default,
            BorderStyle::Solid,
        ),
        RevisionStatus::Historical => (
            t.surface.base,
            t.text.secondary,
            t.border.default,
            BorderStyle::Solid,
        ),
        RevisionStatus::Upcoming => (
            t.surface.subtle,
            t.text.secondary,
            t.border.default,
            BorderStyle::Dashed,
        ),
        RevisionStatus::Unknown => (
            t.surface.sunken,
            t.text.tertiary,
            t.border.subtle,
            BorderStyle::Dotted,
        ),
    }
}
