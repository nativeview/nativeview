//! Section 3: Selection & Dates — searchable single/multi `Combobox`, locale-aware `DatePicker`
//! and `DateRangePicker` bound to the topbar `nativeview-i18n` locale switcher, cross-paragraph
//! `SelectionArea` demo, plus live ICU readout.

mod filter_strip;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::{Callback, LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_selection_controller, use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    Combobox, ComboboxOption, DatePicker, DateRange, DateRangePicker, ScaledRow,
    SelectableParagraph, SelectionArea, SelectionController, SelectionPoint, Separator, Switch,
};
use nativeview_view::{component, view, Prop, TextProp, View};

use crate::i18n_copy::{compute_locale_readout, copy};
use crate::sections::{responsive_two_col, responsive_two_col_cell, DemoStage, SectionHeader};
use crate::shell::AppHandle;
use crate::state::SHOWCASE_DATE;

fn runtime_options() -> Vec<ComboboxOption> {
    vec![
        ComboboxOption::new("rust", "Rust (Native + WASM)"),
        ComboboxOption::new("swift", "SwiftUI / AppKit Host"),
        ComboboxOption::new("kotlin", "Jetpack Compose Host"),
        ComboboxOption::new("win32", "Windows Direct3D12 / RNW"),
        ComboboxOption::new("flutter", "Flutter Canvas Plugin"),
    ]
}

fn engine_module_options() -> Vec<ComboboxOption> {
    vec![
        ComboboxOption::new("taffy", "Taffy Flexbox Layout"),
        ComboboxOption::new("skia", "Skia GPU Backend"),
        ComboboxOption::new("web", "Web DOM + SSR Backend"),
        ComboboxOption::new("i18n", "nativeview-i18n Platform ICU"),
        ComboboxOption::new("router", "nativeview-router Deep Links"),
        ComboboxOption::new("wire", "nativeview-wire QUIC / WebTransport"),
    ]
}

