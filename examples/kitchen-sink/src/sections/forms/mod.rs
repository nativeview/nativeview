//! Section 2: Inputs & Forms — `Input` (`AutofillHint` & `InputMode`), tri-state `Checkbox`,
//! `Switch`, `RadioGroup` / `Slider` / `RangeSlider` / `Select` / `Tooltip` (core controls card),
//! live `FormState` validation (sync + cross-field password match + dirty/touched + submit/reset),
//! and `UndoRedoStack` live editor.

pub mod core_controls_card;
pub mod extras;
pub mod native_controls_card;
mod native_controls_rows;
mod native_controls_time_stepper;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, AutofillHint, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Card,
    CardVariant, Checkbox, CheckboxState, FormState, Input, InputMode, Separator, Switch,
};
use nativeview_view::{component, view, AriaProps, View};

use self::core_controls_card::CoreControlsCard;
use self::extras::{MobileAutofillSelectionCard, UndoRedoHistoryCard};
use self::native_controls_card::NativeControlsCard;
use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
use crate::shell::AppHandle;
use crate::state::GallerySection;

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

    let pseudo = move || handle.read_state().pseudo_locale;

    view! {
        Node(
            test_id: "section-forms",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Inputs & Forms", pseudo()),
                subtitle: move || copy(
                    "Typed AutofillHint + InputMode text fields, tri-state Checkbox/Switch toggles, RadioGroup, Slider/RangeSlider, typeahead Select, Tooltip, side-by-side Native OS Controls vs. styled controls, live FormState validation, and UndoRedoStack history.",
                    pseudo(),
                ),
                tag: format!("{} Controls", GallerySection::Forms.badge_count()),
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

                    UndoRedoHistoryCard(handle: handle, pseudo: pseudo)

                    MobileAutofillSelectionCard(pseudo: pseudo)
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

            NativeControlsCard(handle: handle, pseudo: pseudo)
        }
    }
}
