//! Interactive `<LiveDemo>` playgrounds for the UI, visual, media, and AI modules, embedded in each
//! module's `packages/modules/<slug>/docs/index.mdx`, partitioned into `pg_controls`, `pg_visuals`,
//! `pg_motion_stage`, `pg_camera_stage`, and `pg_systems`.

pub mod ai;
pub mod controls;
mod device;
mod diagrams;
mod effects;
pub mod indicators;
mod interaction;
pub(crate) mod media;
pub(crate) mod platform;
mod system;
pub mod visuals;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_docs::{PlaygroundMeta, PlaygroundRegistry};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, define_split_view};

use ai::MODULE_AI_SOURCE;
use controls::basic::{
    MODULE_BUTTON_SOURCE, MODULE_CHECKBOX_SOURCE, MODULE_SLIDER_SOURCE, MODULE_STEPPER_SOURCE,
    MODULE_TOGGLE_SOURCE, ModuleButtonDemo, ModuleCheckboxDemo, ModuleSliderDemo,
    ModuleStepperDemo, ModuleToggleDemo,
};
use controls::pickers::{
    MODULE_COLOR_PICKER_SOURCE, MODULE_DATE_PICKER_SOURCE, MODULE_TIME_PICKER_SOURCE,
    ModuleColorPickerDemo, ModuleDatePickerDemo, ModuleTimePickerDemo,
};
use controls::select::{
    MODULE_SEGMENTED_CONTROL_SOURCE, MODULE_SELECT_SOURCE, MODULE_TEXT_INPUT_SOURCE,
    ModuleSegmentedControlDemo, ModuleSelectDemo, ModuleTextInputDemo,
};
use indicators::{
    MODULE_DIAL_SOURCE, MODULE_GAUGE_SOURCE, MODULE_PROGRESS_SOURCE, ModuleDialDemo, ModuleGaugeDemo,
    ModuleProgressDemo,
};
use visuals::{
    MODULE_CANVAS_SOURCE, MODULE_CHARTS_SOURCE, MODULE_SVG_SOURCE,
    ModuleCanvasDemo, ModuleChartsDemo, ModuleSvgDemo,
};
use crate::playgrounds::canvas_draw1::CanvasDraw1Demo;
use crate::playgrounds::context_menu::{MODULE_CONTEXT_MENU_SOURCE, ModuleContextMenuDemo};
use crate::playgrounds::motion_stage::{MODULE_MOTION_SOURCE, MotionStageDemo};
use crate::playgrounds::native_controls::NativeControlsDemo;

/// All interactive module playground IDs registered in [`PlaygroundRegistry`].
pub const MODULE_PLAYGROUND_IDS: [&str; 76] = [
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
    "module-glass",
    "module-particles",
    "module-shader",
    "module-adaptive-paint",
    "module-animated-icons",
    "module-gpu-canvas",
    "module-graph-layout",
    "module-icons",
    "module-image",
    "module-media-fit",
    "module-paint-effects",
    "module-lottie",
    "module-video",
    "module-clipboard",
    "module-date-text",
    "module-gestures",
    "module-shortcuts",
    "module-document-extract",
    "module-storage",
    "module-system-env",
    "module-web-html",
    "module-websocket",
    "module-webview",
    "module-filesystem",
    "module-linking",
    "module-media-picker",
    "module-share",
    "module-haptics",
    "module-biometrics",
    "module-network",
    "module-permissions",
    "module-notifications",
    "module-accessibility",
    "module-inspector",
    "module-island",
    "module-web-element",
    "module-assets",
    "module-tv",
    "module-scroll-physics",
    "module-http",
    "module-native-component",
    "module-splash",
    "module-widgets",
    "module-web-auth",
    "module-app-lifecycle",
    "module-audio",
    "module-drag-out",
    "module-fonts",
    "module-location",
    "module-print",
    "module-sensors",
    "module-app-scene",
    "module-desktop-menu",
    "module-updater",
    "module-secure-store",
    "module-layout-yoga",
];