#[component]
pub fn SelectionSection(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let multi_tags = Memo::new(move || handle.read_state().combobox_multi);
    let readout = Memo::new(move || {
        let snap = handle.read_state();
        let active_date = snap
            .selected_date
            .unwrap_or(SHOWCASE_DATE);
        compute_locale_readout(snap.locale, active_date, snap.counter)
    });

    view! {
        Node(
            test_id: "section-selection",
            style: TypedStyle::new().width_pct(100.0).flex_col().gap(16.0),
        ) {
            SectionHeader(
                title: move || copy("Selection & Dates", pseudo()),
                subtitle: move || copy(
                    "Searchable single & multi-select Combobox plus locale-aware DatePicker, DateRangePicker, and live nativeview-i18n ICU formatting.",
                    pseudo(),
                ),
                tag: move || format!("Locale: {}", handle.read_state().locale.tag()),
            )

            // Combobox Single + Multi
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-combobox-single-card",
                        title: move || Some(copy("Single-Select Combobox", pseudo())),
                    ) {
                        Combobox(
                            test_id: "ks-combobox-single",
                            options: runtime_options(),
                            selected: move || {
                                let single = handle.read_state().combobox_single;
                                if single.is_empty() {
                                    Vec::new()
                                } else {
                                    vec![single]
                                }
                            },
                            multi: false,
                            label: move || Some(copy("Target Host Runtime", pseudo())),
                            placeholder: move || Some(copy("Search runtimes...", pseudo())),
                            on_change: move |vals: Vec<String>| {
                                let chosen = vals.into_iter().next().unwrap_or_default();
                                handle.update(|st| st.combobox_single = chosen);
                            },
                        )
                        Text(
                            move || format!("Selected runtime: {}", handle.read_state().combobox_single),
                            test_id: "ks-combobox-single-value",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-combobox-multi-card",
                        title: move || Some(copy("Multi-Select Combobox (Tags)", pseudo())),
                    ) {
                        Combobox(
                            test_id: "ks-combobox-multi",
                            options: engine_module_options(),
                            selected: move || handle.read_state().combobox_multi,
                            multi: true,
                            label: move || Some(copy("Enabled NV Modules", pseudo())),
                            placeholder: move || Some(copy("Filter engine modules...", pseudo())),
                            on_change: move |vals: Vec<String>| {
                                handle.update(|st| st.combobox_multi = vals);
                            },
                        )
                        Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            for tag in multi_tags key |t| t.clone() {
                                Badge(
                                    label: move || tag.get(),
                                    variant: BadgeVariant::Accent,
                                )
                            }
                        }
                    }
                }
            }

            // Locale-Aware DatePicker + DateRangePicker
            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-datepicker-card",
                        title: move || Some(copy("Locale-Aware DatePicker", pseudo())),
                        description: move || Some(handle.read_state().locale.week_note().to_owned()),
                    ) {
                        DatePicker(
                            test_id: "ks-date-picker",
                            value: move || handle.read_state().selected_date,
                            locale: move || handle.read_state().locale.locale_id(),
                            today: Some(SHOWCASE_DATE),
                            label: move || Some(copy("Release Date", pseudo())),
                            on_change: move |next: Option<CalendarDate>| {
                                handle.update(|st| st.selected_date = next);
                            },
                        )
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    DemoStage(
                        test_id: "ks-daterange-card",
                        title: move || Some(copy("Locale-Aware DateRangePicker", pseudo())),
                        description: "Automatically flips week start & direction per locale",
                    ) {
                        DateRangePicker(
                            test_id: "ks-date-range-picker",
                            value: move || handle.read_state().selected_range,
                            locale: move || handle.read_state().locale.locale_id(),
                            today: Some(SHOWCASE_DATE),
                            label: move || Some(copy("Sprint Window", pseudo())),
                            on_change: move |next: Option<DateRange>| {
                                handle.update(|st| st.selected_range = next);
                            },
                        )
                    }
                }
            }

            // Composed Horizontal Filter Strip Showcase
            filter_strip::FilterStripCard(pseudo: pseudo)

            // Cross-Paragraph SelectionArea Showcase
            CrossParagraphSelectionCard(pseudo: pseudo)

            // Live nativeview-i18n ICU Readout
            DemoStage(
                test_id: "ks-i18n-readout",
                title: move || Some(copy("Live nativeview-i18n ICU Readout", pseudo())),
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
                        move || copy("Switch Locale in the Workbench popover to inspect ICU formatting.", pseudo()),
                        class: "text-xs text-muted-foreground",
                    )
                    Badge(
                        label: move || {
                            readout.with(|r| format!("{} · {}", r.canonical_tag, r.direction_label))
                        },
                        variant: BadgeVariant::Accent,
                    )
                }
                Separator(margin: 0.0)
                Node(
                    style: TypedStyle::new()
                        .flex_row()
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(10.0)
                        .width_pct(100.0),
                ) {
                    ReadoutTile(
                        label: "First Day of Week",
                        value: move || readout.with(|r| r.first_weekday.to_owned()),
                    )
                    ReadoutTile(
                        label: "Date (Short / Medium / Long)",
                        value: move || {
                            readout.with(|r| {
                                format!("{} · {} · {}", r.date_short, r.date_medium, r.date_long)
                            })
                        },
                    )
                    ReadoutTile(
                        label: "Currency",
                        value: move || readout.with(|r| r.currency_formatted.clone()),
                    )
                    ReadoutTile(
                        label: "Decimal Grouping",
                        value: move || readout.with(|r| r.number_formatted.clone()),
                    )
                    ReadoutTile(
                        label: "Relative Time",
                        value: move || {
                            readout.with(|r| format!("{} / {}", r.relative_past, r.relative_future))
                        },
                    )
                    ReadoutTile(
                        label: "CLDR Plural (Counter)",
                        value: move || readout.with(|r| r.plural_label.clone()),
                    )
                }
            }
        }
    }
}

#[component]
fn ReadoutTile(label: &'static str, value: TextProp) -> impl View {
    view! {
        Node(style: move || {
            let theme = use_theme();
            TypedStyle::new()
                .flex_grow(1.0)
                .flex_basis_px(210.0)
                .max_width_pct(100.0)
                .min_width_px(0.0)
                .padding(10.0)
                .radius(8.0)
                .bg(theme.surface.base)
                .border(1.0, theme.border.subtle)
                .gap(4.0)
        }) {
            Text(
                label,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .line_height_ratio(theme.typography.caption.line_height)
                        .font_weight(600)
                        .color(theme.text.tertiary)
                },
            )
            Text(
                value,
                style: move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.ui.size)
                        .line_height_ratio(theme.typography.ui.line_height)
                        .font_weight(700)
                        .color(theme.text.primary)
                },
            )
        }
    }
}

const SELECTION_PARAGRAPHS: [(&str, &str); 3] = [
    (
        "sel-p0",
        "NativeView renders one flat NvSceneView across Web, Skia, Apple, Android, Windows, GTK4, Qt 6, and Flutter.",
    ),
    (
        "sel-p1",
        "SelectionArea enables cross-paragraph text selection, word double-click, paragraph triple-click, and Cmd/Ctrl+A/C.",
    ),
    (
        "sel-p2",
        "The pure-Rust SelectionController normalizes anchor/focus endpoints and extracts multi-paragraph UTF-8 text cleanly.",
    ),
];

