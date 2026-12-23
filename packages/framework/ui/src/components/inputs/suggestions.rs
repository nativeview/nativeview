//! Independent, pluggable suggestion strip primitive ([`SuggestionBar`], [`SuggestionItem`],
//! [`SuggestionRenderContext`]).
//!
//! Domain-neutral and decoupled from both `TextInput` and `nativeview-ai`: use [`SuggestionBar`]
//! for smart replies, search completions, quick-action chips, or command hints. Pass
//! `render_item` to replace the default themed pill chips while preserving accessible
//! `listbox`/`option` semantics.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection, InteractionEvent};
use nativeview_reactive::{Callback, ReadSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole, CursorKind, FlexWrap};
use nativeview_view::{
    component, AnyView, AriaProps, For, IntoAnyView, ModifierList, Node, OptProp, OptTextProp,
    Prop, Show, Text, View,
};

use crate::components::interactive::{with_pressable_states, InteractionProps};
use crate::theme::use_theme;

/// Controls when an input's cross-platform suggestion bar renders UI chips alongside native OS
/// keyboard suggestions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuggestionDisplayMode {
    /// Use native OS keyboard chips on iOS 18.4+ when the active provider relies on the native OS
    /// keyboard, and render [`SuggestionBar`] on all other platforms (or when a custom provider is
    /// configured).
    #[default]
    Auto,
    /// Always render [`SuggestionBar`] on every platform.
    Always,
    /// Rely exclusively on native OS keyboard integration (`UIConversationContext`); never render
    /// a UI suggestion strip.
    NativeOnly,
}

/// One selectable suggestion item displayed by [`SuggestionBar`].
#[derive(Debug, Clone, PartialEq)]
pub struct SuggestionItem {
    /// Stable unique identifier used for keyed reconciliation (defaults to `value`).
    pub id: String,
    /// Human-readable label shown on the chip.
    pub label: String,
    /// Text payload delivered when the user picks the suggestion (defaults to `label`).
    pub value: String,
    /// Optional confidence score in `0.0..=1.0`.
    pub confidence: Option<f32>,
}

impl SuggestionItem {
    /// Creates a suggestion whose `id`, `label`, and `value` are identical.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        let s = text.into();
        Self {
            id: s.clone(),
            label: s.clone(),
            value: s,
            confidence: None,
        }
    }

    /// Creates a suggestion with a distinct display `label` and emitted `value`.
    #[must_use]
    pub fn labeled(label: impl Into<String>, value: impl Into<String>) -> Self {
        let value = value.into();
        Self {
            id: value.clone(),
            label: label.into(),
            value,
            confidence: None,
        }
    }

    /// Overrides the stable reconciliation key.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// Attaches an optional confidence score.
    #[must_use]
    pub const fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence = Some(confidence);
        self
    }
}

