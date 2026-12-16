//! Interactive `view!` showcase UI driving `nv.text_input` (`TextInput`, `InputKind`, `InputMode`,
//! `AutofillHint`, `TextInputSpans`, `secure`, `multiline`, `read_only`, and `TextInputEvent`)
//! across Skia desktop and Web `<input>`/`<textarea>`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_text_input::InputKind;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, NativeTextInput,
    ReplySuggestions, SuggestionDisplayMode, SuggestionItem, ThemeConfig, ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use crate::state::{
    FieldPreset, build_showcase_conversation, build_showcase_spans, effective_mode_label,
    format_value_preview,
};

/// Input surface backdrop contrasting cleanly with both plain text and styled-span highlights.
pub const INPUT_SURFACE: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Accent focus/active border highlight.
const ACCENT_BORDER: ColorRgba = ColorRgba::rgb(56, 189, 248);

/// Root interactive `view!` component for the standalone `TextInput` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let initial = FieldPreset::PlainText.spec();
    let preset = LocalSignal::new(FieldPreset::PlainText);
    let value = LocalSignal::new(initial.initial_value.to_owned());
    let value_gen = LocalSignal::new(1u32);
    let secure = LocalSignal::new(initial.secure);
    let multiline = LocalSignal::new(initial.multiline);
    let read_only = LocalSignal::new(initial.read_only);
    let enable_spans = LocalSignal::new(initial.enable_spans);
    let enable_conversation = LocalSignal::new(initial.enable_conversation);
    let input_kind = LocalSignal::new(initial.input_kind);
    let input_mode = LocalSignal::new(initial.input_mode);
    let autofill = LocalSignal::new(initial.autofill);
    let placeholder = LocalSignal::new(initial.placeholder);
    let change_count = LocalSignal::new(0u32);
    let submit_count = LocalSignal::new(0u32);
    let last_submit = LocalSignal::new(String::new());

    let bump_gen = move || {
        value_gen.set(value_gen.peek().wrapping_add(1).max(1));
    };

    let apply_preset = move |next: FieldPreset| {
        let spec = next.spec();
        preset.set(next);
        value.set(spec.initial_value.to_owned());
        bump_gen();
        secure.set(spec.secure);
        multiline.set(spec.multiline);
        read_only.set(spec.read_only);
        enable_spans.set(spec.enable_spans);
        enable_conversation.set(spec.enable_conversation);
        input_kind.set(spec.input_kind);
        input_mode.set(spec.input_mode);
        autofill.set(spec.autofill);
        placeholder.set(spec.placeholder);
    };

    let preset_buttons: Vec<AnyView> = FieldPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if preset.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| apply_preset(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "text-input-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(20.0)
                        .gap(14.0)
                        .bg(t.surface.canvas)
                        .color(t.text.primary)
                },
            ) {
                // Header
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .gap(12.0),
                ) {
                    Node(style: TypedStyle::new().flex_col().gap(4.0)) {
                        Text(
                            "nativeview-text-input Showcase",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(20.0)
                                    .font_weight(700)
                                    .color(use_theme().text.primary)
                            },
                        )
                        Text(
                            "Single-line, password masking, multiline editing, autofill hints, and TextInputSpans",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                    }
                    Badge(
                        test_id: "mode-badge",
                        variant: BadgeVariant::Accent,
                        label: move || {
                            effective_mode_label(
                                secure.get(),
                                input_kind.get(),
                                multiline.get(),
                            )
                        },
                    )
                }

                // Controls card
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .flex_col()
                            .gap(10.0)
                            .padding(14.0)
                            .radius(12.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    // Row 1: Presets
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text(
                            "Preset",
                            style: move || {
                                TypedStyle::new()
                                    .width_px(64.0)
                                    .font_size(12.0)
                                    .font_weight(600)
                                    .color(use_theme().text.secondary)
                            },
                        )
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(6.0),
                        ) {
                            {preset_buttons}
                        }
                    }

                    // Row 2: Live feature toggles & controlled value actions
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text(
                            "Options",
                            style: move || {
                                TypedStyle::new()
                                    .width_px(64.0)
                                    .font_size(12.0)
                                    .font_weight(600)
                                    .color(use_theme().text.secondary)
                            },
                        )
                        Button(
                            test_id: "toggle-secure",
                            size: ButtonSize::Sm,
                            variant: move || if secure.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            on_press: move |()| {
                                let next = !secure.get();
                                secure.set(next);
                                if next {
                                    input_kind.set(InputKind::Password);
                                } else if input_kind.get() == InputKind::Password {
                                    input_kind.set(InputKind::Text);
                                }
                            },
                        ) {
                            Text(move || if secure.get() { "Secure: On" } else { "Secure: Off" })
                        }
                        Button(
                            test_id: "toggle-multiline",
                            size: ButtonSize::Sm,
                            variant: move || if multiline.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            on_press: move |()| multiline.set(!multiline.get()),
                        ) {
                            Text(move || if multiline.get() { "Multiline: On" } else { "Multiline: Off" })
                        }
                        Button(
                            test_id: "toggle-readonly",
                            size: ButtonSize::Sm,
                            variant: move || if read_only.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            on_press: move |()| read_only.set(!read_only.get()),
                        ) {
                            Text(move || if read_only.get() { "ReadOnly: On" } else { "ReadOnly: Off" })
                        }
                        Button(
                            test_id: "toggle-spans",
                            size: ButtonSize::Sm,
                            variant: move || if enable_spans.get() { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            on_press: move |()| enable_spans.set(!enable_spans.get()),
                        ) {
                            Text(move || if enable_spans.get() { "Spans: On" } else { "Spans: Off" })
                        }
                        Button(
                            test_id: "action-reset",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                let p = preset.get();
                                value.set(p.spec().initial_value.to_owned());
                                bump_gen();
                            },
                        ) {
                            Text("Reset")
                        }
                        Button(
                            test_id: "action-clear",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| {
                                value.set(String::new());
                                bump_gen();
                            },
                        ) {
                            Text("Clear")
                        }
                    }
                }

                // Primary TextInput stage card
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::new()
                            .flex_col()
                            .gap(10.0)
                            .padding(16.0)
                            .radius(12.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Text(
                        move || {
                            format!(
                                "Active Field · {} · kind={:?} · mode={:?} · autofill={}",
                                preset.get().label(),
                                input_kind.get(),
                                input_mode.get(),
                                autofill
                                    .get()
                                    .map_or("none", |h| h.whatwg_token())
                            )
                        },
                        test_id: "field-meta",
                        style: move || {
                            TypedStyle::new()
                                .font_size(12.0)
                                .font_weight(600)
                                .color(use_theme().text.secondary)
                        },
                    )

                    ReplySuggestions(
                        test_id: "showcase-smart-reply-bar",
                        display_mode: SuggestionDisplayMode::Always,
                        context: move || {
                            if enable_conversation.get() && !secure.get() {
                                Some(build_showcase_conversation())
                            } else {
                                None
                            }
                        },
                        on_select: move |item: SuggestionItem| {
                            value.set(item.value);
                            bump_gen();
                            change_count.set(change_count.peek().saturating_add(1));
                        },
                    )

                    NativeTextInput(
                        test_id: "showcase-input",
                        accessibility_label: "Text input showcase field",
                        value: move || value.get(),
                        value_gen: move || value_gen.get(),
                        placeholder: move || placeholder.get(),
                        secure: move || secure.get(),
                        multiline: move || multiline.get(),
                        read_only: move || read_only.get(),
                        input_kind: move || input_kind.get(),
                        input_mode: move || input_mode.get(),
                        autocomplete: move || autofill.get(),
                        conversation_context: move || {
                            if enable_conversation.get() && !secure.get() {
                                Some(build_showcase_conversation())
                            } else {
                                None
                            }
                        },
                        spans: move || {
                            if enable_spans.get() && !secure.get() {
                                Some(build_showcase_spans(&value.get()))
                            } else {
                                None
                            }
                        },
                        nv_style: move || {
                            let is_multi = multiline.get()
                                && !secure.get()
                                && input_kind.get() != InputKind::Password;
                            TypedStyle::new()
                                .width_pct(100.0)
                                .height_px(if is_multi { 108.0 } else { 44.0 })
                                .padding_xy(12.0, 10.0)
                                .radius(8.0)
                                .font_size(15.0)
                                .bg(INPUT_SURFACE)
                                .color(ColorRgba::rgb(248, 250, 252))
                                .border(1.5, ACCENT_BORDER)
                        },
                        on_change: move |next: String| {
                            value.set(next);
                            change_count.set(change_count.peek().saturating_add(1));
                        },
                        on_submit: move |submitted: String| {
                            last_submit.set(submitted);
                            submit_count.set(submit_count.peek().saturating_add(1));
                        },
                    )

                    // Live telemetry strip
                    Node(
                        style: TypedStyle::new()
                            .flex_row()
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(16.0),
                    ) {
                        Text(
                            move || {
                                format!(
                                    "Value: {}",
                                    format_value_preview(&value.get(), secure.get())
                                )
                            },
                            test_id: "telemetry-value",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.primary)
                            },
                        )
                        Text(
                            move || {
                                format!(
                                    "Chars: {}  ·  Changes: {}  ·  Submits: {}",
                                    value.get().chars().count(),
                                    change_count.get(),
                                    submit_count.get()
                                )
                            },
                            test_id: "telemetry-counts",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                        Text(
                            move || {
                                let s = last_submit.get();
                                if s.is_empty() {
                                    "Last Submit: —".to_owned()
                                } else if secure.get() {
                                    format!("Last Submit: {} chars (masked)", s.chars().count())
                                } else {
                                    format!("Last Submit: {s}")
                                }
                            },
                            test_id: "telemetry-submit",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                    }
                }
            }
        }
    }
}