#[component]
fn CrossParagraphSelectionCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let selection_disabled = LocalSignal::new(false);
    let last_copied = LocalSignal::new("Press Cmd/Ctrl+C inside SelectionArea to copy.".to_owned());

    view! {
        DemoStage(
            test_id: "ks-selection-area-card",
            title: move || Some(copy("Cross-Paragraph Selection (SelectionArea)", pseudo.get())),
            description: move || Some(copy(
                "Drag across multiple paragraphs or use keyboard shortcuts (Cmd/Ctrl+A, Cmd/Ctrl+C, Escape) backed by SelectionController.",
                pseudo.get(),
            )),
        ) {
            ScaledRow(justify: "space-between", align: "center") {
                Switch(
                    test_id: "ks-selection-disable-toggle",
                    checked: selection_disabled,
                    label: "Disable selection (UserSelect::None)",
                    on_change: move |next: bool| selection_disabled.set(next),
                )
                Badge(
                    test_id: "ks-selection-mode-badge",
                    label: move || {
                        if selection_disabled.get() {
                            "UserSelect::None"
                        } else {
                            "UserSelect::Text"
                        }
                    },
                    variant: move || {
                        if selection_disabled.get() {
                            BadgeVariant::Warning
                        } else {
                            BadgeVariant::Success
                        }
                    },
                )
            }

            SelectionArea(
                test_id: "ks-selection-area",
                disabled: selection_disabled,
                on_copy: Callback::new(move |copied: String| {
                    last_copied.set(format!("Copied ({} chars): {copied}", copied.chars().count()));
                }),
                class: "w-full flex-col gap-3 p-4 rounded-lg bg-surface border border-border",
            ) {
                SelectionAreaBody(last_copied: last_copied)
            }
        }
    }
}

#[component]
fn SelectionAreaBody(last_copied: LocalSignal<String>) -> impl View {
    let handle = use_selection_controller();
    if let Some(ref h) = handle {
        h.with_mut(|ctrl| {
            ctrl.set_paragraphs(
                SELECTION_PARAGRAPHS
                    .iter()
                    .map(|&(id, text)| SelectableParagraph::new(id, text))
                    .collect(),
            );
        });
    }

    let h_word = handle.clone();
    let h_para = handle.clone();
    let h_span = handle.clone();
    let h_all = handle.clone();
    let h_clear = handle.clone();
    let h_range = handle.clone();
    let h_text = handle;

    view! {
        Node(class: "w-full flex-col gap-2") {
            for &(id, body) in &SELECTION_PARAGRAPHS {
                Text(
                    body,
                    test_id: id,
                    class: "text-sm leading-relaxed text-foreground",
                )
            }
        }

        Separator(margin: 0.0)

        Node(class: "flex-row flex-wrap items-center gap-1.5") {
            Button(
                test_id: "ks-sel-word",
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if let Some(ref h) = h_word {
                        h.with_mut(|c| c.select_word_at(SelectionPoint::new(1, 3)));
                    }
                },
            ) {
                Text("Select Word")
            }
            Button(
                test_id: "ks-sel-para",
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if let Some(ref h) = h_para {
                        h.with_mut(|c| c.select_paragraph(1));
                    }
                },
            ) {
                Text("Select Paragraph 2")
            }
            Button(
                test_id: "ks-sel-cross",
                variant: ButtonVariant::Primary,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if let Some(ref h) = h_span {
                        h.with_mut(|c| {
                            c.begin_drag(SelectionPoint::new(0, 11));
                            c.update_drag(SelectionPoint::new(2, 33));
                            c.end_drag();
                        });
                    }
                },
            ) {
                Text("Select Across Paragraphs")
            }
            Button(
                test_id: "ks-sel-all",
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if let Some(ref h) = h_all {
                        h.with_mut(SelectionController::select_all);
                    }
                },
            ) {
                Text("Select All (⌘A)")
            }
            Button(
                test_id: "ks-sel-clear",
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Sm,
                on_press: move |()| {
                    if let Some(ref h) = h_clear {
                        h.with_mut(SelectionController::clear);
                    }
                },
            ) {
                Text("Clear (Esc)")
            }
        }

        Node(class: "w-full flex-col gap-1 p-2.5 rounded-md bg-background border border-border") {
            Text(
                move || {
                    let span = h_range
                        .as_ref()
                        .and_then(|h| h.with(SelectionController::range));
                    match span {
                        Some(r) => format!(
                            "Active Range: p{}:{} .. p{}:{}",
                            r.start.paragraph, r.start.byte_offset, r.end.paragraph, r.end.byte_offset
                        ),
                        None => "Active Range: none (collapsed)".to_owned(),
                    }
                },
                test_id: "ks-selection-range",
                class: "text-xs font-mono font-semibold text-foreground",
            )
            Text(
                move || {
                    let selected = h_text
                        .as_ref()
                        .map_or_else(String::new, |h| h.selected_text());
                    if selected.is_empty() {
                        "Selected Text: (empty)".to_owned()
                    } else {
                        format!("Selected Text: {selected}")
                    }
                },
                test_id: "ks-selection-readout",
                class: "text-xs text-muted-foreground",
            )
            Text(
                move || last_copied.get(),
                test_id: "ks-selection-copied",
                class: "text-xs text-muted-foreground",
            )
        }
    }
}
