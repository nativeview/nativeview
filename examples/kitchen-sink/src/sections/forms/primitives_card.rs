//! Headless Form Primitives showcase card (`nativeview_ui::primitives::{field, number_field,
//! pin_input, tag_input, combobox, dropzone}`) for Kitchen Sink (`FormsSection`).

use nativeview_abi::FlexAlign;
use nativeview_reactive::{Callback, LocalSignal, Memo};
use nativeview_style::{PendingStylePatch, TypedStyle};
use nativeview_tables::tables::{DragAcceptMask, DropEffect};
use nativeview_tables::StylePatchExt;
use nativeview_ui::primitives::{combobox, dropzone, field, number_field, pin_input, tag_input};
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Input, Orientation,
    ScaledRow, Separator, Switch,
};
use nativeview_view::{component, view, AnyView, ChildrenFn, Prop, Text, View};

use crate::i18n_copy::copy;
use crate::sections::{responsive_two_col, responsive_two_col_cell, DemoStage};

const LAYER_CHOICES: [(&str, &str); 5] = [
    ("primitives", "Layer 1: nativeview-primitives (Headless)"),
    ("recipes", "Layer 2: nativeview-ui (recipe! + UiProvider)"),
    ("tokens", "Layer 3: OKLCH Theme & ThemePresetCode"),
    ("context-menu", "Module: nv.context_menu (Adaptive Native/Custom)"),
    ("selection", "Primitive: SelectionArea (Cross-Paragraph)"),
];

