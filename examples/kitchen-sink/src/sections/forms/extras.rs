//! Secondary Forms section cards extracted from `forms.rs`: `UndoRedoStack` editor and
//! mobile `AutofillHint` + native selection handles showcase.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_ui::{
    use_undo_redo_with, AutofillHint, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    Card, CardVariant, Input, InputMode, ScaledRow, Separator, DEFAULT_COALESCE_WINDOW_MS,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;
use crate::shell::AppHandle;

#[component]
pub fn UndoRedoHistoryCard(handle: AppHandle, pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let initial_notes = handle.peek_state().notes;
    let history = use_undo_redo_with(initial_notes, 32, DEFAULT_COALESCE_WINDOW_MS);

    view! {
        Card(
            test_id: "ks-history-card",
            variant: CardVariant::Elevated,
            class: "p-4 gap-2.5",
        ) {
            ScaledRow(
                justify: "space-between",
                align: "center",
                stacked_align: FlexAlign::FlexStart,
            ) {
                Text(
                    move || copy("UndoRedoStack Editor", pseudo.get()),
                    class: "text-lg font-bold text-foreground",
                )
                Badge(
                    label: move || format!("Undo {} · Redo {}", history.undo_len(), history.redo_len()),
                    variant: BadgeVariant::Accent,
                )
            }

            Input(
                test_id: "ks-notes-input",
                label: move || Some(copy("Persisted Notes (pushed to UndoRedoStack)", pseudo.get())),
                value: move || history.current(),
                multiline: true,
                on_change: move |v: String| {
                    history.push(v.clone());
                    handle.update(|st| st.notes = v);
                },
            )

            Node(class: "flex-row flex-wrap gap-1.5") {
                Button(
                    test_id: "ks-history-append",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let next = history.with_current(|cur| {
                            format!("{cur} [step {}]", history.undo_len() + 1)
                        });
                        history.push(next.clone());
                        handle.update(|st| st.notes = next);
                    },
                ) {
                    Text(move || copy("+ Push Step", pseudo.get()))
                }
                Button(
                    test_id: "ks-history-undo",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: move || !history.can_undo(),
                    on_press: move |()| {
                        if history.undo() {
                            let prev = history.peek_current(Clone::clone);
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
                    disabled: move || !history.can_redo(),
                    on_press: move |()| {
                        if history.redo() {
                            let next = history.peek_current(Clone::clone);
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
            class: "p-4 gap-2.5",
        ) {
            Text(
                move || copy("Mobile Autofill & Native Selection Handles", pseudo.get()),
                class: "text-lg font-bold text-foreground select-none",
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
                Node(class: "grow min-w-0") {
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
                Node(class: "grow min-w-0") {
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
            Node(class: "w-full min-w-0 flex-col gap-1.5 p-2.5 rounded-lg bg-subtle border border-border") {
                Text(
                    "Long-press below for native iOS/Android selection handles (user-select: text):",
                    test_id: "ks-nonselectable-label",
                    class: "text-xs font-semibold text-muted-foreground select-none",
                )
                Text(
                    "nv_live_token_9f3a_7c2e_mobile_selection_ready",
                    test_id: "ks-selectable-token",
                    class: "text-sm text-foreground break-all select-text",
                )
            }
        }
    }
}
