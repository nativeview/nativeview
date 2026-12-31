//! Collapsed vertical spine button and overflow counter spine for [`super::SlidingPanes`].

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
#[cfg(feature = "linking")]
use nativeview_linking::{Link as LinkTable, LinkRel, LinkTarget};
use nativeview_reactive::{Callback, ReadSignal, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{
    AriaRole, CursorKind, Overflow, TextOverflow, UserSelect, WhiteSpace,
};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptTextProp, Prop, Show, Text,
};
#[cfg(feature = "linking")]
use nativeview_view::table_effect;

use crate::components::interactive::{InteractionProps, hover_bg};
use crate::theme::use_theme;

use super::layout::SpineAccent;

/// Data carried by one collapsed vertical spine slot.
#[derive(Clone, PartialEq)]
pub struct SpineDescriptor {
    /// Stable pane identifier.
    pub id: Cow<'static, str>,
    /// Original index inside the parent [`super::SlidingPanes`] `panes` list.
    pub index: usize,
    /// Pane title displayed vertically along the spine and spoken by screen readers.
    pub title: Cow<'static, str>,
    /// Optional short kicker displayed at the top of the spine.
    pub kicker: Option<Cow<'static, str>>,
    /// Optional accessible status text paired with `accent.status_color`.
    pub status_label: Option<Cow<'static, str>>,
    /// Optional destination URL attached via `nv.link` so collapsed spines render as real
    /// `<a href>` links in zero-JS SSR while activating in-place when hydrated.
    pub href: Option<Cow<'static, str>>,
    /// Visual accent strip and status indicator dot.
    pub accent: SpineAccent,
    /// Whether this spine sits on the leading (inline-start) or trailing (inline-end) edge.
    pub trailing: bool,
}

/// Accessible label describing a collapsed spine (`"<title>"` or `"<title>, <status>"`).
#[must_use]
pub fn spine_accessible_label(title: &str, status_label: Option<&str>) -> String {
    match status_label.map(str::trim).filter(|s| !s.is_empty()) {
        Some(status) => format!("{title}, {status}"),
        None => title.to_owned(),
    }
}

/// Builds a clickable, keyboard-focusable vertical spine for one collapsed pane.
pub fn build_spine_view(
    item: ReadSignal<SpineDescriptor>,
    spine_width_px: impl Fn() -> f32 + Copy + 'static,
    is_rtl: impl Fn() -> bool + Copy + 'static,
    base_id: String,
    on_select: Callback<usize>,
) -> AnyView {
    let tid = move || {
        item.with(|d| Some(Cow::Owned(format!("{base_id}-spine-{}", d.id))))
    };
    let aria_label = OptTextProp::Derived(Box::new(move || {
        item.with(|d| Some(Cow::Owned(spine_accessible_label(&d.title, d.status_label.as_deref()))))
    }));

    let has_edge = move || item.with(|d| d.accent.edge_color.is_some());
    let has_kicker = move || {
        item.with(|d| {
            d.kicker
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty())
        })
    };
    let has_status = move || item.with(|d| d.accent.status_color.is_some());

    let edge_bar = Show::new(has_edge, move || {
        Node::new()
            .data_slot("sliding-pane-spine-accent")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let mut s = TypedStyle::new()
                    .position_absolute()
                    .inset_top_px(0.0)
                    .inset_left_px(0.0)
                    .inset_right_px(0.0)
                    .height_px(4.0);
                if let Some(color) = item.with(|d| d.accent.edge_color) {
                    s = s.bg(color);
                }
                s
            })
    });

    let kicker_view = Show::new(has_kicker, move || {
        Node::new()
            .data_slot("sliding-pane-spine-kicker")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .padding_top(theme.spacing.sm)
                    .padding_left(2.0)
                    .padding_right(2.0)
                    .max_width_pct(100.0)
                    .overflow(Overflow::Hidden)
                    .white_space(WhiteSpace::NoWrap)
                    .text_overflow(TextOverflow::Ellipsis)
                    .font_size(theme.typography.label.size)
                    .font_weight(600)
                    .color(theme.text.tertiary)
            })
            .child(Text(move || {
                item.with(|d| d.kicker.clone().unwrap_or_default())
            }))
    });

    let rotated_title = Node::new()
        .data_slot("sliding-pane-spine-title-wrap")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            TypedStyle::col()
                .flex_grow(1.0)
                .min_height_px(0.0)
                .width_pct(100.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .overflow(Overflow::Hidden)
        })
        .child(
            Node::new()
                .data_slot("sliding-pane-spine-title")
                .style(move || {
                    let theme = use_theme();
                    let deg = if is_rtl() { 90.0 } else { -90.0 };
                    TypedStyle::new()
                        .white_space(WhiteSpace::NoWrap)
                        .font_size(theme.typography.body.size)
                        .font_weight(500)
                        .color(theme.text.primary)
                        .transform(Transform2D::rotate(deg))
                })
                .child(Text(move || item.with(|d| d.title.clone()))),
        );

    let status_dot = Show::new(has_status, move || {
        Node::new()
            .data_slot("sliding-pane-spine-status")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                let mut s = TypedStyle::new()
                    .width_px(7.0)
                    .height_px(7.0)
                    .radius(4.0)
                    .margin_bottom(theme.spacing.sm)
                    .flex_shrink(0.0);
                if let Some(color) = item.with(|d| d.accent.status_color) {
                    s = s.bg(color);
                }
                s
            })
    });

    let mut mods = ModifierList::new();
    mods.push(InteractionProps::new().focusable(true).tab_index(0i16));
    #[cfg(feature = "linking")]
    {
        let href_prop = Prop::Derived(Box::new(move || {
            item.with(|d| d.href.clone().filter(|s| !s.trim().is_empty()))
        }));
        mods.push(table_effect(
            href_prop,
            |tx, node, href: &Option<Cow<'static, str>>| {
                if let Some(url) = href.as_deref() {
                tx.edit::<LinkTable>(node)
                    .href(url)
                    .target(LinkTarget::Default)
                    .rel(LinkRel::EMPTY);
            } else if tx.store().has::<LinkTable>(node) {
                tx.detach::<LinkTable>(node);
            }
        }));
    }

    let role_prop = move || {
        let has_href = item.with(|d| d.href.as_deref().is_some_and(|s| !s.trim().is_empty()));
        if cfg!(feature = "linking") && has_href {
            AriaRole::Link
        } else {
            AriaRole::Button
        }
    };

    AnyView::new(
        Node::new()
            .test_id(OptTextProp::Derived(Box::new(tid)))
            .data_slot("sliding-pane-spine")
            .aria(AriaProps::new().role(role_prop).label(aria_label))
            .with(mods)
            .style(move || {
                let theme = use_theme();
                let w = spine_width_px();
                let trailing = item.with(|d| d.trailing);
                let rtl = is_rtl();
                let border_on_right = trailing == rtl;
                let base_bg = theme.surface.sunken;
                let hover = hover_bg(&theme, base_bg);
                let focus_color = theme.border.focus;
                let mut s = TypedStyle::col()
                    .position_relative()
                    .width_px(w)
                    .min_width_px(w)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::SpaceBetween)
                    .overflow(Overflow::Hidden)
                    .user_select(UserSelect::None)
                    .cursor(CursorKind::Pointer)
                    .bg(base_bg)
                    .on_hover_with(|p| p.bg(hover))
                    .on_focus_visible_with(|p| {
                        p.outline(2.0, focus_color).outline_offset(-2.0)
                    });
                if border_on_right {
                    s = s
                        .border_right_width(1.0)
                        .border_right_color(theme.border.subtle);
                } else {
                    s = s
                        .border_left_width(1.0)
                        .border_left_color(theme.border.subtle);
                }
                s
            })
            .on_press(move |cx| {
                cx.prevent_default();
                cx.stop_propagation();
                let idx = untrack(|| item.with(|d| d.index));
                let _ = on_select.try_call(idx);
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                    return;
                }
                if matches!(ev.key(), "Enter" | " ") {
                    cx.prevent_default();
                    cx.stop_propagation();
                    let idx = untrack(|| item.with(|d| d.index));
                    let _ = on_select.try_call(idx);
                }
            })
            .child(edge_bar)
            .child(kicker_view)
            .child(rotated_title)
            .child(status_dot),
    )
}

