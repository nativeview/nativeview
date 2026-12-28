//! "Collapse, not Close" [`CollapseCard`] announcement pattern collapsing into a reopenable
//! pill/header instead of looking permanently destroyed.
//!
//! Keeps both the header target (`aria-labelledby`) and body region (`aria-controls`) mounted in
//! the tree (hidden via `Display::None` + `aria-hidden(true)` when collapsed) so:
//! 1. Local child state and reactive scopes inside the body are retained across collapse/re-expand.
//! 2. `aria-controls` and `aria-labelledby` always reference live elements even when
//!    `default_expanded == false`.
//! 3. Keyboard focus transfers cleanly between the collapsed pill and expanded toggle on user
//!    activation and consumes the one-shot focus request once focus lands.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_primitives::craft::{ControlCursorRole, use_cursor_policy};
use nativeview_primitives::{is_activation_key, use_instance_id};
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{AriaRole, AriaTriState, Display};
use nativeview_view::{
    AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp,
    View, component, use_controlled_signal,
};

use crate::components::interactive::InteractionProps;
use crate::theme::use_theme;

/// Reopenable "What's New" / announcement card that collapses into a compact pill rather than
/// looking permanently dismissed, retaining local child state, live `aria-controls` &
/// `aria-labelledby` targets even when initially collapsed, and one-shot keyboard focus handoff.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn CollapseCard(
    /// Card header title.
    title: TextProp,
    /// Optional compact label displayed on the collapsed reopen pill (defaults to `title`).
    #[prop(default)]
    collapsed_label: OptTextProp,
    /// Optional status/unread pill text (e.g. `"What's new"` or `"3 updates"`).
    #[prop(default)]
    badge: OptTextProp,
    /// Label on the collapse control (defaults to `"Collapse"` — never destructive `"Close"`).
    #[prop(default)]
    collapse_action_label: OptTextProp,
    /// Controlled expanded flag.
    #[prop(default)]
    expanded: OptProp<bool>,
    /// Initial expanded state when uncontrolled (default `true`).
    #[prop(default = true)]
    default_expanded: bool,
    /// Callback fired whenever the card collapses or re-expands.
    #[prop(optional, strip_option, into)]
    on_expanded_change: Option<Callback<bool>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Body content rendered while expanded (retained across collapse/re-expand).
    children: ChildrenFn,
) -> impl View {
    let expanded_ctrl = use_controlled_signal(expanded, default_expanded, on_expanded_change);
    let title = title.into_copy();
    let collapsed_label = collapsed_label.into_copy();
    let badge = badge.into_copy();
    let collapse_action_label = collapse_action_label.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();

    let tid_str = untrack(|| test_id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-collapse-card", tid_str.as_deref());
    let header_id = format!("{base_id}-header");
    let body_id = format!("{base_id}-body");

    let focus_target: LocalSignal<Option<bool>> = LocalSignal::new(None);

    let toggle = Callback::new(move |()| {
        let next = !untrack(|| expanded_ctrl.get());
        focus_target.set(Some(next));
        expanded_ctrl.set(next);
    });

    let has_badge = Prop::Derived(Box::new(move || {
        badge.get().is_some_and(|b| !b.trim().is_empty())
    }))
    .into_copy();

    let is_expanded = Prop::Derived(Box::new(move || expanded_ctrl.get())).into_copy();
    let is_collapsed = Prop::Derived(Box::new(move || !expanded_ctrl.get())).into_copy();

    let pill_body_ctrl = body_id.clone();
    let collapsed_pill = Show::new(is_collapsed, move || {
        let pill_text = TextProp::Derived(Box::new(move || {
            collapsed_label.get().unwrap_or_else(|| title.get())
        }));
        let body_ctrl = pill_body_ctrl.clone();
        Node::new()
            .data_slot("collapse-card-pill")
            .with(
                InteractionProps::new()
                    .focusable(true)
                    .tab_index(Some(0))
                    .autofocus(move || focus_target.get() == Some(false)),
            )
            .aria(
                AriaProps::new()
                    .role(AriaRole::Button)
                    .expanded(AriaTriState::False)
                    .controls(body_ctrl),
            )
            .style(move || {
                let theme = use_theme();
                let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                let focus_ring = theme.border.focus;
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .gap(theme.spacing.sm)
                    .padding_xy(12.0, 6.0)
                    .radius(999.0)
                    .bg(theme.surface.raised)
                    .border(1.0, theme.border.default)
                    .color(theme.text.primary)
                    .font_size(theme.typography.label.size)
                    .font_weight(500)
                    .cursor(cursor)
                    .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0))
            })
            .on_focus(move |_| {
                if focus_target.peek() == Some(false) {
                    focus_target.set(None);
                }
            })
            .on_press(move |_| {
                let _ = toggle.try_call(());
            })
            .on_key(InteractionEvent::KeyDown, move |cx| {
                if is_activation_key(cx.event()) {
                    cx.stop_propagation();
                    let _ = toggle.try_call(());
                }
            })
            .child(Show::new(has_badge, move || {
                Text(TextProp::Derived(Box::new(move || {
                    badge.get().unwrap_or(Cow::Borrowed(""))
                })))
                .data_slot("collapse-card-pill-badge")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .padding_xy(6.0, 1.0)
                        .radius(999.0)
                        .bg(theme.status.accent.subtle)
                        .color(theme.status.accent.text)
                        .font_size(theme.typography.caption.size)
                        .font_weight(600)
                })
            }))
            .child(Text(pill_text).data_slot("collapse-card-pill-label"))
            .child(
                Text("▸")
                    .data_slot("collapse-card-pill-chevron")
                    .aria(AriaProps::new().hidden(true)),
            )
    });

    let collapse_lbl = TextProp::Derived(Box::new(move || {
        collapse_action_label
            .get()
            .unwrap_or(Cow::Borrowed("Collapse"))
    }));
    let retained_header = Node::new()
        .debug_id(header_id.clone())
        .data_slot("collapse-card-header")
        .aria(AriaProps::new().hidden(move || !is_expanded.get()))
        .style(move || {
            let theme = use_theme();
            let mut st = TypedStyle::row()
                .align(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(theme.spacing.sm);
            if !is_expanded.get() {
                st = st.display(Display::None).pointer_events_none();
            }
            st
        })
        .child(
            Node::new()
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::row()
                        .align(FlexAlign::Center)
                        .gap(theme.spacing.sm)
                })
                .child(Text(title).data_slot("collapse-card-title").style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .font_weight(600)
                        .color(theme.text.primary)
                }))
                .child(Show::new(has_badge, move || {
                    Text(TextProp::Derived(Box::new(move || {
                        badge.get().unwrap_or(Cow::Borrowed(""))
                    })))
                    .data_slot("collapse-card-badge")
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .padding_xy(6.0, 2.0)
                            .radius(999.0)
                            .bg(theme.status.accent.subtle)
                            .color(theme.status.accent.text)
                            .font_size(theme.typography.caption.size)
                            .font_weight(600)
                    })
                })),
        )
        .child(
            Node::new()
                .data_slot("collapse-card-toggle")
                .with(
                    InteractionProps::new()
                        .disabled(move || !is_expanded.get())
                        .focusable(move || is_expanded.get())
                        .tab_index(move || is_expanded.get().then_some(0i16))
                        .autofocus(move || is_expanded.get() && focus_target.get() == Some(true)),
                )
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .expanded(AriaTriState::True)
                        .controls(body_id.clone()),
                )
                .style(move || {
                    let theme = use_theme();
                    let cursor = use_cursor_policy().resolve(ControlCursorRole::InPlaceControl);
                    let focus_ring = theme.border.focus;
                    TypedStyle::row()
                        .align(FlexAlign::Center)
                        .gap(4.0)
                        .padding_xy(8.0, 4.0)
                        .radius(theme.radius.sm)
                        .bg(theme.surface.subtle)
                        .color(theme.text.secondary)
                        .font_size(theme.typography.caption.size)
                        .font_weight(500)
                        .cursor(cursor)
                        .on_focus_visible_with(|p| p.outline(2.0, focus_ring).outline_offset(2.0))
                })
                .on_focus(move |_| {
                    if focus_target.peek() == Some(true) {
                        focus_target.set(None);
                    }
                })
                .on_press(move |_| {
                    let _ = toggle.try_call(());
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        let _ = toggle.try_call(());
                    }
                })
                .child(Text(collapse_lbl))
                .child(Text("▾").aria(AriaProps::new().hidden(true))),
        );

    let retained_body = Node::new()
        .debug_id(body_id)
        .data_slot("collapse-card-body")
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .labelled_by(header_id)
                .hidden(move || !is_expanded.get()),
        )
        .style(move || {
            let theme = use_theme();
            let mut st = TypedStyle::col().gap(theme.spacing.xs);
            if !is_expanded.get() {
                st = st.display(Display::None).pointer_events_none();
            }
            st
        })
        .child(children.call());

    let expanded_shell = Node::new()
        .data_slot("collapse-card-expanded")
        .style(move || {
            let theme = use_theme();
            if is_expanded.get() {
                TypedStyle::col()
                    .gap(theme.spacing.sm)
                    .padding(theme.spacing.md)
                    .radius(theme.radius.md)
                    .bg(theme.surface.raised)
                    .border(1.0, theme.border.default)
            } else {
                TypedStyle::new().display(Display::None)
            }
        })
        .child(retained_header)
        .child(retained_body);

    Node::new()
        .test_id(base_id)
        .data_slot("collapse-card")
        .with(with)
        .class(class)
        .style(move || TypedStyle::new().merge_opt(nv_style.get().as_ref()))
        .child(collapsed_pill)
        .child(expanded_shell)
}
