//! Composable [`FilterBar`] view rendering removable facet chips, text input, preset pills,
//! clear-all control, and keyboard shortcuts.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, InteractionEvent};
use nativeview_reactive::{untrack, Callback, CopyProp, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, CursorKind, FlexWrap};
use nativeview_tables::StylePatchExt;
use nativeview_view::{
    component, AriaProps, For, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, View,
};

use crate::components::actions::is_activation_key;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{InputKind, NativeTextInput};
use crate::components::interactive::{with_pressable_states, InteractionProps};
#[cfg(feature = "shortcuts")]
use crate::shortcuts::{use_shortcut, ModFlags, ShortcutSpec};
use crate::theme::use_theme;

use crate::components::filter_bar::query::{FilterPreset, FilterToken};
use crate::components::filter_bar::state::{use_filter_bar, FilterBarHandle};

/// Composable structured filter bar rendering removable facet chips, text input, preset pills,
/// clear-all control, and keyboard handling (`Enter` commits token, `Backspace` on empty input
/// removes last token, optional `/` shortcut focus when the `shortcuts` feature is enabled).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn FilterBar(
    /// Optional external [`FilterBarHandle`] from [`use_filter_bar`].
    #[prop(optional, strip_option)]
    handle: Option<FilterBarHandle>,
    /// Initial query string parsed when `handle` is omitted.
    #[prop(default)]
    initial_query: OptTextProp,
    /// Optional preset pills rendered beneath the query input.
    #[prop(default)]
    presets: Prop<Vec<FilterPreset>>,
    /// Placeholder text displayed in the query input.
    #[prop(default)]
    placeholder: OptTextProp,
    /// When `true` (default) and the `shortcuts` feature is enabled, registers `/` to focus the
    /// filter input outside text inputs.
    #[prop(default = true)]
    enable_slash_shortcut: Prop<bool>,
    /// Accessible label for the filter bar group (defaults to `"Filter bar"`).
    #[prop(default)]
    aria_label: OptTextProp,
    /// Invoked whenever the committed token list changes.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<Vec<FilterToken>>>,
    /// Invoked whenever a preset pill is activated.
    #[prop(optional, strip_option, into)]
    on_preset_select: Option<Callback<FilterPreset>>,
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
    let initial_copy = initial_query.into_copy();
    let presets_copy = presets.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let slash_copy = enable_slash_shortcut.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let bar = handle.unwrap_or_else(|| {
        untrack(|| {
            let init = initial_copy.get().unwrap_or(Cow::Borrowed(""));
            use_filter_bar(&init)
        })
    });

    let focus_requested = LocalSignal::new(false);

    #[cfg(feature = "shortcuts")]
    if untrack(|| slash_copy.get()) {
        use_shortcut(ShortcutSpec::logical_char(ModFlags::EMPTY, '/'), move || {
            if slash_copy.get() {
                focus_requested.set(true);
            }
        });
    }
    #[cfg(not(feature = "shortcuts"))]
    let _ = (slash_copy, focus_requested);

    let notify_tokens = move || {
        if let Some(cb) = on_change {
            let _ = cb.try_call(bar.tokens());
        }
    };

    let bar_aria = OptTextProp::Derived(Box::new(move || {
        Some(aria_label_copy.get().unwrap_or(Cow::Borrowed("Filter bar")))
    }));

    let chips = For::new(
        move || {
            bar.tokens()
                .into_iter()
                .enumerate()
                .collect::<Vec<(usize, FilterToken)>>()
        },
        |(idx, _): &(usize, FilterToken)| *idx,
        move |entry_sig: ReadSignal<(usize, FilterToken)>| {
            let idx = entry_sig.get().0;
            let remove_chip = move || {
                if bar.remove_token(idx).is_some() {
                    notify_tokens();
                }
            };
            Node::new()
                .test_id(format!("filter-chip-{idx}"))
                .data_slot("filter-bar-chip")
                .style(move || {
                    let t = use_theme();
                    let (_, tok) = entry_sig.get();
                    let (bg, fg, border) = if tok.negated {
                        (
                            t.status.danger.subtle,
                            t.status.danger.text,
                            t.status.danger.border,
                        )
                    } else if tok.key.is_some() {
                        (
                            t.status.accent.subtle,
                            t.status.accent.text,
                            t.status.accent.border,
                        )
                    } else {
                        (t.surface.subtle, t.text.primary, t.border.default)
                    };
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .align_items(FlexAlign::Center)
                        .gap(4.0)
                        .padding_xy(8.0, 3.0)
                        .radius(t.radius.full)
                        .bg(bg)
                        .border(1.0, border)
                        .color(fg)
                        .font_size(t.typography.caption.size)
                        .font_weight(500)
                })
                .child(Text(move || entry_sig.get().1.display_label()))
                .child(
                    Node::new()
                        .test_id(format!("filter-chip-remove-{idx}"))
                        .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                            format!("Remove filter {}", entry_sig.get().1.display_label())
                        }))
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .on_press(move |_| remove_chip())
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if is_activation_key(cx.event()) {
                                cx.stop_propagation();
                                remove_chip();
                            }
                        })
                        .style(move || {
                            let t = use_theme();
                            TypedStyle::new()
                                .padding_xy(3.0, 0.0)
                                .radius(t.radius.full)
                                .cursor(CursorKind::Pointer)
                                .on_focus_visible_with(|p| {
                                    p.outline(2.0, t.border.focus).outline_offset(2.0)
                                })
                        })
                        .child(Text("×")),
                )
        },
    );

    let input_view = render_filter_input(bar, placeholder_copy, focus_requested, notify_tokens);

    let clear_btn = Show::new(
        move || !bar.is_empty(),
        move || {
            Node::new()
                .test_id("filter-bar-clear")
                .data_slot("filter-bar-clear")
                .aria(AriaProps::new().role(AriaRole::Button).label("Clear all filters"))
                .with(InteractionProps::new().focusable(true).tab_index(0i16))
                .on_press(move |_| {
                    bar.clear();
                    notify_tokens();
                })
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    if is_activation_key(cx.event()) {
                        cx.stop_propagation();
                        bar.clear();
                        notify_tokens();
                    }
                })
                .style(move || {
                    let t = use_theme();
                    let base = TypedStyle::new()
                        .padding_xy(8.0, 3.0)
                        .radius(t.radius.sm)
                        .bg(t.surface.subtle)
                        .border(1.0, t.border.default)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                        .font_weight(500);
                    with_pressable_states(base, &t, t.surface.subtle, false)
                })
                .child(Text("Clear"))
        },
    );

    let preset_row = Show::new(
        move || !presets_copy.get().is_empty(),
        move || {
            let pills = For::new(
                move || {
                    presets_copy
                        .get()
                        .into_iter()
                        .enumerate()
                        .collect::<Vec<(usize, FilterPreset)>>()
                },
                |(_, p): &(usize, FilterPreset)| p.id.clone(),
                move |entry_sig: ReadSignal<(usize, FilterPreset)>| {
                    let idx = entry_sig.get().0;
                    let apply = move || {
                        let (_, preset) = entry_sig.get();
                        bar.apply_preset(&preset);
                        notify_tokens();
                        if let Some(cb) = on_preset_select {
                            let _ = cb.try_call(preset);
                        }
                    };
                    Node::new()
                        .test_id(format!("filter-preset-{idx}"))
                        .data_slot("filter-bar-preset")
                        .aria(AriaProps::new().role(AriaRole::Button).label(move || {
                            format!("Filter preset: {}", entry_sig.get().1.label)
                        }))
                        .with(InteractionProps::new().focusable(true).tab_index(0i16))
                        .on_press(move |_| apply())
                        .on_key(InteractionEvent::KeyDown, move |cx| {
                            if is_activation_key(cx.event()) {
                                cx.stop_propagation();
                                apply();
                            }
                        })
                        .style(move || {
                            let t = use_theme();
                            let (_, preset) = entry_sig.get();
                            let active = bar.active_preset().as_deref() == Some(preset.id.as_str());
                            let (bg, fg, border) = if active {
                                (
                                    t.status.accent.subtle,
                                    t.status.accent.text,
                                    t.status.accent.border,
                                )
                            } else {
                                (t.surface.base, t.text.secondary, t.border.default)
                            };
                            let base = TypedStyle::new()
                                .padding_xy(8.0, 3.0)
                                .radius(t.radius.full)
                                .bg(bg)
                                .border(1.0, border)
                                .color(fg)
                                .font_size(t.typography.caption.size)
                                .font_weight(500);
                            with_pressable_states(base, &t, bg, false)
                        })
                        .child(Text(move || entry_sig.get().1.label))
                },
            );
            Node::new()
                .test_id("filter-bar-presets")
                .data_slot("filter-bar-presets")
                .aria(AriaProps::new().role(AriaRole::Group).label("Filter presets"))
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                })
                .child(pills)
        },
    );

    Node::new()
        .test_id(test_id)
        .data_slot("filter-bar")
        .with(with)
        .aria(AriaProps::new().role(AriaRole::Group).label(bar_aria))
        .style(move || {
            let t = use_theme();
            TypedStyle::new()
                .flex_direction(FlexDirection::Column)
                .gap(t.spacing.xs)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .child(
            Node::new()
                .data_slot("filter-bar-input-row")
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_direction(FlexDirection::Row)
                        .flex_wrap(FlexWrap::Wrap)
                        .align_items(FlexAlign::Center)
                        .gap(t.spacing.xs)
                        .padding_xy(t.spacing.sm, t.spacing.xs)
                        .bg(t.surface.base)
                        .border(1.0, t.border.default)
                        .radius(t.radius.md)
                })
                .child(chips)
                .child(input_view)
                .child(clear_btn),
        )
        .child(preset_row)
}