/// Builds an overflow counter spine (`+N`) folding earlier or later panes past `max_spines`.
pub fn build_overflow_spine_view(
    count: impl Fn() -> usize + Copy + 'static,
    spine_width_px: impl Fn() -> f32 + Copy + 'static,
    is_rtl: impl Fn() -> bool + Copy + 'static,
    trailing: bool,
    test_id: String,
    on_press: Callback<usize>,
) -> AnyView {
    let visible = move || count() > 0;
    AnyView::new(Show::new(visible, move || {
        let tid = test_id.clone();
        let label = OptTextProp::Derived(Box::new(move || {
            let n = count();
            let dir = if trailing { "later" } else { "earlier" };
            let noun = if n == 1 { "pane" } else { "panes" };
            Some(Cow::Owned(format!("Show {n} {dir} {noun}")))
        }));
        Node::new()
            .test_id(tid)
            .data_slot("sliding-pane-overflow")
            .aria(AriaProps::new().role(AriaRole::Button).label(label))
            .with(InteractionProps::new().focusable(true).tab_index(0i16))
            .style(move || {
                let theme = use_theme();
                let w = spine_width_px();
                let rtl = is_rtl();
                let border_on_right = trailing == rtl;
                let base_bg = theme.surface.sunken;
                let hover = hover_bg(&theme, base_bg);
                let focus_color = theme.border.focus;
                let mut s = TypedStyle::col()
                    .width_px(w)
                    .min_width_px(w)
                    .height_pct(100.0)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .user_select(UserSelect::None)
                    .cursor(CursorKind::Pointer)
                    .bg(base_bg)
                    .on_hover_with(|p| p.bg(hover))
                    .on_focus_visible_with(|p| {
                        p.outline(2.0, focus_color).outline_offset(-2.0)
                    });
                if border_on_right {
                    s = s
                        .border_right_width(1.0)
                        .border_right_color(theme.border.subtle);
                } else {
                    s = s
                        .border_left_width(1.0)
                        .border_left_color(theme.border.subtle);
                }
                s
            })
            .on_press(move |cx| {
                cx.stop_propagation();
                let _ = on_press.try_call(untrack(count));
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                let ev = cx.event();
                if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                    return;
                }
                if matches!(ev.key(), "Enter" | " ") {
                    cx.prevent_default();
                    cx.stop_propagation();
                    let _ = on_press.try_call(untrack(count));
                }
            })
            .child(
                Node::new()
                    .aria(AriaProps::new().hidden(true))
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.label.size)
                            .font_weight(600)
                            .color(theme.text.secondary)
                    })
                    .child(Text(move || Cow::Owned(format!("+{}", count())))),
            )
    }))
}
