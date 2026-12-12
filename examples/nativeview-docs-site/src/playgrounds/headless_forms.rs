//! Interactive `"headless-forms"` playground demonstrating unstyled compound primitives from
//! `nativeview-primitives`: `Field`, `NumberField`, `PinInput`, `TagInput`, `Dropzone`,
//! `Combobox`, and `SelectionArea`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::primitives::dropzone::{
    DropzoneConfig, DropzoneFile, DropzoneRejectReason, validate_dropzone_files,
};
use nativeview_ui::primitives::selection_area::{
    SelectionArea, SelectionController, SelectionPoint, use_selection_controller,
};
use nativeview_ui::primitives::{combobox, dropzone, field, number_field, pin_input, tag_input};
use nativeview_ui::{Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, use_theme};
use nativeview_view::{AnyView, ChildrenFn, Node, Text, View, component};

pub const HEADLESS_FORMS_SOURCE: &str = r#"use nativeview_reactive::{Callback, LocalSignal};
use nativeview_ui::primitives::{field, number_field, pin_input, tag_input, combobox, dropzone, SelectionArea};
use nativeview_view::{AnyView, ChildrenFn, Text, View, component};

#[component]
pub fn HeadlessFormsDemo() -> impl View {
    let invalid = LocalSignal::new(false);
    let count = LocalSignal::new(25.0_f64);

    field::Root::builder()
        .invalid(move || invalid.get())
        .required(true)
        .children(AnyView::new((
            field::Label::builder().children(AnyView::new(Text("Retry Limit"))).build(),
            field::Control::builder()
                .children(AnyView::new(
                    number_field::Root::builder()
                        .value(move || Some(count.get()))
                        .min(0.0).max(100.0).step(5.0)
                        .on_value_change(Callback::new(move |v: f64| count.set(v)))
                        .children(AnyView::new((
                            number_field::Decrement::builder().children(AnyView::new(Text("-"))).build(),
                            number_field::Input::builder().build(),
                            number_field::Increment::builder().children(AnyView::new(Text("+"))).build(),
                        )))
                        .build(),
                ))
                .build(),
            field::Error::builder().children(ChildrenFn::new(|| Text("Must be <= 50"))).build(),
        )))
        .build()
}"#;

fn card_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::col()
        .width_pct(100.0)
        .min_width_px(0.0)
        .gap(8.0)
        .padding(12.0)
        .radius(8.0)
        .bg(theme.surface.base)
        .border(1.0, theme.border.default)
}

fn chip_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .padding_xy(10.0, 5.0)
        .radius(6.0)
        .bg(theme.surface.subtle)
        .border(1.0, theme.border.default)
        .color(theme.text.primary)
}

fn input_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .min_width_px(120.0)
        .padding_xy(8.0, 5.0)
        .radius(6.0)
        .bg(theme.surface.canvas)
        .border(1.0, theme.border.default)
        .color(theme.text.primary)
}

fn row_wrap(gap: f32) -> TypedStyle {
    TypedStyle::row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .gap(gap)
}

fn heading(label: &'static str) -> AnyView {
    AnyView::new(Text(label).style(move || {
        TypedStyle::new()
            .font_size(13.0)
            .font_weight(600)
            .color(use_theme().text.primary)
    }))
}

fn muted(label: &'static str) -> AnyView {
    AnyView::new(Text(label).style(move || {
        TypedStyle::new()
            .font_size(12.0)
            .color(use_theme().text.secondary)
    }))
}