#[cfg(feature = "text-input")]
fn render_filter_input(
    bar: FilterBarHandle,
    placeholder: CopyProp<Option<Cow<'static, str>>>,
    focus_requested: LocalSignal<bool>,
    notify_tokens: impl Fn() + Copy + 'static,
) -> impl View {
    Node::new()
        .data_slot("filter-bar-input-wrap")
        .style(TypedStyle::new().flex_grow(1.0).min_width_px(120.0))
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            if key == "Enter" {
                if bar.commit_draft() {
                    cx.stop_propagation();
                    notify_tokens();
                }
            } else if key == "Backspace" && bar.handle_backspace() {
                cx.stop_propagation();
                notify_tokens();
            }
        })
        .child(
            NativeTextInput::builder()
                .test_id("filter-bar-input")
                .data_slot("filter-bar-input")
                .input_kind(InputKind::Search)
                .value(move || bar.draft())
                .placeholder(OptTextProp::Derived(Box::new(move || {
                    Some(
                        placeholder
                            .get()
                            .unwrap_or(Cow::Borrowed("Filter… (key:value)")),
                    )
                })))
                .accessibility_label("Filter query")
                .autofocus(focus_requested)
                .on_focus(move |()| {
                    if focus_requested.peek() {
                        focus_requested.set(false);
                    }
                })
                .on_change(move |next: String| {
                    bar.set_draft(next);
                })
                .on_submit(move |submitted: String| {
                    bar.set_draft(submitted);
                    if bar.commit_draft() {
                        notify_tokens();
                    }
                })
                .nv_style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .width_pct(100.0)
                        .padding_xy(4.0, 2.0)
                        .color(t.text.primary)
                        .font_size(t.typography.ui.size)
                })
                .build(),
        )
}

