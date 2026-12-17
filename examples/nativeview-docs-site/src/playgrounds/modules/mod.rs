//! Interactive `<LiveDemo>` playgrounds for the UI, visual, media, and AI modules, embedded in each
//! module's `packages/modules/<slug>/docs/index.mdx`.

pub mod ai;
pub mod controls_basic;
pub mod controls_pickers;
pub mod controls_select;
pub mod indicators;
pub mod visuals;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, Node};

use ai::{MODULE_AI_SOURCE, ModuleAiDemo};
use controls_basic::{
    MODULE_BUTTON_SOURCE, MODULE_CHECKBOX_SOURCE, MODULE_SLIDER_SOURCE, MODULE_STEPPER_SOURCE,
    MODULE_TOGGLE_SOURCE, ModuleButtonDemo, ModuleCheckboxDemo, ModuleSliderDemo,
    ModuleStepperDemo, ModuleToggleDemo,
};
use controls_pickers::{
    MODULE_COLOR_PICKER_SOURCE, MODULE_DATE_PICKER_SOURCE, MODULE_TIME_PICKER_SOURCE,
    ModuleColorPickerDemo, ModuleDatePickerDemo, ModuleTimePickerDemo,
};
use controls_select::{
    MODULE_SEGMENTED_CONTROL_SOURCE, MODULE_SELECT_SOURCE, MODULE_TEXT_INPUT_SOURCE,
    ModuleSegmentedControlDemo, ModuleSelectDemo, ModuleTextInputDemo,
};
use indicators::{
    MODULE_GAUGE_SOURCE, MODULE_PROGRESS_SOURCE, ModuleGaugeDemo, ModuleProgressDemo,
};
use visuals::{
    MODULE_CANVAS_SOURCE, MODULE_CHARTS_SOURCE, MODULE_SVG_SOURCE,
    ModuleCanvasDemo, ModuleChartsDemo, ModuleSvgDemo,
};
use crate::playgrounds::context_menu::{MODULE_CONTEXT_MENU_SOURCE, ModuleContextMenuDemo};
use crate::playgrounds::motion_stage::{MODULE_MOTION_SOURCE, MotionStageDemo};

/// All interactive module playground IDs registered in [`PlaygroundRegistry`].
pub const MODULE_PLAYGROUND_IDS: [&str; 20] = [
    "module-button",
    "module-checkbox",
    "module-toggle",
    "module-slider",
    "module-stepper",
    "module-select",
    "module-context-menu",
    "module-segmented-control",
    "module-text-input",
    "module-color-picker",
    "module-date-picker",
    "module-time-picker",
    "module-progress",
    "module-gauge",
    "module-charts",
    "module-svg",
    "module-canvas",
    "module-motion",
    "module-camera",
    "module-ai",
];

