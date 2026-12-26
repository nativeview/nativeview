//! Composable sticky [`LiveFeedBanner`] view rendering `"N new items"` flush pill and optional
//! batch-selection action bar slot.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, FlexJustify, InteractionEvent};
use nativeview_reactive::Callback;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, Display};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    View,
};

use crate::components::actions::is_activation_key;
use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::theme::{use_theme, Layer};

use crate::components::live_feed::state::FeedNavigationHandle;

/// Sticky live-feed banner rendering an interactive `"N new items"` flush pill when buffered items
/// arrive while paused/scrolled, plus an optional batch-selection action bar slot when items are
/// selected.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn LiveFeedBanner(
    /// Optional [`FeedNavigationHandle`]; when provided, drives `buffered_count`, `paused`, and
    /// `selected_count` automatically and executes `flush_buffered` / `clear_selection`.
    #[prop(optional, strip_option)]
    handle: Option<FeedNavigationHandle>,
    /// Buffered incoming item count (used when `handle` is omitted).
    #[prop(default = 0)]
    buffered_count: Prop<usize>,
    /// Whether the live stream is paused (used when `handle` is omitted).
    #[prop(default = false)]
    paused: Prop<bool>,
    /// Selected item count for the batch-selection action bar (used when `handle` is omitted).
    #[prop(default = 0)]
    selected_count: Prop<usize>,
    /// Singular noun for the flush pill (defaults to `"new item"`).
    #[prop(default)]
    item_singular: OptTextProp,
    /// Plural noun for the flush pill (defaults to `"new items"`).
    #[prop(default)]
    item_plural: OptTextProp,
    /// Status label displayed when paused with zero buffered items.
    #[prop(default)]
    paused_label: OptTextProp,
    /// Invoked when the user flushes buffered items, receiving the flushed count.
    #[prop(optional, strip_option, into)]
    on_flush: Option<Callback<usize>>,
    /// Invoked when the user resumes a paused stream with zero buffered items.
    #[prop(optional, strip_option, into)]
    on_resume: Option<Callback<()>>,
    /// Invoked when the user clears the active multi-selection.
    #[prop(optional, strip_option, into)]
    on_clear_selection: Option<Callback<()>>,
    /// Optional batch-selection action bar slot rendered inside the selection bar when
    /// `selected_count > 0`.
    #[prop(optional, strip_option)]
    selection_actions: Option<AnyView>,
    /// Accessible label for the banner region (defaults to `"Live feed status"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let buffered_copy = buffered_count.into_copy();
    let paused_copy = paused.into_copy();
    let selected_copy = selected_count.into_copy();
    let singular_copy = item_singular.into_copy();
    let plural_copy = item_plural.into_copy();
    let paused_label_copy = paused_label.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let eff_buffered = move || handle.map_or_else(|| buffered_copy.get(), |h| h.buffered_count());
    let eff_paused = move || handle.map_or_else(|| paused_copy.get(), |h| h.paused());
    let eff_selected = move || handle.map_or_else(|| selected_copy.get(), |h| h.selected_count());
    let visible = move || eff_buffered() > 0 || eff_paused() || eff_selected() > 0;

    let banner_aria = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or(Cow::Borrowed("Live feed status")),
        )
    }));

    let trigger_flush = move || {
        let count = match handle {
            Some(h) => h.flush_buffered(),
            None => buffered_copy.get(),
        };
        if let Some(cb) = on_flush {
            let _ = cb.try_call(count);
        }
    };

    let flush_pill = Show::new(
        move || eff_buffered() > 0,
        move || {
            let pill_label = move || {
                let n = eff_buffered();
                let noun = if n == 1 {
                    singular_copy.get().unwrap_or(Cow::Borrowed("new item"))
                } else {
                    plural_copy.get().unwrap_or(Cow::Borrowed("new items"))
                };
                format!("{n} {noun}")
            };

            Node::new()
                .test_id("live-feed-flush-pill")
                .data_slot("live-feed-flush-pill")
                .aria(AriaProps::new().role(AriaRole::Button).label(pill_label))
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| trigger_flush())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        trigger_flush();
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let bg = t.status.accent.subtle;
                    let base = TypedStyle::new()
                        .padding_xy(12.0, 5.0)
                        .radius(t.radius.full)
                        .bg(bg)
                        .border(1.0, t.status.accent.border)
                        .color(t.status.accent.text)
                        .font_size(t.typography.label.size)
                        .font_weight(600);
                    with_pressable_states(base, &t, bg, false)
                })
                .child(Text(pill_label))
        },
    );

    let paused_pill = Show::new(
        move || eff_paused() && eff_buffered() == 0,
        move || {
            let trigger_resume = move || {
                if let Some(h) = handle {
                    h.set_paused(false);
                }
                if let Some(cb) = on_resume {
                    let _ = cb.try_call(());
                }
            };
            Node::new()
                .test_id("live-feed-paused-pill")
                .data_slot("live-feed-paused-pill")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Button)
                        .label("Resume live updates"),
                )
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| trigger_resume())
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        trigger_resume();
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let bg = t.surface.raised;
                    let base = TypedStyle::new()
                        .padding_xy(10.0, 4.0)
                        .radius(t.radius.full)
                        .bg(bg)
                        .border(1.0, t.border.default)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .font_weight(500);
                    with_pressable_states(base, &t, bg, false)
                })
                .child(Text(move || {
                    paused_label_copy
                        .get()
                        .unwrap_or(Cow::Borrowed("Live updates paused"))
                }))
        },
    );

    let mut selection_bar = Node::new()
        .test_id("live-feed-selection-bar")
        .data_slot("live-feed-selection-bar")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label("Batch selection actions"),
        )
        .style(move || {
            let t = use_theme();
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::SpaceBetween)
                .gap(t.spacing.sm)
                .padding_xy(t.spacing.md, t.spacing.xs)
                .radius(t.radius.md)
                .bg(t.surface.raised)
                .border(1.0, t.border.default);
            if eff_selected() > 0 {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(
            Text(move || format!("{} selected", eff_selected()))
                .test_id("live-feed-selected-count")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .color(t.text.primary)
                        .font_size(t.typography.label.size)
                        .font_weight(600)
                }),
        );

    if let Some(actions_slot) = selection_actions {
        selection_bar = selection_bar.child(
            Node::new()
                .data_slot("live-feed-selection-actions")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(actions_slot),
        );
    }

    let clear_sel_btn = Node::new()
        .test_id("live-feed-clear-selection")
        .aria(AriaProps::new().role(AriaRole::Button).label("Clear selection"))
        .with(InteractionProps::new().focusable(true).tab_index(0i16))
        .on_press(move |_| {
            if let Some(h) = handle {
                h.clear_selection();
            }
            if let Some(cb) = on_clear_selection {
                let _ = cb.try_call(());
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if is_activation_key(cx.event()) {
                cx.stop_propagation();
                if let Some(h) = handle {
                    h.clear_selection();
                }
                if let Some(cb) = on_clear_selection {
                    let _ = cb.try_call(());
                }
            }
        })
        .style(move || {
            let t = use_theme();
            let bg = t.surface.subtle;
            let base = TypedStyle::new()
                .padding_xy(8.0, 3.0)
                .radius(t.radius.sm)
                .bg(bg)
                .border(1.0, t.border.default)
                .color(t.text.secondary)
                .font_size(t.typography.caption.size)
                .font_weight(500);
            with_pressable_states(base, &t, bg, false)
        })
        .child(Text("Clear"));

    selection_bar = selection_bar.child(clear_sel_btn);

    Node::new()
        .test_id(test_id)
        .data_slot("live-feed-banner")
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::Region)
                .label(banner_aria)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let t = use_theme();
            let base = TypedStyle::new()
                .position_sticky()
                .inset_top_px(0.0)
                .z_index(Layer::Sticky.z())
                .flex_direction(FlexDirection::Column)
                .align_items(FlexAlign::Center)
                .gap(t.spacing.xs)
                .merge_opt(nv_style_copy.get().as_ref());
            if visible() {
                base
            } else {
                base.display(Display::None)
            }
        })
        .child(flush_pill)
        .child(paused_pill)
        .child(selection_bar)
}