#[cfg(not(feature = "text-input"))]
fn render_filter_input(
    bar: FilterBarHandle,
    placeholder: CopyProp<Option<Cow<'static, str>>>,
    focus_requested: LocalSignal<bool>,
    notify_tokens: impl Fn() + Copy + 'static,
) -> impl View {
    Node::new()
        .test_id("filter-bar-input")
        .data_slot("filter-bar-input")
        .aria(
            AriaProps::new()
                .role(AriaRole::SearchBox)
                .label("Filter query"),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(0i16)
                .autofocus(focus_requested),
        )
        .on_focus(move |_| {
            if focus_requested.peek() {
                focus_requested.set(false);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            if key == "Enter" {
                if bar.commit_draft() {
                    cx.stop_propagation();
                    notify_tokens();
                }
            } else if key == "Backspace" && bar.handle_backspace() {
                cx.stop_propagation();
                notify_tokens();
            }
        })
        .style(move || {
            let t = use_theme();
            let has_draft = !bar.draft().is_empty();
            TypedStyle::new()
                .flex_grow(1.0)
                .min_width_px(120.0)
                .padding_xy(4.0, 2.0)
                .color(if has_draft {
                    t.text.primary
                } else {
                    t.text.tertiary
                })
                .font_size(t.typography.ui.size)
                .on_focus_visible_with(|p| p.outline(2.0, t.border.focus).outline_offset(2.0))
        })
        .child(Text(move || {
            let draft = bar.draft();
            if draft.is_empty() {
                placeholder
                    .get()
                    .unwrap_or(Cow::Borrowed("Filter… (key:value)"))
                    .into_owned()
            } else {
                draft
            }
        }))
}
