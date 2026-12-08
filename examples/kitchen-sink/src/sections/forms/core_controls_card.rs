//! Forms section card dogfooding the Tier-1 Core Controls: tri-state `Checkbox`, `RadioGroup`,
//! `Slider` (integer, fractional, non-dividing steps, vertical, RTL), `RangeSlider`,
//! Unicode-typeahead `Select` (also inside a modal `Dialog`), and `Tooltip` on enabled and
//! disabled triggers. Test ids are the E2E contract of `core_controls.mjs`.

use nativeview_abi::FlexAlign;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::{FlexWrap, LayoutDirection};
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Card, CardVariant, Checkbox, CheckboxState,
    Dialog, ListOption, Orientation, RadioGroup, RangeSlider, Select, Slider, Tooltip,
    TooltipTrigger,
};
use nativeview_view::{component, view, Prop, View};

use crate::i18n_copy::copy;

#[component]
pub fn CoreControlsCard(pseudo: Prop<bool>) -> impl View {
    let pseudo = pseudo.into_copy();
    let backend = LocalSignal::new(Some("skia".to_owned()));
    let volume = LocalSignal::new(40.0_f64);
    let opacity = LocalSignal::new(0.3_f64);
    let thirds = LocalSignal::new(0.0_f64);
    let vertical = LocalSignal::new(50.0_f64);
    let rtl = LocalSignal::new(30.0_f64);
    let all = LocalSignal::new(CheckboxState::Indeterminate);
    let dialog_open = LocalSignal::new(false);
    let dialog_lang = LocalSignal::new(Option::<String>::None);
    let price = LocalSignal::new((200.0_f64, 800.0_f64));
    let lang = LocalSignal::new(Option::<String>::None);
    let copies = LocalSignal::new(0_u32);

    let languages = vec![
        ListOption::new("rust", "Rust"),
        ListOption::new("ruby", "Ruby"),
        ListOption::new("ru", "Русский"),
        ListOption::new("el", "Ελληνικά"),
        ListOption::new("zig", "Zig").disabled(true),
        ListOption::new("swift", "Swift"),
    ];

    view! {
        Card(
            test_id: "ks-core-controls-card",
            variant: CardVariant::Outlined,
            padding: 16.0,
            gap: 12.0,
        ) {
            Text(
                move || copy("Radio, Slider, Select & Tooltip", pseudo.get()),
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
                test_id: "ks-checkbox-all",
                label: move || Some(copy("Select all regions", pseudo.get())),
                checked: all,
                on_change: move |on: bool| {
                    all.set(if on { CheckboxState::Checked } else { CheckboxState::Unchecked });
                },
            )
            RadioGroup(
                test_id: "ks-radio",
                label: move || Some(copy("Render backend", pseudo.get())),
                helper_text: move || Some(copy("Arrow keys move the selection; disabled options are skipped.", pseudo.get())),
                options: move || {
                    let p = pseudo.get();
                    vec![
                        ListOption::new("skia", copy("Skia (GPU)", p)),
                        ListOption::new("web", copy("Web DOM", p)),
                        ListOption::new("metal", copy("Metal (unavailable)", p)).disabled(true),
                        ListOption::new("headless", copy("Headless", p)),
                    ]
                },
                value: move || backend.get(),
                name: "backend",
                on_change: move |v: String| backend.set(Some(v)),
            )
            Slider(
                test_id: "ks-slider-volume",
                label: move || Some(copy("Volume", pseudo.get())),
                show_value: true,
                value: volume,
                on_change: move |v: f64| volume.set(v),
            )
            Slider(
                test_id: "ks-slider-opacity",
                label: move || Some(copy("Opacity (step 0.1)", pseudo.get())),
                show_value: true,
                min: 0.0,
                max: 1.0,
                step: 0.1,
                value: opacity,
                on_change: move |v: f64| opacity.set(v),
            )
            Slider(
                test_id: "ks-slider-thirds",
                label: move || Some(copy("Thirds (step 3 on 0–10)", pseudo.get())),
                show_value: true,
                min: 0.0,
                max: 10.0,
                step: 3.0,
                value: thirds,
                on_change: move |v: f64| thirds.set(v),
            )
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(24.0)
                    .align_items(FlexAlign::Center),
            ) {
                Slider(
                    test_id: "ks-slider-vertical",
                    label: move || Some(copy("Gain (vertical)", pseudo.get())),
                    orientation: Orientation::Vertical,
                    value: vertical,
                    on_change: move |v: f64| vertical.set(v),
                )
                Slider(
                    test_id: "ks-slider-rtl",
                    label: move || Some(copy("Balance (RTL)", pseudo.get())),
                    direction: LayoutDirection::Rtl,
                    value: rtl,
                    on_change: move |v: f64| rtl.set(v),
                    nv_style: TypedStyle::new().flex_grow(1.0).min_width_px(160.0),
                )
            }
            RangeSlider(
                test_id: "ks-range-price",
                label: move || Some(copy("Price range", pseudo.get())),
                show_value: true,
                min: 0.0,
                max: 1000.0,
                step: 10.0,
                low: move || price.get().0,
                high: move || price.get().1,
                on_change: move |r: (f64, f64)| price.set(r),
            )
            Select(
                test_id: "ks-select-lang",
                label: move || Some(copy("Language (type to search)", pseudo.get())),
                options: languages.clone(),
                value: move || lang.get(),
                on_change: move |v: String| lang.set(Some(v)),
            )
            Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                Tooltip(
                    test_id: "ks-tooltip-copy",
                    content: move || copy("Copies the ABI schema hash", pseudo.get()),
                ) {
                    Button(
                        test_id: "ks-tooltip-copy-btn",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| copies.set(copies.peek() + 1),
                    ) {
                        Text(move || copy("Copy hash", pseudo.get()))
                    }
                }
                Button(
                    id: "ks-cc-dialog-open",
                    test_id: "ks-cc-dialog-open",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| dialog_open.set(true),
                ) {
                    Text(move || copy("Pick in dialog", pseudo.get()))
                }
                Tooltip(
                    test_id: "ks-tooltip-sync",
                    content: move || copy("Sync is unavailable offline", pseudo.get()),
                    trigger: TooltipTrigger::Wrapper,
                ) {
                    Button(
                        test_id: "ks-tooltip-sync-btn",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        disabled: true,
                    ) {
                        Text(move || copy("Sync", pseudo.get()))
                    }
                }
            }
            Dialog(
                test_id: "ks-cc-dialog",
                open: dialog_open,
                previous_focus: "ks-cc-dialog-open",
                title: move || Some(copy("Language in a dialog", pseudo.get())),
                on_open_change: move |next: bool| dialog_open.set(next),
                on_close: move |()| dialog_open.set(false),
            ) {
                Select(
                    test_id: "ks-dialog-select",
                    label: move || Some(copy("Dialog language", pseudo.get())),
                    options: languages.clone(),
                    value: move || dialog_lang.get(),
                    on_change: move |v: String| dialog_lang.set(Some(v)),
                )
            }
            Text(
                move || {
                    let backend_label = backend.get().unwrap_or_default();
                    let lang_label = lang.get().unwrap_or_else(|| "—".to_owned());
                    let dialog_lang_label = dialog_lang.get().unwrap_or_else(|| "—".to_owned());
                    let all_label = match all.get() {
                        CheckboxState::Checked => "on",
                        CheckboxState::Unchecked => "off",
                        CheckboxState::Indeterminate => "mixed",
                    };
                    let (lo, hi) = price.get();
                    format!(
                        "backend={backend_label} volume={} opacity={} thirds={} vertical={} rtl={} price={lo}-{hi} lang={lang_label} dlang={dialog_lang_label} all={all_label} dialog={} copies={}",
                        volume.get(),
                        opacity.get(),
                        thirds.get(),
                        vertical.get(),
                        rtl.get(),
                        dialog_open.get(),
                        copies.get(),
                    )
                },
                test_id: "ks-core-controls-status",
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
}
