//! Section 3: Selection & Dates — searchable single/multi `Combobox`, locale-aware `DatePicker`
//! and `DateRangePicker` bound to the topbar `nativeview-i18n` locale switcher, plus live ICU readout.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_i18n::CalendarDate;
use nativeview_reactive::Memo;
use nativeview_style::TypedStyle;
use nativeview_tables::FlexWrap;
use nativeview_ui::{
    use_theme, Badge, BadgeVariant, Card, CardVariant, Combobox, ComboboxOption, DatePicker,
    DateRange, DateRangePicker, Separator,
};
use nativeview_view::{component, view, TextProp, View};

use crate::i18n_copy::{compute_locale_readout, copy};
use crate::sections::{responsive_two_col, responsive_two_col_cell, SectionHeader};
use crate::shell::AppHandle;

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
            .unwrap_or_else(|| CalendarDate::new(2026, 11, 25).expect("valid static date"));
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
                    Card(
                        test_id: "ks-combobox-single-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Single-Select Combobox", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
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
                    Card(
                        test_id: "ks-combobox-multi-card",
                        variant: CardVariant::Outlined,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Multi-Select Combobox (Tags)", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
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
                    Card(
                        test_id: "ks-datepicker-card",
                        variant: CardVariant::Elevated,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Locale-Aware DatePicker", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            move || handle.read_state().locale.week_note(),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
                        DatePicker(
                            test_id: "ks-date-picker",
                            value: move || handle.read_state().selected_date,
                            locale: move || handle.read_state().locale.locale_id(),
                            today: CalendarDate::new(2026, 11, 25).ok(),
                            label: move || Some(copy("Release Date", pseudo())),
                            on_change: move |next: Option<CalendarDate>| {
                                handle.update(|st| st.selected_date = next);
                            },
                        )
                    }
                }

                Node(style: move || responsive_two_col_cell(use_theme().text_scale)) {
                    Card(
                        test_id: "ks-daterange-card",
                        variant: CardVariant::Elevated,
                        padding: 16.0,
                        gap: 10.0,
                    ) {
                        Text(
                            move || copy("Locale-Aware DateRangePicker", pseudo()),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.title.size)
                                    .line_height_ratio(theme.typography.title.line_height)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            "Automatically flips week start & direction per locale",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(theme.typography.ui.size)
                                    .line_height_ratio(theme.typography.ui.line_height)
                                    .color(theme.text.tertiary)
                            },
                        )
                        DateRangePicker(
                            test_id: "ks-date-range-picker",
                            value: move || handle.read_state().selected_range,
                            locale: move || handle.read_state().locale.locale_id(),
                            today: CalendarDate::new(2026, 11, 25).ok(),
                            label: move || Some(copy("Sprint Window", pseudo())),
                            on_change: move |next: Option<DateRange>| {
                                handle.update(|st| st.selected_range = next);
                            },
                        )
                    }
                }
            }

            // Live nativeview-i18n ICU Readout
            Card(
                test_id: "ks-i18n-readout",
                variant: CardVariant::Subtle,
                padding: 16.0,
                gap: 10.0,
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
                        move || copy("Live nativeview-i18n ICU Readout", pseudo()),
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
                            readout.with(|r| format!("{} · {}", r.canonical_tag, r.direction_label))
                        },
                        variant: BadgeVariant::Accent,
                    )
                }
                Separator()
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
                .bg(theme.surface.subtle)
                .border(1.0, theme.border.default)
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