pub(crate) const PG_CTRL_NATIVE_CONTROLS: u8 = 0;
const PG_CTRL_BUTTON: u8 = 1;
const PG_CTRL_CHECKBOX: u8 = 2;
const PG_CTRL_TOGGLE: u8 = 3;
const PG_CTRL_SLIDER: u8 = 4;
const PG_CTRL_STEPPER: u8 = 5;
const PG_CTRL_SELECT: u8 = 6;
const PG_CTRL_CONTEXT_MENU: u8 = 7;
const PG_CTRL_SEGMENTED: u8 = 8;
const PG_CTRL_TEXT_INPUT: u8 = 9;
const PG_CTRL_COLOR_PICKER: u8 = 10;
const PG_CTRL_DATE_PICKER: u8 = 11;
const PG_CTRL_TIME_PICKER: u8 = 12;

define_split_view!(
    pub(crate) pg_controls_split,
    "pg_controls",
    |kind: u8| match kind {
        PG_CTRL_NATIVE_CONTROLS => AnyView::new(NativeControlsDemo::new()),
        PG_CTRL_BUTTON => AnyView::new(ModuleButtonDemo::new()),
        PG_CTRL_CHECKBOX => AnyView::new(ModuleCheckboxDemo::new()),
        PG_CTRL_TOGGLE => AnyView::new(ModuleToggleDemo::new()),
        PG_CTRL_SLIDER => AnyView::new(ModuleSliderDemo::new()),
        PG_CTRL_STEPPER => AnyView::new(ModuleStepperDemo::new()),
        PG_CTRL_SELECT => AnyView::new(ModuleSelectDemo::new()),
        PG_CTRL_CONTEXT_MENU => AnyView::new(ModuleContextMenuDemo::new()),
        PG_CTRL_SEGMENTED => AnyView::new(ModuleSegmentedControlDemo::new()),
        PG_CTRL_TEXT_INPUT => AnyView::new(ModuleTextInputDemo::new()),
        PG_CTRL_COLOR_PICKER => AnyView::new(ModuleColorPickerDemo::new()),
        PG_CTRL_DATE_PICKER => AnyView::new(ModuleDatePickerDemo::new()),
        PG_CTRL_TIME_PICKER => AnyView::new(ModuleTimePickerDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_controls", |reg| {
            nativeview_checkbox_web::register(reg);
            nativeview_slider_web::register(reg);
            nativeview_stepper_web::register(reg);
            nativeview_context_menu_web::register(reg);
            nativeview_color_picker_web::register(reg);
            nativeview_date_picker_web::register(reg);
            nativeview_time_picker_web::register(reg);
            nativeview_progress_web::register(reg);
        });
        let _ = cx;
    }
);

pub(crate) const PG_VIS_CANVAS_DRAW1: u8 = 0;
const PG_VIS_CANVAS: u8 = 1;
const PG_VIS_CHARTS: u8 = 2;
const PG_VIS_SVG: u8 = 3;
const PG_VIS_GAUGE: u8 = 4;
const PG_VIS_PROGRESS: u8 = 5;
const PG_VIS_DIAL: u8 = 6;

define_split_view!(
    pub(crate) pg_visuals_split,
    "pg_visuals",
    |kind: u8| match kind {
        PG_VIS_CANVAS_DRAW1 => AnyView::new(CanvasDraw1Demo::new()),
        PG_VIS_CANVAS => AnyView::new(ModuleCanvasDemo::new()),
        PG_VIS_CHARTS => AnyView::new(ModuleChartsDemo::new()),
        PG_VIS_SVG => AnyView::new(ModuleSvgDemo::new()),
        PG_VIS_GAUGE => AnyView::new(ModuleGaugeDemo::new()),
        PG_VIS_PROGRESS => AnyView::new(ModuleProgressDemo::new()),
        PG_VIS_DIAL => AnyView::new(ModuleDialDemo::new()),
        _ => AnyView::new(()),
    },
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_visuals", |reg| {
            nativeview_progress_web::register(reg);
            nativeview_slider_web::register(reg);
            reg.register(nativeview_canvas_web::CanvasWebSystem::new())
                .register(nativeview_charts_web::ChartWebSystem)
                .register(nativeview_gauge_web::GaugeWebSystem);
        });
        let _ = cx;
    }
);