/// Interactive showcase exercising every headless form primitive from `nativeview-primitives`.
#[component]
pub fn HeadlessFormPrimitivesCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();

    // 1. Field (required + live Error)
    let handle_name = LocalSignal::new(String::new());
    let field_touched = LocalSignal::new(false);
    let field_invalid = move || {
        field_touched.get()
            && handle_name.with(|v| {
                let t = v.trim();
                t.len() < 3 || t.contains(' ')
            })
    };

    // 2. NumberField (editable + ScrubArea)
    let num_val = LocalSignal::new(24.0f64);

    // 3. PinInput (6-digit OTP entry)
    let pin_val = LocalSignal::new(String::new());
    let pin_completed = LocalSignal::new(String::new());
    let pin_masked = LocalSignal::new(false);

    // 4. TagInput (Enter / comma / Backspace)
    let tags_mirror = LocalSignal::new(vec![
        "rust".to_owned(),
        "oklch".to_owned(),
        "primitives".to_owned(),
    ]);

    // 5. Headless Combobox
    let combo_selected = LocalSignal::new(Some("primitives".to_owned()));
    let combo_open = LocalSignal::new(false);

    // 6. Dropzone (nv.drag_drop + DropzoneConfig)
    let drop_cfg = dropzone::DropzoneConfig {
        accept: vec!["image/*".to_owned(), ".pdf".to_owned()],
        max_size_bytes: Some(2 * 1024 * 1024),
        max_files: Some(3),
    };
    let drop_accepted = LocalSignal::new(Vec::<String>::new());
    let drop_rejected = LocalSignal::new(Vec::<String>::new());
    let drop_cfg_sim = drop_cfg.clone();

    view! {
        DemoStage(
            test_id: "ks-headless-form-primitives-card",
            title: move || Some(copy("Headless Form Primitives (nativeview-primitives)", pseudo.get())),
            description: move || Some(copy(
                "Unstyled ARIA-wired compound primitives: Field, NumberField + ScrubArea, PinInput (OTP), TagInput, Combobox, and Dropzone (nv.drag_drop).",
                pseudo.get(),
            )),
        ) {
            // Row 1: Field + NumberField
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // 1. Field (required + Error)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("Field (required + Error)", class: "text-sm font-semibold text-foreground")
                            Badge(
                                test_id: "ks-prim-field-status",
                                label: move || {
                                    if field_invalid() {
                                        "Invalid"
                                    } else if handle_name.with(|v| v.trim().len() >= 3 && !v.contains(' ')) {
                                        "Valid"
                                    } else {
                                        "Required"
                                    }
                                },
                                variant: move || {
                                    if field_invalid() {
                                        BadgeVariant::Danger
                                    } else if handle_name.with(|v| v.trim().len() >= 3 && !v.contains(' ')) {
                                        BadgeVariant::Success
                                    } else {
                                        BadgeVariant::Neutral
                                    }
                                },
                            )
                        }
                        field::Root(
                            id: "ks-prim-workspace-handle",
                            test_id: "ks-prim-field",
                            required: true,
                            invalid: field_invalid,
                            class: "w-full flex-col gap-1.5",
                        ) {
                            field::Label(
                                test_id: "ks-prim-field-label",
                                class: "text-xs font-semibold text-foreground",
                            ) {
                                Text("Workspace Slug *")
                            }
                            field::Control(
                                test_id: "ks-prim-field-control",
                                class: "w-full",
                            ) {
                                Input(
                                    test_id: "ks-prim-field-input",
                                    value: handle_name,
                                    placeholder: "e.g. design-system (min 3 chars, no spaces)",
                                    accessibility_label: "Workspace Slug",
                                    on_change: move |next: String| {
                                        field_touched.set(true);
                                        handle_name.set(next);
                                    },
                                    on_blur: move |()| field_touched.set(true),
                                )
                            }
                            field::Description(
                                test_id: "ks-prim-field-desc",
                                class: "text-xs text-muted-foreground",
                            ) {
                                Text("Wires aria-labelledby, aria-describedby, aria-required, and aria-invalid automatically.")
                            }
                            field::Error(
                                test_id: "ks-prim-field-error",
                                class: "text-xs font-semibold text-destructive",
                                children: ChildrenFn::new(|| {
                                    AnyView::new(Text("Slug must be at least 3 characters with no spaces."))
                                }),
                            )
                        }
                        Node(class: "flex-row flex-wrap gap-1.5") {
                            Button(
                                test_id: "ks-prim-field-validate",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| field_touched.set(true),
                            ) {
                                Text("Validate")
                            }
                            Button(
                                test_id: "ks-prim-field-fill",
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    handle_name.set("nv-design-system".to_owned());
                                    field_touched.set(true);
                                },
                            ) {
                                Text("Fill Valid")
                            }
                        }
                    }
                }

                // 2. NumberField (editable + ScrubArea)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("NumberField + ScrubArea", class: "text-sm font-semibold text-foreground")
                            Badge(
                                test_id: "ks-prim-number-readout",
                                label: move || format!("Value: {:.0} px", num_val.get()),
                                variant: BadgeVariant::Accent,
                            )
                        }
                        number_field::Root(
                            test_id: "ks-prim-number-field",
                            value: num_val,
                            min: 0.0,
                            max: 100.0,
                            step: 1.0,
                            large_step: 10.0,
                            precision: 0usize,
                            accessibility_label: "Corner radius pixels",
                            on_value_change: Callback::new(move |next: f64| num_val.set(next)),
                            class: "w-full flex-col gap-2",
                        ) {
                            number_field::ScrubArea(
                                test_id: "ks-prim-number-scrub",
                                pixels_per_step: 4.0,
                                direction: Orientation::Horizontal,
                                class: "w-full flex-row items-center justify-between px-2.5 py-1.5 rounded-md bg-subtle border border-border",
                            ) {
                                Text(
                                    "↔ Scrub Label Horizontally (0–100)",
                                    class: "text-xs font-medium text-foreground select-none",
                                )
                                Text(
                                    "Arrow / PgUp / Home / End",
                                    class: "text-xs text-muted-foreground select-none",
                                )
                            }
                            Node(class: "flex-row items-center gap-2") {
                                number_field::Decrement(
                                    test_id: "ks-prim-number-dec",
                                    accessibility_label: "Decrement radius",
                                    class: "px-3 py-1.5 rounded-md bg-subtle border border-border cursor-pointer",
                                ) {
                                    Text("−", class: "text-sm font-bold text-foreground")
                                }
                                number_field::Input(
                                    test_id: "ks-prim-number-input",
                                    placeholder: "0..100",
                                    accessibility_label: "Numeric radius input",
                                    class: "grow min-w-0 px-2.5 py-1.5 rounded-md bg-background border border-border text-sm font-mono text-foreground",
                                )
                                number_field::Increment(
                                    test_id: "ks-prim-number-inc",
                                    accessibility_label: "Increment radius",
                                    class: "px-3 py-1.5 rounded-md bg-subtle border border-border cursor-pointer",
                                ) {
                                    Text("+", class: "text-sm font-bold text-foreground")
                                }
                            }
                        }
                    }
                }
            }

            // Row 2: PinInput (OTP) + TagInput
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // 3. PinInput (OTP entry)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("PinInput (6-Digit OTP)", class: "text-sm font-semibold text-foreground")
                            Badge(
                                test_id: "ks-prim-pin-status",
                                label: move || {
                                    let done = pin_completed.get();
                                    if !done.is_empty() {
                                        format!("Complete: {done}")
                                    } else {
                                        let v = pin_val.get();
                                        format!("{}/6 digits", v.chars().count())
                                    }
                                },
                                variant: move || {
                                    if pin_completed.with(|s| !s.is_empty()) {
                                        BadgeVariant::Success
                                    } else {
                                        BadgeVariant::Neutral
                                    }
                                },
                            )
                        }
                        Text(
                            "Single overlay nv.text_input with AutofillHint::OneTimeCode and paste splitting.",
                            class: "text-xs text-muted-foreground",
                        )
                        if pin_masked.get() {
                            PinSlotsView(
                                mask: true,
                                on_change: move |v: String| {
                                    pin_val.set(v);
                                    pin_completed.set(String::new());
                                },
                                on_complete: move |code: String| pin_completed.set(code),
                            )
                        } else {
                            PinSlotsView(
                                mask: false,
                                on_change: move |v: String| {
                                    pin_val.set(v);
                                    pin_completed.set(String::new());
                                },
                                on_complete: move |code: String| pin_completed.set(code),
                            )
                        }
                        Switch(
                            test_id: "ks-prim-pin-mask",
                            checked: pin_masked,
                            label: "Mask PIN characters",
                            on_change: move |next: bool| {
                                pin_val.set(String::new());
                                pin_completed.set(String::new());
                                pin_masked.set(next);
                            },
                        )
                    }
                }

                // 4. TagInput (Enter / comma / Backspace)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("TagInput (Enter / Comma / Backspace)", class: "text-sm font-semibold text-foreground")
                            Badge(
                                test_id: "ks-prim-tags-count",
                                label: move || format!("{} tags", tags_mirror.with(Vec::len)),
                                variant: BadgeVariant::Accent,
                            )
                        }
                        tag_input::Root(
                            test_id: "ks-prim-tags",
                            default_value: vec![
                                "rust".to_owned(),
                                "oklch".to_owned(),
                                "primitives".to_owned(),
                            ],
                            max_tags: Some(8),
                            accessibility_label: "Design system tags",
                            on_value_change: Callback::new(move |next: Vec<String>| {
                                tags_mirror.set(next);
                            }),
                            class: "w-full flex-col gap-2",
                        ) {
                            TagInputInner(tags_mirror: tags_mirror)
                        }
                    }
                }
            }

            // Row 3: Headless Combobox + Dropzone
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // 5. Headless Combobox
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("Headless Combobox", class: "text-sm font-semibold text-foreground")
                            Badge(
                                test_id: "ks-prim-combobox-value",
                                label: move || {
                                    combo_selected
                                        .get()
                                        .unwrap_or_else(|| "None".to_owned())
                                },
                                variant: BadgeVariant::Accent,
                            )
                        }
                        combobox::Root(
                            id: "ks-prim-combo",
                            value: combo_selected,
                            open: combo_open,
                            on_value_change: Callback::new(move |v: Option<String>| {
                                combo_selected.set(v);
                            }),
                            on_open_change: Callback::new(move |o: bool| {
                                combo_open.set(o);
                            }),
                        ) {
                            Node(class: "w-full flex-col gap-1.5") {
                                Node(class: "w-full flex-row items-center gap-1.5") {
                                    combobox::Input(
                                        test_id: "ks-prim-combobox-input",
                                        placeholder: "Filter architecture layers...",
                                        accessibility_label: "Filter design system layer",
                                        class: "grow min-w-0 px-2.5 py-1.5 rounded-md bg-background border border-border text-sm text-foreground",
                                    )
                                    combobox::Trigger(
                                        test_id: "ks-prim-combobox-trigger",
                                        accessibility_label: "Toggle combobox options",
                                        class: "px-2.5 py-1.5 rounded-md bg-subtle border border-border cursor-pointer",
                                    ) {
                                        Text(
                                            move || if combo_open.get() { "▲" } else { "▼" },
                                            class: "text-xs text-foreground",
                                        )
                                    }
                                }
                                combobox::Content(
                                    test_id: "ks-prim-combobox-content",
                                    class: "w-full flex-col gap-0.5 p-1 rounded-md bg-background border border-border shadow-md",
                                    children: ChildrenFn::new(move || {
                                        AnyView::new(view! {
                                            for &(val, label) in &LAYER_CHOICES {
                                                combobox::Item(
                                                    value: val,
                                                    label: label,
                                                    test_id: format!("ks-prim-combobox-item-{val}"),
                                                    class: "w-full px-2.5 py-1.5 rounded-sm cursor-pointer hover:bg-subtle",
                                                    children: ChildrenFn::new(move || {
                                                        AnyView::new(view! {
                                                            Text(label, class: "text-xs text-foreground")
                                                        })
                                                    }),
                                                )
                                            }
                                            combobox::Empty(
                                                test_id: "ks-prim-combobox-empty",
                                                class: "px-2.5 py-2",
                                                children: ChildrenFn::new(|| {
                                                    AnyView::new(view! {
                                                        Text(
                                                            "No matching layer",
                                                            class: "text-xs text-muted-foreground",
                                                        )
                                                    })
                                                }),
                                            )
                                        })
                                    }),
                                )
                            }
                        }
                    }
                }

                // 6. Dropzone (nv.drag_drop + DropzoneConfig)
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Node(class: "w-full flex-col gap-2.5 p-3.5 rounded-lg bg-surface border border-border") {
                        ScaledRow(justify: "space-between", align: "center") {
                            Text("Dropzone (nv.drag_drop + DropzoneConfig)", class: "text-sm font-semibold text-foreground")
                            Button(
                                test_id: "ks-prim-dropzone-sim",
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                on_press: move |()| {
                                    let sample = vec![
                                        dropzone::DropzoneFile {
                                            name: "tokens.png".to_owned(),
                                            mime_type: "image/png".to_owned(),
                                            size_bytes: 24_500,
                                        },
                                        dropzone::DropzoneFile {
                                            name: "spec.pdf".to_owned(),
                                            mime_type: "application/pdf".to_owned(),
                                            size_bytes: 180_000,
                                        },
                                        dropzone::DropzoneFile {
                                            name: "archive.zip".to_owned(),
                                            mime_type: "application/zip".to_owned(),
                                            size_bytes: 40_000,
                                        },
                                    ];
                                    let (ok, bad) = dropzone::validate_dropzone_files(sample, &drop_cfg_sim);
                                    drop_accepted.set(ok.into_iter().map(|f| f.name).collect());
                                    drop_rejected.set(
                                        bad.into_iter()
                                            .map(|(f, r)| format!("{} ({r:?})", f.name))
                                            .collect(),
                                    );
                                },
                            ) {
                                Text("Simulate Drop")
                            }
                        }
                        dropzone::Root(
                            test_id: "ks-prim-dropzone",
                            accept: DragAcceptMask::FILES,
                            drop_effect: DropEffect::Copy,
                            config: drop_cfg,
                            accessibility_label: "Upload images or PDF up to 2 MB",
                            drag_over_style: move || {
                                let t = use_theme();
                                Some(
                                    PendingStylePatch::new()
                                        .bg(t.status.accent.subtle)
                                        .border(2.0, t.status.accent.solid),
                                )
                            },
                            nv_style: move || {
                                let t = use_theme();
                                Some(
                                    TypedStyle::new()
                                        .width_pct(100.0)
                                        .flex_col()
                                        .align_items(FlexAlign::Center)
                                        .gap(4.0)
                                        .padding(14.0)
                                        .radius(8.0)
                                        .bg(t.surface.base)
                                        .border(1.0, t.border.default),
                                )
                            },
                            on_drop: Callback::new(move |files: Vec<dropzone::DropzoneFile>| {
                                drop_accepted.set(files.into_iter().map(|f| f.name).collect());
                            }),
                            on_reject: Callback::new(
                                move |bad: Vec<(dropzone::DropzoneFile, dropzone::DropzoneRejectReason)>| {
                                    drop_rejected.set(
                                        bad.into_iter()
                                            .map(|(f, r)| format!("{} ({r:?})", f.name))
                                            .collect(),
                                    );
                                },
                            ),
                        ) {
                            DropzoneInnerStatus()
                        }
                        Text(
                            move || {
                                let acc = drop_accepted.with(|v| {
                                    if v.is_empty() { "none".to_owned() } else { v.join(", ") }
                                });
                                let rej = drop_rejected.with(|v| {
                                    if v.is_empty() { "none".to_owned() } else { v.join(", ") }
                                });
                                format!("Accepted: [{acc}] · Rejected: [{rej}]")
                            },
                            test_id: "ks-prim-dropzone-status",
                            class: "text-xs text-muted-foreground",
                        )
                    }
                }
            }
        }
    }
}