/// Registers every interactive module playground in [`MODULE_PLAYGROUND_IDS`] into `reg`.
pub fn register_all(reg: &mut PlaygroundRegistry) {
    super::camera_stage::register(reg);

    reg.register(
        PlaygroundMeta::new("module-button", "NativeButton Variants & States", MODULE_BUTTON_SOURCE)
            .with_description(
                "Press Primary, Secondary, Outline, Ghost, and Destructive buttons, and toggle disabled or loading states.",
            )
            .with_default_height(210),
        ModuleButtonDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-checkbox",
            "Tri-State NativeCheckbox & Select-All",
            MODULE_CHECKBOX_SOURCE,
        )
        .with_description(
            "Toggle individual checkboxes and watch the parent checkbox transition between Unchecked, Indeterminate, and Checked.",
        )
        .with_default_height(220),
        ModuleCheckboxDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-toggle", "NativeSwitch Toggles", MODULE_TOGGLE_SOURCE)
            .with_description(
                "Flip binary OS switches with live status readouts and a disabled-state toggle.",
            )
            .with_default_height(200),
        ModuleToggleDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-slider", "NativeSlider Range & Step", MODULE_SLIDER_SOURCE)
            .with_description(
                "Scrub a native range slider, switch step increments, and inspect live change and commit counts.",
            )
            .with_default_height(190),
        ModuleSliderDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-stepper",
            "NativeStepper Bounds & Wrapping",
            MODULE_STEPPER_SOURCE,
        )
        .with_description(
            "Increment or decrement within 0..=10 and toggle wrap-around behavior at the range edges.",
        )
        .with_default_height(190),
        ModuleStepperDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-select", "NativeSelect Dropdown", MODULE_SELECT_SOURCE)
            .with_description(
                "Choose from a native option list with disabled items and a live selected-value readout.",
            )
            .with_default_height(180),
        ModuleSelectDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-context-menu",
            "ContextMenu (nv.context_menu + PresentationPolicy)",
            MODULE_CONTEXT_MENU_SOURCE,
        )
        .with_description(
            "Switch PresentationPolicy between Custom, Adaptive, NativePopup, and Native, toggle tri-state items, and trigger destructive actions.",
        )
        .with_default_height(340),
        ModuleContextMenuDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-segmented-control",
            "NativeSegmentedControl View Switcher",
            MODULE_SEGMENTED_CONTROL_SOURCE,
        )
        .with_description(
            "Switch mutually exclusive reporting periods with an inline native segmented control.",
        )
        .with_default_height(200),
        ModuleSegmentedControlDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-text-input",
            "Text Input with Live Character Count",
            MODULE_TEXT_INPUT_SOURCE,
        )
        .with_description(
            "Type into a controlled text field with live character/word counts and a clear action.",
        )
        .with_default_height(200),
        ModuleTextInputDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-color-picker",
            "NativeColorPicker & Hex Swatch",
            MODULE_COLOR_PICKER_SOURCE,
        )
        .with_description(
            "Pick a color with the native color input or presets and inspect its live swatch and hex/RGB readout.",
        )
        .with_default_height(200),
        ModuleColorPickerDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-date-picker",
            "NativeDatePicker & ISO-8601 Readout",
            MODULE_DATE_PICKER_SOURCE,
        )
        .with_description(
            "Pick a bounded Gregorian date (2026-01-01..=2026-12-31) with formatted ISO-8601 output.",
        )
        .with_default_height(190),
        ModuleDatePickerDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-time-picker",
            "NativeTimePicker & 12h/24h Toggle",
            MODULE_TIME_PICKER_SOURCE,
        )
        .with_description(
            "Pick a bounded wall-clock time and switch between 12-hour and 24-hour display modes.",
        )
        .with_default_height(190),
        ModuleTimePickerDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-progress",
            "NativeProgress Determinate & Indeterminate",
            MODULE_PROGRESS_SOURCE,
        )
        .with_description(
            "Drive a determinate progress bar from a slider or switch to indeterminate loading mode.",
        )
        .with_default_height(210),
        ModuleProgressDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-gauge",
            "Gauge Circular & Linear Styles",
            MODULE_GAUGE_SOURCE,
        )
        .with_description(
            "Scrub a live measurement from 0 to 100 and compare Circular, CircularCapacity, Linear, and LinearCapacity gauge styles.",
        )
        .with_default_height(240),
        ModuleGaugeDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-charts", "ChartView Kind Switcher", MODULE_CHARTS_SOURCE)
            .with_description(
                "Switch one dataset between Bar, Line, Area, and Stacked Bar specs rendered by nativeview-charts.",
            )
            .with_default_height(310),
        ModuleChartsDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-svg", "SvgPicture Tint & Size Preview", MODULE_SVG_SOURCE)
            .with_description(
                "Switch vector icons, currentColor tints, and render sizes on the nv.svg table.",
            )
            .with_default_height(220),
        ModuleSvgDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-canvas", "2D DrawList Vector Canvas", MODULE_CANVAS_SOURCE)
            .with_description(
                "Switch procedural vector scenes, palettes, and stroke widths rendered through CanvasPainter and DrawList.",
            )
            .with_default_height(260),
        ModuleCanvasDemo::new,
    );

    reg.register(
        PlaygroundMeta::new(
            "module-motion",
            "Spring Physics & FLIP",
            MODULE_MOTION_SOURCE,
        )
        .with_default_height(400)
        .with_demo_id("stage-motion"),
        MotionStageDemo::new,
    );

    reg.register(
        PlaygroundMeta::new("module-ai", "Offline Smart Replies", MODULE_AI_SOURCE)
            .with_description(
                "Pick or type an incoming message and tap one of the LocalOnly smart replies computed by HeuristicSmartReplyProvider.",
            )
            .with_default_height(280),
        ModuleAiDemo::new,
    );
}

pub(crate) fn row_wrap_style() -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .gap(8.0)
}

pub(crate) fn header_row_style() -> TypedStyle {
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::SpaceBetween)
        .gap(8.0)
}

pub(crate) fn card_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .width_pct(100.0)
        .min_width_px(0.0)
        .flex_col()
        .gap(10.0)
        .padding(12.0)
        .radius(8.0)
        .bg(theme.surface.base)
        .border(1.0, theme.border.default)
}

pub(crate) fn label_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new().font_size(13.0).color(theme.text.primary)
}

pub(crate) fn muted_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(12.0)
        .color(theme.text.secondary)
}

pub(crate) fn demo_root(test_id: &'static str, children: Vec<AnyView>) -> Node {
    Node::new()
        .test_id(test_id)
        .style(TypedStyle::col().width_pct(100.0).min_width_px(0.0).gap(12.0))
        .children(children)
}