define_split_view!(
    pg_motion_stage_split,
    "pg_motion_stage",
    || MotionStageDemo::new(),
    setup: |cx| {
        #[cfg(all(target_arch = "wasm32", feature = "web"))]
        nativeview_backend_web::register_lazy_web_systems(cx, "web:pg_motion_stage", |reg| {
            nativeview_slider_web::register(reg);
            reg.register(nativeview_gestures_web::WebGestureSystem::new());
        });
        let _ = cx;
    }
);

/// Registers every interactive module playground in [`MODULE_PLAYGROUND_IDS`] into `reg`.
pub fn register_all(reg: &mut PlaygroundRegistry) {
    super::camera_stage::register(reg);
    device::register(reg);
    diagrams::register(reg);
    effects::register(reg);
    interaction::register(reg);
    media::register(reg);
    platform::register(reg);
    system::register(reg);

    reg.register_split(
        PlaygroundMeta::new("module-button", "Button", MODULE_BUTTON_SOURCE)
            .with_description(
                "Press Primary, Secondary, Outline, Ghost, and Destructive buttons, and toggle disabled or loading states.",
            )
            .with_default_height(210),
        || pg_controls_split(PG_CTRL_BUTTON),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-checkbox",
            "Checkbox",
            MODULE_CHECKBOX_SOURCE,
        )
        .with_description(
            "Toggle individual checkboxes and watch the parent checkbox transition between Unchecked, Indeterminate, and Checked.",
        )
        .with_default_height(220),
        || pg_controls_split(PG_CTRL_CHECKBOX),
    );

    reg.register_split(
        PlaygroundMeta::new("module-toggle", "Toggle", MODULE_TOGGLE_SOURCE)
            .with_description(
                "Flip binary OS switches with live status readouts and a disabled-state toggle.",
            )
            .with_default_height(200),
        || pg_controls_split(PG_CTRL_TOGGLE),
    );

    reg.register_split(
        PlaygroundMeta::new("module-slider", "Slider", MODULE_SLIDER_SOURCE)
            .with_description(
                "Scrub a native range slider, switch step increments, and inspect live change and commit counts.",
            )
            .with_default_height(190),
        || pg_controls_split(PG_CTRL_SLIDER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-stepper",
            "Stepper",
            MODULE_STEPPER_SOURCE,
        )
        .with_description(
            "Increment or decrement within 0..=10 and toggle wrap-around behavior at the range edges.",
        )
        .with_default_height(190),
        || pg_controls_split(PG_CTRL_STEPPER),
    );

    reg.register_split(
        PlaygroundMeta::new("module-select", "Select", MODULE_SELECT_SOURCE)
            .with_description(
                "Choose from a native option list with disabled items and a live selected-value readout.",
            )
            .with_default_height(180),
        || pg_controls_split(PG_CTRL_SELECT),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-context-menu",
            "Context menu",
            MODULE_CONTEXT_MENU_SOURCE,
        )
        .with_description(
            "Switch presentation policy between custom, adaptive, and native menus, toggle checked items, and trigger destructive actions.",
        )
        .with_default_height(340),
        || pg_controls_split(PG_CTRL_CONTEXT_MENU),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-segmented-control",
            "Segmented control",
            MODULE_SEGMENTED_CONTROL_SOURCE,
        )
        .with_description(
            "Switch mutually exclusive reporting periods with an inline native segmented control.",
        )
        .with_default_height(200),
        || pg_controls_split(PG_CTRL_SEGMENTED),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-text-input",
            "Text input",
            MODULE_TEXT_INPUT_SOURCE,
        )
        .with_description(
            "Type into a controlled text field with live character/word counts and a clear action.",
        )
        .with_default_height(200),
        || pg_controls_split(PG_CTRL_TEXT_INPUT),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-color-picker",
            "Color picker",
            MODULE_COLOR_PICKER_SOURCE,
        )
        .with_description(
            "Pick a color with the native color input or presets and inspect its live swatch and hex/RGB readout.",
        )
        .with_default_height(200),
        || pg_controls_split(PG_CTRL_COLOR_PICKER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-date-picker",
            "Date picker",
            MODULE_DATE_PICKER_SOURCE,
        )
        .with_description(
            "Pick a bounded Gregorian date (2026-01-01..=2026-12-31) with formatted ISO-8601 output.",
        )
        .with_default_height(190),
        || pg_controls_split(PG_CTRL_DATE_PICKER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-time-picker",
            "Time picker",
            MODULE_TIME_PICKER_SOURCE,
        )
        .with_description(
            "Pick a bounded wall-clock time and switch between 12-hour and 24-hour display modes.",
        )
        .with_default_height(190),
        || pg_controls_split(PG_CTRL_TIME_PICKER),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-progress",
            "Progress",
            MODULE_PROGRESS_SOURCE,
        )
        .with_description(
            "Drive a determinate progress bar from a slider or switch to indeterminate loading mode.",
        )
        .with_default_height(210),
        || pg_visuals_split(PG_VIS_PROGRESS),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-gauge",
            "Gauge",
            MODULE_GAUGE_SOURCE,
        )
        .with_description(
            "Scrub a live measurement from 0 to 100 and compare Circular, CircularCapacity, Linear, and LinearCapacity gauge styles.",
        )
        .with_default_height(240),
        || pg_visuals_split(PG_VIS_GAUGE),
    );

    reg.register_split(
        PlaygroundMeta::new("dial", "Dial", MODULE_DIAL_SOURCE)
            .with_description(
                "Move one value and see it on a filled arc, a colored scale, a scale that fills from its middle, and a ring of dots.",
            )
            .with_default_height(300),
        || pg_visuals_split(PG_VIS_DIAL),
    );

    reg.register_split(
        PlaygroundMeta::new("module-charts", "Charts", MODULE_CHARTS_SOURCE)
            .with_description(
                "Switch one dataset between Bar, Line, Area, and Stacked Bar specs rendered by nativeview-charts.",
            )
            .with_default_height(310),
        || pg_visuals_split(PG_VIS_CHARTS),
    );

    reg.register_split(
        PlaygroundMeta::new("module-svg", "SVG", MODULE_SVG_SOURCE)
            .with_description(
                "Switch vector icons, currentColor tints, and render sizes.",
            )
            .with_default_height(220),
        || pg_visuals_split(PG_VIS_SVG),
    );

    reg.register_split(
        PlaygroundMeta::new("module-canvas", "Canvas", MODULE_CANVAS_SOURCE)
            .with_description(
                "Switch procedural vector scenes, palettes, and stroke widths on a vector drawing surface.",
            )
            .with_default_height(260),
        || pg_visuals_split(PG_VIS_CANVAS),
    );

    reg.register_split(
        PlaygroundMeta::new(
            "module-motion",
            "Spring motion",
            MODULE_MOTION_SOURCE,
        )
        .with_default_height(400),
        pg_motion_stage_split,
    );

    reg.register_split(
        PlaygroundMeta::new("module-ai", "Smart replies", MODULE_AI_SOURCE)
            .with_description(
                "Pick or type an incoming message and tap one of the on-device smart reply suggestions.",
            )
            .with_default_height(280),
        || super::pg_systems_split(super::PG_SYS_MODULE_AI),
    );
}

pub(crate) fn row_wrap_style() -> TypedStyle {
    TypedStyle::new()
        .min_width_px(0.0)
        .flex_row()
        .flex_wrap(FlexWrap::Wrap)
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .gap(8.0)
}

/// A native leaf beside its visible label.
pub(crate) fn control_row_style() -> TypedStyle {
    TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0)
}

pub(crate) fn label_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new().font_size(theme.typography.ui.size).color(theme.text.primary)
}

pub(crate) fn muted_text_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new().font_size(theme.typography.caption.size).color(theme.text.secondary)
}
