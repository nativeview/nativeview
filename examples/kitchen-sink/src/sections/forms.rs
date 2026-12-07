//! Section 2: Inputs & Forms — `Input` (`AutofillHint` & `InputMode`), tri-state `Checkbox`,
//! `Switch`, `RadioGroup` / `Slider` / `RangeSlider` / `Select` / `Tooltip` (core controls card),
//! live `FormState` validation (sync + cross-field password match + dirty/touched + submit/reset),
//! and `UndoRedoStack` live editor.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole, OverflowWrap, UserSelect};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, AutofillHint, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Checkbox, CheckboxState, FormState, Input, InputMode, ScaledRow, Separator,
    Switch, UndoRedoStack,
};
use nativeview_view::{component, view, AriaProps, View};

use crate::i18n_copy::copy;
use crate::sections::core_controls_card::CoreControlsCard;
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
use crate::shell::AppHandle;

fn build_demo_form() -> FormState {
    let mut form = FormState::new();
    form.register_field("email", String::new())
        .with_validator(|v: &String| {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                Err("Email address is required".to_owned())
            } else if !trimmed.contains('@') || !trimmed.contains('.') {
                Err("Enter a valid email (e.g. dev@nv.rs)".to_owned())
            } else {
                Ok(())
            }
        });
    form.register_field("password", String::new())
        .with_validator(|v: &String| {
            if v.len() < 8 {
                Err("Password must be at least 8 characters".to_owned())
            } else {
                Ok(())
            }
        });
    form.register_field("confirm", String::new())
        .with_validator(|v: &String| {
            if v.is_empty() {
                Err("Please confirm your password".to_owned())
            } else {
                Ok(())
            }
        });
    form.register_field("otp", String::new())
        .with_validator(|v: &String| {
            if !v.is_empty() && (v.len() != 6 || !v.chars().all(|c| c.is_ascii_digit())) {
                Err("OTP code must be 6 digits".to_owned())
            } else {
                Ok(())
            }
        });
    form.add_cross_validator("confirm", |f| {
        let pw = f.value::<String>("password").map(String::as_str).unwrap_or("");
        let cf = f.value::<String>("confirm").map(String::as_str).unwrap_or("");
        if !cf.is_empty() && pw != cf {
            Err("Passwords do not match".to_owned())
        } else {
            Ok(())
        }
    });
    // Populate underlying validity honestly without marking fields touched/submitted.
    form.validate_all();
    form
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormBannerTone {
    Info,
    Success,
    Error,
}

fn submit_demo_form(
    form: LocalSignal<FormState>,
    submit_status: LocalSignal<Option<(FormBannerTone, String)>>,
) {
    let (ok, first_err) = form.with_mut(|f| {
        let ok = f.submit();
        let first = f.first_visible_error_field().map(str::to_owned);
        (ok, first)
    });
    submit_status.set(Some(if ok {
        (
            FormBannerTone::Success,
            "Form validated and submitted cleanly!".to_owned(),
        )
    } else if let Some(field) = first_err {
        (
            FormBannerTone::Error,
            format!("Validation failed — review highlighted fields (first: {field})."),
        )
    } else {
        (
            FormBannerTone::Error,
            "Validation failed — review highlighted fields.".to_owned(),
        )
    }));
}

