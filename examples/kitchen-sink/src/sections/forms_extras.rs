//! Secondary Forms section cards extracted from `forms.rs`: `UndoRedoStack` editor and
//! mobile `AutofillHint` + native selection handles showcase.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{OverflowWrap, UserSelect};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, AutofillHint, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Input, InputMode, ScaledRow, Separator, UndoRedoStack,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::shell::AppHandle;

#[component]
pub fn UndoRedoHistoryCard(handle: AppHandle, pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let initial_notes = handle.peek_state().notes;
    let history = LocalSignal::new(UndoRedoStack::new(initial_notes, 32));

    view! {
        Card(
            test_id: "ks-history-card",
            variant: CardVariant::Elevated,
            padding: 16.0,
            gap: 10.0,
        ) {
            ScaledRow(
                justify: "space-between",
                align: "center",
                stacked_align: FlexAlign::FlexStart,
            ) {
                Text(
                    move || copy("UndoRedoStack Editor", pseudo.get()),
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.title.size)
                            .line_height_ratio(theme.typography.title.line_height)
                            .font_weight(700)
                            .color(theme.text.primary)
                    },
                )
                Badge(
                    label: move || {
                        history.with(|h| {
                            format!("Undo {} · Redo {}", h.undo_count(), h.redo_count())
                        })
                    },
                    variant: BadgeVariant::Accent,
                )
            }

            Input(
                test_id: "ks-notes-input",
                label: move || Some(copy("Persisted Notes (pushed to UndoRedoStack)", pseudo.get())),
                value: move || history.with(|h| h.current().clone()),
                multiline: true,
                on_change: move |v: String| {
                    history.with_mut(|h| h.push(v.clone()));
                    handle.update(|st| st.notes = v);
                },
            )

            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                Button(
                    test_id: "ks-history-append",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = history.with(|h| {
                            format!("{} [step {}]", h.current(), h.undo_count() + 1)
                        });
                        history.with_mut(|h| h.push(next.clone()));
                        handle.update(|st| st.notes = next);
                    },
                ) {
                    Text(move || copy("+ Push Step", pseudo.get()))
                }
                Button(
                    test_id: "ks-history-undo",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || !history.with(|h| h.can_undo()),
                    on_press: move |()| {
                        let maybe = history.with_mut(|h| h.undo().cloned());
                        if let Some(prev) = maybe {
                            handle.update(|st| st.notes = prev);
                        }
                    },
                ) {
                    Text(move || copy("Undo", pseudo.get()))
                }
                Button(
                    test_id: "ks-history-redo",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || !history.with(|h| h.can_redo()),
                    on_press: move |()| {
                        let maybe = history.with_mut(|h| h.redo().cloned());
                        if let Some(next) = maybe {
                            handle.update(|st| st.notes = next);
                        }
                    },
                ) {
                    Text(move || copy("Redo", pseudo.get()))
                }
            }
        }
    }
}

#[component]
pub fn MobileAutofillSelectionCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let cc_number = LocalSignal::new(String::new());
    let cc_exp = LocalSignal::new(String::new());
    let cc_csc = LocalSignal::new(String::new());
    let scratch_code = LocalSignal::new(String::new());

    view! {
        Card(
            test_id: "ks-mobile-autofill-selection-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 10.0,
        ) {
            Text(
                move || copy("Mobile Autofill & Native Selection Handles", pseudo.get()),
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.title.size)
                        .line_height_ratio(theme.typography.title.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                        .user_select(UserSelect::None)
                },
            )
            Input(
                test_id: "ks-input-cc-number",
                label: move || Some(copy("Card Number (CcNumber / Numeric)", pseudo.get())),
                placeholder: "4242 4242 4242 4242",
                value: cc_number,
                autocomplete: AutofillHint::CcNumber,
                input_mode: InputMode::Numeric,
                max_length: 19u16,
                on_change: move |v: String| cc_number.set(v),
            )
            ScaledRow(gap: 8.0, align: "flex-end", stack_below_width: 360u16) {
                Node(style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0)) {
                    Input(
                        test_id: "ks-input-cc-exp",
                        label: move || Some(copy("Expiry (CcExp)", pseudo.get())),
                        placeholder: "12/29",
                        value: cc_exp,
                        autocomplete: AutofillHint::CcExp,
                        input_mode: InputMode::Numeric,
                        max_length: 7u16,
                        on_change: move |v: String| cc_exp.set(v),
                    )
                }
                Node(style: TypedStyle::new().flex_grow(1.0).min_width_px(0.0)) {
                    Input(
                        test_id: "ks-input-cc-csc",
                        label: move || Some(copy("Security Code (CcCsc / PIN)", pseudo.get())),
                        placeholder: "123",
                        value: cc_csc,
                        secure: true,
                        autocomplete: AutofillHint::CcCsc,
                        input_mode: InputMode::Numeric,
                        max_length: 4u16,
                        on_change: move |v: String| cc_csc.set(v),
                    )
                }
            }
            Input(
                test_id: "ks-input-autofill-off",
                label: move || Some(copy("Ephemeral Token (AutofillHint::Off)", pseudo.get())),
                placeholder: "Autofill explicitly disabled",
                value: scratch_code,
                autocomplete: AutofillHint::Off,
                on_change: move |v: String| scratch_code.set(v),
            )
            Separator()
            Node(style: move || {
                let theme = use_theme();
                TypedStyle::new()
                    .width_pct(100.0)
                    .min_width_px(0.0)
                    .flex_col()
                    .gap(6.0)
                    .padding(10.0)
                    .radius(8.0)
                    .bg(theme.surface.subtle)
                    .border(1.0, theme.border.default)
            }) {
                Text(
                    "Long-press below for native iOS/Android selection handles (user-select: text):",
                    test_id: "ks-nonselectable-label",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.caption.size)
                            .line_height_ratio(theme.typography.caption.line_height)
                            .font_weight(600)
                            .color(theme.text.tertiary)
                            .user_select(UserSelect::None)
                    },
                )
                Text(
                    "nv_live_token_9f3a_7c2e_mobile_selection_ready",
                    test_id: "ks-selectable-token",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .font_size(theme.typography.ui.size)
                            .line_height_ratio(theme.typography.ui.line_height)
                            .color(theme.text.primary)
                            .overflow_wrap(OverflowWrap::Anywhere)
                            .user_select(UserSelect::Text)
                    },
                )
            }
        }
    }
}