#[component]
fn TagListSection() -> impl View {
    let ctx = tag_input::use_tag_input();
    Node::new()
        .style(TypedStyle::col().width_pct(100.0).gap(8.0))
        .child(
            Node::new()
                .style(row_wrap(6.0))
                .child(
                    Badge::new(move || {
                        let tags = ctx.map(|c| c.tags()).unwrap_or_default();
                        format!("Tags ({}): {}", tags.len(), tags.join(", "))
                    })
                    .test_id("pg-hf-tag-readout")
                    .variant(BadgeVariant::Accent),
                )
                .child(
                    Button::builder()
                        .test_id("pg-hf-tag-add-skia")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(Callback::new(move |()| {
                            if let Some(c) = ctx {
                                let _ = c.add("skia");
                            }
                        }))
                        .children(AnyView::new(Text("+ Add \"skia\"")))
                        .build(),
                )
                .child(
                    Button::builder()
                        .test_id("pg-hf-tag-pop")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_press(Callback::new(move |()| {
                            if let Some(c) = ctx {
                                let _ = c.pop();
                            }
                        }))
                        .children(AnyView::new(Text("Pop last")))
                        .build(),
                ),
        )
        .child(
            tag_input::TagList::builder()
                .accessibility_label("Selected tags")
                .nv_style(row_wrap(6.0))
                .children(AnyView::new((
                    tag_input::Tag::builder()
                        .value("rust")
                        .children(AnyView::new(
                            tag_input::TagRemove::builder()
                                .test_id("pg-hf-tag-remove-rust")
                                .accessibility_label("Remove rust tag")
                                .nv_style(chip_style)
                                .children(AnyView::new(Text("rust ×")))
                                .build(),
                        ))
                        .build(),
                    tag_input::Input::builder()
                        .test_id("pg-hf-tag-input")
                        .placeholder("Type tag + Enter or comma…")
                        .accessibility_label("Add tag")
                        .nv_style(input_style)
                        .build(),
                )))
                .build(),
        )
}

#[component]
fn SelectionControls() -> impl View {
    let handle = use_selection_controller();
    if let Some(ref h) = handle {
        h.with_mut(|ctrl: &mut SelectionController| {
            ctrl.register_paragraph("p0", "NativeView primitives separate behavior from visuals.");
            ctrl.register_paragraph("p1", "SelectionArea extracts UTF-8 ranges across paragraphs.");
        });
    }
    let copied = LocalSignal::new(String::new());
    let (h_word, h_all, h_clear, h_read) = (handle.clone(), handle.clone(), handle.clone(), handle);

    Node::new()
        .style(TypedStyle::col().width_pct(100.0).gap(6.0))
        .child(Text("NativeView primitives separate behavior from visuals.").style(move || {
            TypedStyle::new().font_size(13.0).color(use_theme().text.primary)
        }))
        .child(muted("SelectionArea extracts UTF-8 ranges across paragraphs."))
        .child(
            Node::new()
                .style(row_wrap(6.0))
                .child(
                    Button::builder()
                        .test_id("pg-hf-sel-word")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(Callback::new(move |()| {
                            if let Some(ref h) = h_word {
                                h.with_mut(|c| c.select_word_at(SelectionPoint::new(0, 12)));
                                copied.set(h.selected_text());
                            }
                        }))
                        .children(AnyView::new(Text("Select Word")))
                        .build(),
                )
                .child(
                    Button::builder()
                        .test_id("pg-hf-sel-all")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .on_press(Callback::new(move |()| {
                            if let Some(ref h) = h_all {
                                h.with_mut(SelectionController::select_all);
                                copied.set(h.selected_text());
                            }
                        }))
                        .children(AnyView::new(Text("Select All")))
                        .build(),
                )
                .child(
                    Button::builder()
                        .test_id("pg-hf-sel-clear")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .on_press(Callback::new(move |()| {
                            if let Some(ref h) = h_clear {
                                h.with_mut(SelectionController::clear);
                            }
                            copied.set(String::new());
                        }))
                        .children(AnyView::new(Text("Clear")))
                        .build(),
                ),
        )
        .child(
            Text(move || {
                let live = h_read
                    .as_ref()
                    .map(nativeview_ui::SelectionHandle::selected_text)
                    .unwrap_or_else(|| copied.get());
                if live.is_empty() {
                    "Selected: (none)".to_owned()
                } else {
                    format!("Selected: {live}")
                }
            })
            .test_id("pg-hf-sel-readout")
            .style(move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary)),
        )
}