#[component]
fn PinSlotsView(
    mask: bool,
    #[prop(into)] on_change: Callback<String>,
    #[prop(into)] on_complete: Callback<String>,
) -> impl View {
    view! {
        pin_input::Root(
            test_id: "ks-prim-pin",
            length: 6usize,
            numeric_only: true,
            mask: mask,
            accessibility_label: "Six-digit verification code",
            on_value_change: on_change,
            on_complete: on_complete,
            class: "flex-row flex-wrap items-center gap-2",
        ) {
            for idx in 0..6usize {
                pin_input::Slot(
                    index: idx,
                    test_id: format!("ks-prim-pin-slot-{idx}"),
                    class: "w-9 h-10 items-center justify-center rounded-md bg-background border border-border text-sm font-mono font-bold text-foreground",
                )
            }
        }
    }
}

#[component]
fn TagInputInner(tags_mirror: LocalSignal<Vec<String>>) -> impl View {
    let ctx = tag_input::use_tag_input();
    let tags_memo = Memo::new(move || tags_mirror.get());

    view! {
        Node(class: "w-full flex-col gap-2") {
            tag_input::TagList(
                test_id: "ks-prim-tags-list",
                accessibility_label: "Selected tags",
                class: "w-full flex-row flex-wrap items-center gap-1.5",
            ) {
                for tag_sig in tags_memo key |t| t.clone() {
                    tag_input::Tag(
                        value: tag_sig.peek(),
                        test_id: format!("ks-prim-tag-{}", tag_sig.peek()),
                        class: "flex-row items-center gap-1 px-2 py-0.5 rounded-full bg-subtle border border-border",
                    ) {
                        Text(move || tag_sig.get(), class: "text-xs font-medium text-foreground")
                        tag_input::TagRemove(
                            value: tag_sig.peek(),
                            test_id: format!("ks-prim-tag-remove-{}", tag_sig.peek()),
                            accessibility_label: format!("Remove {}", tag_sig.peek()),
                            class: "px-1 cursor-pointer",
                        ) {
                            Text("×", class: "text-xs font-bold text-muted-foreground")
                        }
                    }
                }
            }
            tag_input::Input(
                test_id: "ks-prim-tags-input",
                commit_on_comma: true,
                placeholder: "Type tag and press Enter or comma...",
                accessibility_label: "Add tag",
                class: "w-full px-2.5 py-1.5 rounded-md bg-background border border-border text-sm text-foreground",
            )
            Separator(margin: 0.0)
            Node(class: "flex-row flex-wrap gap-1.5") {
                Button(
                    test_id: "ks-prim-tags-add-sample",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if let Some(c) = ctx {
                            let _ = c.add("a11y");
                        }
                    },
                ) {
                    Text("+ Add \"a11y\"")
                }
                Button(
                    test_id: "ks-prim-tags-pop",
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if let Some(c) = ctx {
                            let _ = c.pop();
                        }
                    },
                ) {
                    Text("Pop Last")
                }
            }
        }
    }
}

#[component]
fn DropzoneInnerStatus() -> impl View {
    let dz = dropzone::use_dropzone();
    view! {
        Text(
            move || {
                if dz.is_some_and(|d| d.is_drag_active()) {
                    "Release to validate dropped files"
                } else {
                    "Drop image/* or .pdf files (max 3 files, 2 MB each)"
                }
            },
            class: "text-xs font-semibold text-foreground",
        )
        Text(
            "Wired to nv.drag_drop + declarative :drag-over style rule.",
            class: "text-xs text-muted-foreground",
        )
    }
}