#[component]
pub fn FormsSection(handle: AppHandle) -> impl View {
    let form = LocalSignal::new(build_demo_form());
    let submit_status = LocalSignal::new(Option::<(FormBannerTone, String)>::None);
    let initial_notes = handle.peek_state().notes;
    let history = LocalSignal::new(UndoRedoStack::new(initial_notes, 32));
    let cc_number = LocalSignal::new(String::new());
    let cc_exp = LocalSignal::new(String::new());
    let cc_csc = LocalSignal::new(String::new());
    let scratch_code = LocalSignal::new(String::new());

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        Node(
            test_id: "section-forms",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Inputs & Forms", pseudo()),
                subtitle: move || copy(
                    "Typed AutofillHint + InputMode text fields, tri-state Checkbox/Switch toggles, RadioGroup, Slider/RangeSlider, typeahead Select, Tooltip, live FormState sync + cross-field validation, and UndoRedoStack history.",
                    pseudo(),
                ),
                tag: "10 Controls",
            )

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // Left Column: Live FormState Validation + UndoRedoStack + Mobile Autofill
                Node(style: move || responsive_two_col_cell(use_theme().text_scale).flex_col().gap(14.0)) {
                    Card(
                        test_id: "ks-form-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 12.0,
                    ) {
                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::SpaceBetween)
                                .gap(8.0),
                        ) {
                            Text(
                                move || copy("FormState Validation", pseudo()),
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .font_size(theme.typography.title.size)
                                        .line_height_ratio(theme.typography.title.line_height)
                                        .font_weight(700)
                                        .color(theme.text.primary)
                                },
                            )
                            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                                Badge(
                                    label: move || {
                                        form.with(|f| {
                                            if f.is_dirty() {
                                                format!("Dirty ({})", f.dirty_fields().len())
                                            } else {
                                                "Clean".to_owned()
                                            }
                                        })
                                    },
                                    variant: move || {
                                        if form.with(|f| f.is_dirty()) {
                                            BadgeVariant::Warning
                                        } else {
                                            BadgeVariant::Neutral
                                        }
                                    },
                                )
                                Badge(
                                    label: move || {
                                        if form.with(|f| f.is_valid()) {
                                            "Valid"
                                        } else {
                                            "Needs Fix"
                                        }
                                    },
                                    variant: move || {
                                        if form.with(|f| f.is_valid()) {
                                            BadgeVariant::Success
                                        } else {
                                            BadgeVariant::Danger
                                        }
                                    },
                                )
                            }
                        }

                        Input(
                            test_id: "ks-input-email",
                            label: move || Some(copy("Email (AutofillHint::Email / InputMode::Email)", pseudo())),
                            placeholder: "engineer@nv.rs",
                            input_type: "email",
                            required: true,
                            value: move || form.with(|f| f.value::<String>("email").cloned().unwrap_or_default()),
                            error: move || form.with(|f| f.visible_error("email").map(str::to_owned)),
                            autocomplete: AutofillHint::Email,
                            input_mode: InputMode::Email,
                            on_change: move |v: String| {
                                form.with_mut(|f| {
                                    f.set_value("email", v);
                                    f.touch("email");
                                    f.validate_field("email");
                                });
                            },
                            on_blur: move |()| {
                                form.with_mut(|f| {
                                    f.touch("email");
                                });
                            },
                            on_submit: move |_| submit_demo_form(form, submit_status),
                        )

                        Input(
                            test_id: "ks-input-password",
                            label: move || Some(copy("New Password (AutofillHint::NewPassword)", pseudo())),
                            placeholder: "At least 8 characters",
                            required: true,
                            value: move || form.with(|f| f.value::<String>("password").cloned().unwrap_or_default()),
                            error: move || form.with(|f| f.visible_error("password").map(str::to_owned)),
                            secure: true,
                            autocomplete: AutofillHint::NewPassword,
                            on_change: move |v: String| {
                                form.with_mut(|f| {
                                    f.set_value("password", v);
                                    f.touch("password");
                                    f.validate_all();
                                });
                            },
                            on_blur: move |()| {
                                form.with_mut(|f| {
                                    f.touch("password");
                                });
                            },
                            on_submit: move |_| submit_demo_form(form, submit_status),
                        )

                        Input(
                            test_id: "ks-input-confirm",
                            label: move || Some(copy("Confirm Password (Cross-Field Validator)", pseudo())),
                            placeholder: "Repeat password",
                            required: true,
                            value: move || form.with(|f| f.value::<String>("confirm").cloned().unwrap_or_default()),
                            error: move || form.with(|f| f.visible_error("confirm").map(str::to_owned)),
                            secure: true,
                            autocomplete: AutofillHint::NewPassword,
                            on_change: move |v: String| {
                                form.with_mut(|f| {
                                    f.set_value("confirm", v);
                                    f.touch("confirm");
                                    f.validate_all();
                                });
                            },
                            on_blur: move |()| {
                                form.with_mut(|f| {
                                    f.touch("confirm");
                                });
                            },
                            on_submit: move |_| submit_demo_form(form, submit_status),
                        )

                        Input(
                            test_id: "ks-input-otp",
                            label: move || Some(copy("One-Time Code (AutofillHint::OneTimeCode / Numeric / max 6)", pseudo())),
                            placeholder: "6-digit SMS code (optional)",
                            value: move || form.with(|f| f.value::<String>("otp").cloned().unwrap_or_default()),
                            error: move || form.with(|f| f.visible_error("otp").map(str::to_owned)),
                            autocomplete: AutofillHint::OneTimeCode,
                            input_mode: InputMode::Numeric,
                            max_length: 6u16,
                            on_change: move |v: String| {
                                form.with_mut(|f| {
                                    f.set_value("otp", v);
                                    f.touch("otp");
                                    f.validate_field("otp");
                                });
                            },
                            on_blur: move |()| {
                                form.with_mut(|f| {
                                    f.touch("otp");
                                });
                            },
                            on_submit: move |_| submit_demo_form(form, submit_status),
                        )

                        Node(
                            style: TypedStyle::new()
                                .flex_row()
                                .flex_wrap(FlexWrap::Wrap)
                                .gap(8.0)
                                .align_items(FlexAlign::Center),
                        ) {
                            Button(
                                test_id: "ks-form-submit",
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                on_press: move |()| submit_demo_form(form, submit_status),
                            ) {
                                Text(move || copy("Submit Form", pseudo()))
                            }
                            Button(
                                test_id: "ks-form-fill-valid",
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    form.with_mut(|f| {
                                        f.set_value("email", "architect@nv.rs".to_owned());
                                        f.set_value("password", "native-view-2026".to_owned());
                                        f.set_value("confirm", "native-view-2026".to_owned());
                                        f.set_value("otp", "482910".to_owned());
                                        f.validate_all();
                                    });
                                    submit_status.set(Some((
                                        FormBannerTone::Info,
                                        "Populated valid sample credentials.".to_owned(),
                                    )));
                                },
                            ) {
                                Text(move || copy("Fill Sample", pseudo()))
                            }
                            Button(
                                test_id: "ks-form-reset",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    form.with_mut(|f| {
                                        f.reset_to_clean();
                                        f.validate_all();
                                    });
                                    submit_status.set(None);
                                },
                            ) {
                                Text(move || copy("Reset", pseudo()))
                            }
                        }

                        if let Some((tone, msg)) = submit_status.get() {
                            Text(
                                msg,
                                test_id: "ks-form-status",
                                aria: AriaProps::new()
                                    .role(AriaRole::Status)
                                    .live(AriaLive::Polite),
                                style: move || {
                                    let theme = use_theme();
                                    let col = match tone {
                                        FormBannerTone::Success => theme.status.success.text,
                                        FormBannerTone::Error => theme.status.danger.text,
                                        FormBannerTone::Info => theme.text.tertiary,
                                    };
                                    TypedStyle::new()
                                        .font_size(theme.typography.ui.size)
                                        .line_height_ratio(theme.typography.ui.line_height)
                                        .font_weight(if tone == FormBannerTone::Info { 400 } else { 600 })
                                        .color(col)
                                },
                            )
                        }
                    }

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
                                move || copy("UndoRedoStack Editor", pseudo()),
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
                            label: move || Some(copy("Persisted Notes (pushed to UndoRedoStack)", pseudo())),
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
                                Text(move || copy("+ Push Step", pseudo()))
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
                                Text(move || copy("Undo", pseudo()))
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
                                Text(move || copy("Redo", pseudo()))
                            }
                        }
                    }

                    Card(
                        test_id: "ks-mobile-autofill-selection-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Mobile Autofill & Native Selection Handles", pseudo()),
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
                            label: move || Some(copy("Card Number (CcNumber / Numeric)", pseudo())),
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
                                    label: move || Some(copy("Expiry (CcExp)", pseudo())),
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
                                    label: move || Some(copy("Security Code (CcCsc / PIN)", pseudo())),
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
                            label: move || Some(copy("Ephemeral Token (AutofillHint::Off)", pseudo())),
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

                // Right Column: Checkbox + Switch + CoreControls
                Node(style: move || responsive_two_col_cell(use_theme().text_scale).flex_col().gap(14.0)) {
                    Card(
                        test_id: "ks-toggles-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Checkbox & Switch", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Checkbox(
                            test_id: "ks-checkbox-terms",
                            checked: move || CheckboxState::from(handle.read_state().checkbox_terms),
                            label: move || Some(copy("Accept binary ABI contract", pseudo())),
                            on_change: move |v: bool| {
                                handle.update(|st| st.checkbox_terms = v);
                            },
                        )
                        Checkbox(
                            test_id: "ks-checkbox-indeterminate",
                            checked: move || {
                                if handle.read_state().checkbox_indeterminate {
                                    CheckboxState::Indeterminate
                                } else {
                                    CheckboxState::Unchecked
                                }
                            },
                            label: move || Some(copy("Indeterminate partial selection", pseudo())),
                            on_change: move |_| {
                                handle.update(|st| st.checkbox_indeterminate = !st.checkbox_indeterminate);
                            },
                        )
                        Checkbox(
                            checked: CheckboxState::Checked,
                            disabled: true,
                            label: move || Some(copy("Disabled checked option", pseudo())),
                        )
                        Separator()
                        Switch(
                            test_id: "ks-switch-notifications",
                            checked: move || handle.read_state().switch_notifications,
                            label: move || Some(copy("Live hot-reload notifications", pseudo())),
                            on_change: move |v: bool| {
                                handle.update(|st| st.switch_notifications = v);
                            },
                        )
                        Switch(
                            test_id: "ks-switch-telemetry",
                            checked: move || handle.read_state().switch_telemetry,
                            label: move || Some(copy("Frame timing telemetry", pseudo())),
                            on_change: move |v: bool| {
                                handle.update(|st| st.switch_telemetry = v);
                            },
                        )
                    }

                    CoreControlsCard(pseudo: pseudo)
                }
            }
        }
    }
}
