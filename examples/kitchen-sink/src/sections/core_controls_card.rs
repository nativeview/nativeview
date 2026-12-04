//! Forms section card dogfooding the Tier-1 Core Controls: tri-state `Checkbox`, `RadioGroup`,
//! `Slider` (integer, fractional, non-dividing steps, vertical, RTL), `RangeSlider`,
//! Unicode-typeahead `Select` (also inside a modal `Dialog`), and `Tooltip` on enabled and
//! disabled triggers. Test ids are the E2E contract of `core_controls_e2e.mjs`.

use nativeview_dioxus::prelude::*;
use nativeview_ui::{
    use_theme, Button, ButtonSize, ButtonVariant, Card, CardVariant, Checkbox, CheckboxState,
    Dialog, ListOption, Orientation, RadioGroup, RangeSlider, Select, Slider, Tooltip,
    TooltipTrigger,
};

use crate::i18n_copy::copy;

#[component]
pub fn CoreControlsCard(pseudo: bool) -> Element {
    let theme = use_theme();
    let mut backend = use_signal(|| Some("skia".to_owned()));
    let mut volume = use_signal(|| 40.0_f64);
    let mut opacity = use_signal(|| 0.3_f64);
    let mut thirds = use_signal(|| 0.0_f64);
    let mut vertical = use_signal(|| 50.0_f64);
    let mut rtl = use_signal(|| 30.0_f64);
    let mut all = use_signal(|| CheckboxState::Indeterminate);
    let mut dialog_open = use_signal(|| false);
    let mut dialog_lang = use_signal(|| Option::<String>::None);
    let mut price = use_signal(|| (200.0_f64, 800.0_f64));
    let mut lang = use_signal(|| Option::<String>::None);
    let mut copies = use_signal(|| 0_u32);

    let backends = vec![
        ListOption::new("skia", copy("Skia (GPU)", pseudo)),
        ListOption::new("web", copy("Web DOM", pseudo)),
        ListOption::new("metal", copy("Metal (unavailable)", pseudo)).disabled(true),
        ListOption::new("headless", copy("Headless", pseudo)),
    ];
    let languages = vec![
        ListOption::new("rust", "Rust"),
        ListOption::new("ruby", "Ruby"),
        ListOption::new("ru", "Русский"),
        ListOption::new("el", "Ελληνικά"),
        ListOption::new("zig", "Zig").disabled(true),
        ListOption::new("swift", "Swift"),
    ];
    let dialog_languages = languages.clone();
    let (lo, hi) = price();
    let title_style = TypedStyle::new()
        .font_size(theme.typography.title.size)
        .line_height_ratio(theme.typography.title.line_height)
        .font_weight(700)
        .color(theme.text.primary);
    let status_style = TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.tertiary);
    let backend_label = backend().unwrap_or_default();
    let lang_label = lang().unwrap_or_else(|| "—".to_owned());
    let dialog_lang_label = dialog_lang().unwrap_or_else(|| "—".to_owned());
    let all_label = match all() {
        CheckboxState::Checked => "on",
        CheckboxState::Unchecked => "off",
        CheckboxState::Indeterminate => "mixed",
    };

    rsx! {
        Card {
            test_id: Some("ks-core-controls-card".to_owned()),
            variant: CardVariant::Outlined,
            padding: Some(16.0),
            gap: Some(12.0),
            text { nv_style: title_style, "{copy(\"Radio, Slider, Select & Tooltip\", pseudo)}" }
            Checkbox {
                test_id: Some("ks-checkbox-all".to_owned()),
                label: Some(copy("Select all regions", pseudo)),
                checked: all(),
                on_change: move |on: bool| all.set(if on { CheckboxState::Checked } else { CheckboxState::Unchecked }),
            }
            RadioGroup {
                test_id: "ks-radio",
                label: copy("Render backend", pseudo),
                helper_text: copy("Arrow keys move the selection; disabled options are skipped.", pseudo),
                options: backends,
                value: backend(),
                name: "backend",
                on_change: move |v: String| backend.set(Some(v)),
            }
            Slider {
                test_id: "ks-slider-volume",
                label: copy("Volume", pseudo),
                show_value: true,
                value: volume(),
                on_change: move |v: f64| volume.set(v),
            }
            Slider {
                test_id: "ks-slider-opacity",
                label: copy("Opacity (step 0.1)", pseudo),
                show_value: true,
                min: 0.0,
                max: 1.0,
                step: 0.1,
                value: opacity(),
                on_change: move |v: f64| opacity.set(v),
            }
            Slider {
                test_id: "ks-slider-thirds",
                label: copy("Thirds (step 3 on 0–10)", pseudo),
                show_value: true,
                min: 0.0,
                max: 10.0,
                step: 3.0,
                value: thirds(),
                on_change: move |v: f64| thirds.set(v),
            }
            view {
                nv_style: TypedStyle::new().flex_row().gap(24.0).align_items(FlexAlign::Center),
                Slider {
                    test_id: "ks-slider-vertical",
                    label: copy("Gain (vertical)", pseudo),
                    orientation: Orientation::Vertical,
                    value: vertical(),
                    on_change: move |v: f64| vertical.set(v),
                    nv_style: TypedStyle::new().height_px(140.0),
                }
                Slider {
                    test_id: "ks-slider-rtl",
                    label: copy("Balance (RTL)", pseudo),
                    direction: LayoutDirection::Rtl,
                    value: rtl(),
                    on_change: move |v: f64| rtl.set(v),
                    nv_style: TypedStyle::new().flex_grow(1.0),
                }
            }
            RangeSlider {
                test_id: "ks-range-price",
                label: copy("Price range", pseudo),
                show_value: true,
                min: 0.0,
                max: 1000.0,
                step: 10.0,
                low: lo,
                high: hi,
                on_change: move |r: (f64, f64)| price.set(r),
            }
            Select {
                test_id: "ks-select-lang",
                label: copy("Language (type to search)", pseudo),
                options: languages,
                value: lang(),
                on_change: move |v: String| lang.set(Some(v)),
            }
            view {
                nv_style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(8.0),
                Tooltip {
                    test_id: "ks-tooltip-copy",
                    content: copy("Copies the ABI schema hash", pseudo),
                    Button {
                        test_id: Some("ks-tooltip-copy-btn".to_owned()),
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |_| copies += 1,
                        text { "{copy(\"Copy hash\", pseudo)}" }
                    }
                }
                Button {
                    test_id: Some("ks-cc-dialog-open".to_owned()),
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |_| dialog_open.set(true),
                    text { "{copy(\"Pick in dialog\", pseudo)}" }
                }
                Tooltip {
                    test_id: "ks-tooltip-sync",
                    content: copy("Sync is unavailable offline", pseudo),
                    trigger: TooltipTrigger::Wrapper,
                    Button {
                        test_id: Some("ks-tooltip-sync-btn".to_owned()),
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        disabled: true,
                        text { "{copy(\"Sync\", pseudo)}" }
                    }
                }
            }
            Dialog {
                test_id: Some("ks-cc-dialog".to_owned()),
                open: dialog_open(),
                title: Some(copy("Language in a dialog", pseudo)),
                on_open_change: move |next: bool| dialog_open.set(next),
                on_close: move |_| dialog_open.set(false),
                Select {
                    test_id: "ks-dialog-select",
                    label: copy("Dialog language", pseudo),
                    options: dialog_languages,
                    value: dialog_lang(),
                    on_change: move |v: String| dialog_lang.set(Some(v)),
                }
            }
            text {
                test_id: "ks-core-controls-status",
                nv_style: status_style,
                "backend={backend_label} volume={volume} opacity={opacity} thirds={thirds} vertical={vertical} rtl={rtl} price={lo}-{hi} lang={lang_label} dlang={dialog_lang_label} all={all_label} dialog={dialog_open} copies={copies}"
            }
        }
    }
}