fn combo_item(value: &'static str, label: &'static str, tid: &'static str) -> AnyView {
    AnyView::new(
        combobox::Item::builder()
            .value(value)
            .label(label)
            .test_id(tid)
            .nv_style(chip_style)
            .children(ChildrenFn::new(move || Text(label)))
            .build(),
    )
}

#[component]
pub fn HeadlessFormsDemo() -> impl View {
    let field_invalid = LocalSignal::new(false);
    let num_value = LocalSignal::new(25.0_f64);
    let pin_value = LocalSignal::new(String::new());
    let combo_value = LocalSignal::new(Some("skia".to_owned()));
    let drop_status = LocalSignal::new("Drop PDF or image files (max 5 MB)".to_owned());

    let drop_cfg = DropzoneConfig {
        accept: vec!["application/pdf".to_owned(), "image/*".to_owned()],
        max_size_bytes: Some(5_000_000),
        max_files: Some(3),
    };
    let (drop_cfg_valid, drop_cfg_invalid) = (drop_cfg.clone(), drop_cfg.clone());

    let mut pin_slots = Node::new().style(TypedStyle::row().gap(6.0));
    for idx in 0..4usize {
        pin_slots = pin_slots.child(
            pin_input::Slot::builder()
                .index(idx)
                .test_id(format!("pg-hf-pin-slot-{idx}"))
                .nv_style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .width_px(32.0)
                        .height_px(36.0)
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .radius(6.0)
                        .bg(theme.surface.canvas)
                        .border(1.0, theme.border.default)
                        .color(theme.text.primary)
                })
                .build(),
        );
    }

    let field_section = Node::new().style(card_style).child(
        field::Root::builder()
            .test_id("pg-hf-field-root")
            .invalid(move || field_invalid.get())
            .required(true)
            .nv_style(TypedStyle::col().width_pct(100.0).gap(6.0))
            .children(AnyView::new((
                Node::new()
                    .style(row_wrap(8.0).width_pct(100.0).justify_content(FlexJustify::SpaceBetween))
                    .child(field::Label::builder().children(heading("Field + NumberField (0..=100, step 5)")).build())
                    .child(
                        Button::builder()
                            .test_id("pg-hf-field-toggle-invalid")
                            .variant(ButtonVariant::Outline)
                            .size(ButtonSize::Sm)
                            .on_press(Callback::new(move |()| field_invalid.set(!field_invalid.get())))
                            .children(AnyView::new(Text(move || {
                                if field_invalid.get() { "Clear Error" } else { "Mark Invalid" }
                            })))
                            .build(),
                    ),
                field::Control::builder()
                    .test_id("pg-hf-field-control")
                    .children(AnyView::new(
                        number_field::Root::builder()
                            .value(move || Some(num_value.get()))
                            .min(0.0).max(100.0).step(5.0)
                            .on_value_change(Callback::new(move |v: f64| num_value.set(v)))
                            .nv_style(row_wrap(8.0))
                            .children(AnyView::new((
                                number_field::Decrement::builder()
                                    .test_id("pg-hf-num-dec")
                                    .accessibility_label("Decrease value")
                                    .nv_style(chip_style)
                                    .children(AnyView::new(Text("−5")))
                                    .build(),
                                number_field::Input::builder()
                                    .test_id("pg-hf-num-input")
                                    .accessibility_label("Numeric value")
                                    .nv_style(input_style)
                                    .build(),
                                number_field::Increment::builder()
                                    .test_id("pg-hf-num-inc")
                                    .accessibility_label("Increase value")
                                    .nv_style(chip_style)
                                    .children(AnyView::new(Text("+5")))
                                    .build(),
                                Badge::new(move || format!("Value: {:.0}", num_value.get()))
                                    .test_id("pg-hf-num-readout")
                                    .variant(BadgeVariant::Accent),
                            )))
                            .build(),
                    ))
                    .build(),
                field::Description::builder()
                    .children(muted("ArrowUp/ArrowDown, PageUp/PageDown, Home/End, or +/- buttons."))
                    .build(),
                field::Error::builder()
                    .test_id("pg-hf-field-error")
                    .children(ChildrenFn::new(|| {
                        Text("Validation error: value exceeds policy budget.").style(move || {
                            TypedStyle::new().font_size(12.0).color(use_theme().status.danger.text)
                        })
                    }))
                    .build(),
            )))
            .build(),
    );

    let pin_and_combo = Node::new().style(card_style).child(
        Node::new()
            .style(row_wrap(12.0).width_pct(100.0).justify_content(FlexJustify::SpaceBetween))
            .child(
                Node::new()
                    .style(TypedStyle::col().gap(6.0))
                    .child(heading("PinInput (4-digit OTP)"))
                    .child(
                        pin_input::Root::builder()
                            .length(4)
                            .test_id("pg-hf-pin-root")
                            .accessibility_label("Verification code")
                            .on_value_change(Callback::new(move |val: String| pin_value.set(val)))
                            .children(AnyView::new(pin_slots))
                            .build(),
                    )
                    .child(
                        Badge::new(move || {
                            let v = pin_value.get();
                            if v.is_empty() { "PIN: ____".to_owned() } else { format!("PIN: {v}") }
                        })
                        .test_id("pg-hf-pin-readout")
                        .variant(BadgeVariant::Neutral),
                    ),
            )
            .child(
                Node::new()
                    .style(TypedStyle::col().gap(6.0))
                    .child(heading("Combobox (Filterable Host Target)"))
                    .child(
                        combobox::Root::builder()
                            .value(move || Some(combo_value.get()))
                            .on_value_change(Callback::new(move |next: Option<String>| combo_value.set(next)))
                            .children(AnyView::new(
                                Node::new()
                                    .style(TypedStyle::col().gap(6.0))
                                    .child(
                                        Node::new()
                                            .style(row_wrap(6.0))
                                            .child(
                                                combobox::Input::builder()
                                                    .test_id("pg-hf-combo-input")
                                                    .placeholder("Filter host…")
                                                    .accessibility_label("Host backend")
                                                    .nv_style(input_style)
                                                    .build(),
                                            )
                                            .child(
                                                combobox::Trigger::builder()
                                                    .test_id("pg-hf-combo-trigger")
                                                    .accessibility_label("Toggle host list")
                                                    .nv_style(chip_style)
                                                    .children(AnyView::new(Text("▾")))
                                                    .build(),
                                            )
                                            .child(
                                                Badge::new(move || {
                                                    format!(
                                                        "Host: {}",
                                                        combo_value.get().unwrap_or_else(|| "none".to_owned())
                                                    )
                                                })
                                                .test_id("pg-hf-combo-readout")
                                                .variant(BadgeVariant::Accent),
                                            ),
                                    )
                                    .child(
                                        combobox::Content::builder()
                                            .test_id("pg-hf-combo-content")
                                            .nv_style(move || {
                                                let theme = use_theme();
                                                TypedStyle::col()
                                                    .gap(4.0)
                                                    .padding(6.0)
                                                    .radius(8.0)
                                                    .bg(theme.surface.overlay)
                                                    .border(1.0, theme.border.default)
                                            })
                                            .children(ChildrenFn::new(|| {
                                                (
                                                    combo_item("web", "Web DOM", "pg-hf-combo-item-web"),
                                                    combo_item("skia", "Skia Desktop", "pg-hf-combo-item-skia"),
                                                    combo_item("apple", "Apple AppKit / UIKit", "pg-hf-combo-item-apple"),
                                                    combobox::Empty::builder()
                                                        .children(ChildrenFn::new(|| Text("No matching host")))
                                                        .build(),
                                                )
                                            }))
                                            .build(),
                                    ),
                            ))
                            .build(),
                    ),
            ),
    );

    let tags_section = Node::new().style(card_style).child(
        tag_input::Root::builder()
            .default_value(vec!["rust".to_owned(), "wasm".to_owned()])
            .max_tags(Some(6))
            .test_id("pg-hf-tag-root")
            .accessibility_label("Target tags")
            .children(AnyView::new(TagListSection::new()))
            .build(),
    );

    let drop_and_selection = Node::new()
        .style(card_style)
        .child(
            dropzone::Root::builder()
                .test_id("pg-hf-dropzone-root")
                .config(drop_cfg)
                .accessibility_label("Upload files")
                .on_drop(Callback::new(move |files: Vec<DropzoneFile>| {
                    let names: Vec<String> = files.into_iter().map(|f| f.name).collect();
                    drop_status.set(format!("Accepted: {}", names.join(", ")));
                }))
                .on_reject(Callback::new(
                    move |rejected: Vec<(DropzoneFile, DropzoneRejectReason)>| {
                        if let Some((file, reason)) = rejected.first() {
                            drop_status.set(format!("Rejected {}: {:?}", file.name, reason));
                        }
                    },
                ))
                .nv_style(move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .gap(8.0)
                        .padding(10.0)
                        .radius(8.0)
                        .bg(theme.surface.subtle)
                        .border(1.0, theme.border.default)
                })
                .children(AnyView::new(
                    Node::new()
                        .style(TypedStyle::col().gap(6.0))
                        .child(Text(move || drop_status.get()).test_id("pg-hf-drop-status").style(move || {
                            TypedStyle::new().font_size(12.0).color(use_theme().text.primary)
                        }))
                        .child(
                            Node::new()
                                .style(row_wrap(6.0))
                                .child(
                                    Button::builder()
                                        .test_id("pg-hf-drop-valid")
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .on_press(Callback::new(move |()| {
                                            let (ok, _) = validate_dropzone_files(
                                                vec![DropzoneFile {
                                                    name: "spec.pdf".to_owned(),
                                                    mime_type: "application/pdf".to_owned(),
                                                    size_bytes: 128_000,
                                                }],
                                                &drop_cfg_valid,
                                            );
                                            let names: Vec<String> = ok.into_iter().map(|f| f.name).collect();
                                            drop_status.set(format!("Accepted: {}", names.join(", ")));
                                        }))
                                        .children(AnyView::new(Text("Simulate Valid PDF")))
                                        .build(),
                                )
                                .child(
                                    Button::builder()
                                        .test_id("pg-hf-drop-invalid")
                                        .variant(ButtonVariant::Outline)
                                        .size(ButtonSize::Sm)
                                        .on_press(Callback::new(move |()| {
                                            let (_, rej) = validate_dropzone_files(
                                                vec![DropzoneFile {
                                                    name: "archive.zip".to_owned(),
                                                    mime_type: "application/zip".to_owned(),
                                                    size_bytes: 64_000,
                                                }],
                                                &drop_cfg_invalid,
                                            );
                                            if let Some((file, reason)) = rej.first() {
                                                drop_status.set(format!("Rejected {}: {:?}", file.name, reason));
                                            }
                                        }))
                                        .children(AnyView::new(Text("Simulate Invalid ZIP")))
                                        .build(),
                                ),
                        ),
                ))
                .build(),
        )
        .child(
            SelectionArea::builder()
                .test_id("pg-hf-selection-area")
                .children(AnyView::new(SelectionControls::new()))
                .build(),
        );

    Node::new()
        .test_id("pg-hf-root")
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(10.0))
        .child(field_section)
        .child(pin_and_combo)
        .child(tags_section)
        .child(drop_and_selection)
}