impl From<&str> for SuggestionItem {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for SuggestionItem {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

/// Context passed to a custom [`SuggestionBar`] `render_item` callback.
#[derive(Clone)]
pub struct SuggestionRenderContext {
    /// The suggestion item to render.
    pub item: SuggestionItem,
    /// Zero-based index within the visible suggestion list.
    pub index: usize,
    /// Invoke this callback from your custom view when the user selects the item.
    pub select: Callback<()>,
}

/// Independent, pluggable horizontal suggestion chip bar.
///
/// Renders accessible `listbox` / `option` chips derived from the active [`crate::Theme`], or
/// delegates each item's view to `render_item` when provided.
#[component]
pub fn SuggestionBar(
    /// Suggestions to display. When empty and `loading` is `false`, nothing is rendered.
    #[prop(default)]
    items: Prop<Vec<SuggestionItem>>,
    /// Whether suggestions are currently being fetched.
    #[prop(default = false)]
    loading: Prop<bool>,
    /// Label displayed while `loading` is `true` and `items` is empty.
    #[prop(default)]
    loading_label: OptTextProp,
    /// Accessible label for the suggestion listbox.
    #[prop(default)]
    aria_label: OptTextProp,
    /// Called whenever the user activates a suggestion chip.
    #[prop(optional, strip_option, into)]
    on_select: Option<Callback<SuggestionItem>>,
    /// Optional pluggable item renderer overriding the default themed chip.
    #[prop(optional, strip_option, into)]
    render_item: Option<Callback<SuggestionRenderContext, AnyView>>,
    /// Optional `test_id` for automated tests.
    #[prop(default)]
    test_id: OptTextProp,
    /// Optional extra style classes.
    #[prop(default)]
    class: Prop<StyleSpec>,
    /// Optional inline style overrides.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    /// Optional extra node modifiers.
    #[prop(default)]
    with: ModifierList,
) -> impl View {
    let items_copy = items.into_copy();
    let loading_copy = loading.into_copy();
    let loading_label_copy = loading_label.into_copy();
    let aria_label_copy = aria_label.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let test_id_copy = test_id.into_copy();
    let class_copy = class.into_copy();

    let indexed_items = move || {
        items_copy
            .get()
            .into_iter()
            .enumerate()
            .collect::<Vec<(usize, SuggestionItem)>>()
    };

    let visible = move || loading_copy.get() || !items_copy.get().is_empty();

    let bar_aria_label = OptTextProp::Derived(Box::new(move || {
        Some(
            aria_label_copy
                .get()
                .unwrap_or(Cow::Borrowed("Suggestions")),
        )
    }));

    let loading_chip = Show::new(
        move || loading_copy.get() && items_copy.get().is_empty(),
        move || {
            let text = move || {
                loading_label_copy
                    .get()
                    .unwrap_or(Cow::Borrowed("Thinking…"))
            };
            Node::new()
                .data_slot("suggestion-loading")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Status)
                        .live(AriaLive::Polite),
                )
                .style(move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .padding_xy(10.0, 5.0)
                        .radius(t.radius.full)
                        .bg(t.surface.subtle)
                        .border(1.0, t.border.subtle)
                        .color(t.text.secondary)
                        .font_size(t.typography.caption.size)
                })
                .child(Text(text))
        },
    );

    let chips = For::new(
        indexed_items,
        |(_, item): &(usize, SuggestionItem)| item.id.clone(),
        move |row_sig: ReadSignal<(usize, SuggestionItem)>| {
            let on_select_cb = on_select;
            let select = Callback::new(move |()| {
                if let Some(cb) = on_select_cb {
                    let (_, current) = row_sig.get();
                    let _ = cb.try_call(current);
                }
            });

            if let Some(custom_render) = render_item {
                let (idx, item) = row_sig.get();
                let ctx = SuggestionRenderContext {
                    item,
                    index: idx,
                    select,
                };
                if let Some(view) = custom_render.try_render(ctx) {
                    return view;
                }
            }

            default_suggestion_chip(row_sig, select).into_any_view()
        },
    );

    Node::new()
        .test_id(OptTextProp::Derived(Box::new(move || test_id_copy.get())))
        .data_slot("suggestion-bar")
        .class(Prop::Derived(Box::new(move || class_copy.get())))
        .with(with)
        .aria(
            AriaProps::new()
                .role(AriaRole::ListBox)
                .label(bar_aria_label)
                .live(AriaLive::Polite),
        )
        .style(move || {
            let base = TypedStyle::new()
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::Center)
                .gap(6.0)
                .merge_opt(nv_style_copy.get().as_ref());
            if visible() {
                base
            } else {
                base.display(nativeview_tables::tables::Display::None)
            }
        })
        .child(loading_chip)
        .child(chips)
}

fn default_suggestion_chip(
    row_sig: ReadSignal<(usize, SuggestionItem)>,
    select: Callback<()>,
) -> impl View {
    Node::new()
        .test_id(move || format!("suggestion-chip-{}", row_sig.get().0))
        .data_slot("suggestion-chip")
        .aria(
            AriaProps::new()
                .role(AriaRole::Option)
                .label(move || row_sig.get().1.label),
        )
        .with(
            InteractionProps::new()
                .focusable(true)
                .tab_index(0i16)
                .keep_focus_on_press(true),
        )
        .on_event::<nativeview_tables::tables::Interaction>(
            InteractionEvent::Press,
            move |_| {
                let _ = select.try_call(());
            },
        )
        .style(move || {
            let t = use_theme();
            let base = TypedStyle::new()
                .padding_xy(12.0, 6.0)
                .radius(t.radius.full)
                .bg(t.surface.raised)
                .border(1.0, t.border.default)
                .color(t.text.primary)
                .font_size(t.typography.label.size)
                .font_weight(500)
                .cursor(CursorKind::Pointer);
            with_pressable_states(base, &t, t.surface.raised, false)
        })
        .child(Text(move || row_sig.get().1.label))
}
