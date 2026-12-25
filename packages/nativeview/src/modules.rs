//! Wave 1 capability modules enabled by Cargo features (`ui`, `web`, `docs`, `tv`).

/// Cross-platform ARIA roles, live regions, and table accessibility semantics.
#[cfg(any(feature = "ui", feature = "web-accessibility"))]
pub use nativeview_accessibility as accessibility;
/// Web DOM & SSR leaf adapters for `nv.table_semantics` and `nv.set_semantics`.
#[cfg(feature = "web-accessibility")]
pub use nativeview_accessibility_web as accessibility_web;
/// Adaptive system paint colors and semantic tones across platforms.
#[cfg(feature = "ui")]
pub use nativeview_adaptive_paint as adaptive_paint;
/// Zero-cost animated vector icon packs (`NVAP` v1) and runtime registry built on `nv.res.lottie`.
#[cfg(feature = "ui")]
pub use nativeview_animated_icons as animated_icons;
/// Compile-time `animated_icon!()` and `animated_icon_pack!()` proc-macros.
#[cfg(feature = "ui")]
pub use nativeview_animated_icons_macros as animated_icons_macros;
/// Native button (`nv.button`) and unstyled pressable (`nv.pressable`) module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_button as button;
/// Skia leaf adapter painting standalone `nv.button` nodes (`ButtonSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_button_skia as button_skia;
/// Terminal leaf adapter painting standalone `nv.button` nodes (`ButtonTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_button_tui as button_tui;
/// Web DOM & SSR leaf adapters for `nv.button` and `nv.pressable`.
#[cfg(feature = "web-controls")]
pub use nativeview_button_web as button_web;
/// Declarative 2D Canvas table (`nv.canvas`), `CanvasPainter`, and `DrawList`.
#[cfg(any(feature = "desktop", feature = "tui"))]
pub use nativeview_canvas as canvas;
/// Skia leaf adapter painting `nv.canvas` nodes (`CanvasSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_canvas_skia as canvas_skia;
/// Terminal leaf adapter painting `nv.canvas` nodes (`CanvasTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_canvas_tui as canvas_tui;
/// Pure-Rust data-visualization module (line, bar, area, heatmap, squarified treemap).
#[cfg(any(feature = "ui", feature = "tui"))]
pub use nativeview_charts as charts;
/// Terminal leaf adapter painting `nv.chart` nodes (`ChartsTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_charts_tui as charts_tui;
/// Tri-state native checkbox (`nv.checkbox`) schema, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_checkbox as checkbox;
/// Skia leaf adapter painting standalone `nv.checkbox` controls (`CheckboxSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_checkbox_skia as checkbox_skia;
/// Terminal leaf adapter painting standalone `nv.checkbox` controls (`CheckboxTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_checkbox_tui as checkbox_tui;
/// Web DOM & SSR leaf adapter for `nv.checkbox` (`CheckboxWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_checkbox_web as checkbox_web;
/// Cross-platform OS clipboard Direct-FFI capability module.
#[cfg(feature = "docs")]
pub use nativeview_clipboard as clipboard;
/// Native color picker (`nv.color_picker`) schema, hex codec, `ColorPickerEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_color_picker as color_picker;
/// Skia leaf adapter painting standalone `nv.color_picker` swatches (`ColorPickerSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_color_picker_skia as color_picker_skia;
/// Terminal leaf adapter painting standalone `nv.color_picker` swatches (`ColorPickerTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_color_picker_tui as color_picker_tui;
/// Web DOM & SSR leaf adapter for `nv.color_picker` (`ColorPickerWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_color_picker_web as color_picker_web;
/// Native date picker (`nv.date_picker`) schema, calendar helpers, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_date_picker as date_picker;
/// Skia leaf adapter painting standalone `nv.date_picker` controls (`DatePickerSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_date_picker_skia as date_picker_skia;
/// Terminal leaf adapter painting standalone `nv.date_picker` controls (`DatePickerTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_date_picker_tui as date_picker_tui;
/// Web DOM & SSR leaf adapter for `nv.date_picker` (`DatePickerWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_date_picker_web as date_picker_web;
/// OS-native live countdown/relative date text formatting module.
#[cfg(any(feature = "ui", feature = "tui"))]
pub use nativeview_date_text as date_text;
/// Terminal leaf adapter painting `nv.date_text` nodes (`DateTextTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_date_text_tui as date_text_tui;
/// Radial, arc, and linear gauge indicator module.
#[cfg(any(feature = "ui", feature = "tui"))]
pub use nativeview_gauge as gauge;
/// Terminal leaf adapter painting `nv.gauge` nodes (`GaugeTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_gauge_tui as gauge_tui;
/// Composable multi-touch and trackpad gestures: recognizers, composition, cross-node
/// relations, and (`ui`) the `view!` modifiers (`gestures::view::NodeGestureExt`).
#[cfg(any(feature = "ui", feature = "desktop"))]
pub use nativeview_gestures as gestures;
/// Generic retained instanced 2D GPU canvas (`GpuScene2D`, `Camera2D`, `GlyphAtlas`).
#[cfg(any(feature = "gpu-canvas-skia", feature = "tui"))]
pub use nativeview_gpu_canvas as gpu_canvas;
/// Skia external-texture GPU surface bridge (`GpuSurfaceSkiaSystem`, `CosmicGlyphRasterizer`).
#[cfg(feature = "gpu-canvas-skia")]
pub use nativeview_gpu_canvas_skia as gpu_canvas_skia;
/// Terminal leaf adapter presenting `nv.gpu_surface` frames (`GpuCanvasTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_gpu_canvas_tui as gpu_canvas_tui;
/// Async image decoding, fit/sampling modes, and `ImageSrc` table module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-image"))]
pub use nativeview_image as image;
/// Skia direct-paint leaf adapter for `nv.image` (`ImageSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_image_skia as image_skia;
/// Terminal leaf adapter painting `nv.image` nodes (`ImageTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_image_tui as image_tui;
/// Web DOM & SSR leaf adapter for `nv.image` (`ImageWebSystem`).
#[cfg(feature = "web-image")]
pub use nativeview_image_web as image_web;
/// Interactive Web island hydration boundary module.
#[cfg(any(feature = "web-core", feature = "docs"))]
pub use nativeview_island as island;
/// External URL opening and inbound OS deep-link capability module.
#[cfg(any(feature = "ui", feature = "web-link"))]
pub use nativeview_linking as linking;
/// Web DOM & SSR leaf adapter for `nv.link` (`LinkWebSystem`).
#[cfg(feature = "web-link")]
pub use nativeview_linking_web as linking_web;
/// Aspect-ratio media fit & crop rectangle math shared by images, video, and camera.
#[cfg(feature = "ui")]
pub use nativeview_media_fit as media_fit;
/// Declarative spring and keyframe motion animation module.
#[cfg(any(feature = "ui", feature = "tui", feature = "web-motion"))]
pub use nativeview_motion as motion;
/// Web DOM & SSR leaf adapter for `nv.motion` (`MotionWebSystem`).
#[cfg(feature = "web-motion")]
pub use nativeview_motion_web as motion_web;
/// Background pattern style table and builders (filters and backdrop filters are core
/// `TypedStyle` properties).
#[cfg(feature = "web-paint-effects")]
pub use nativeview_paint_effects as paint_effects;
/// Web stylesheet adapters for the paint effects module.
#[cfg(feature = "web-paint-effects")]
pub use nativeview_paint_effects_web as paint_effects_web;
/// Determinate and indeterminate progress indicator module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_progress as progress;
/// Skia leaf adapter painting `nv.progress` bars (`ProgressSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_progress_skia as progress_skia;
/// Terminal leaf adapter painting `nv.progress` bars (`ProgressTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_progress_tui as progress_tui;
/// Web DOM & SSR leaf adapter for `nv.progress` (`ProgressWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_progress_web as progress_web;
/// Configurable deceleration, rubber-band, and snap scroll-physics module.
#[cfg(any(feature = "ui", feature = "desktop"))]
pub use nativeview_scroll_physics as scroll_physics;
/// Native segmented control (`nv.segmented_control`) schema, `SegmentedOptions` resource, `SegmentedControlEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_segmented_control as segmented_control;
/// Skia leaf adapter painting standalone `nv.segmented_control` controls (`SegmentedControlSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_segmented_control_skia as segmented_control_skia;
/// Terminal leaf adapter painting standalone `nv.segmented_control` controls (`SegmentedControlTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_segmented_control_tui as segmented_control_tui;
/// Web DOM & SSR leaf adapter for `nv.segmented_control` (`SegmentedControlWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_segmented_control_web as segmented_control_web;
/// Native select (`nv.select`) schema, `SelectOptions` resource, `SelectEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_select as select;
/// Skia leaf adapter painting standalone `nv.select` controls (`SelectSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_select_skia as select_skia;
/// Terminal leaf adapter painting standalone `nv.select` controls (`SelectTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_select_tui as select_tui;
/// Web DOM & SSR leaf adapter for `nv.select` (`SelectWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_select_web as select_web;
/// Shader preset and custom WGSL surface table (`nv.shader`) module.
#[cfg(feature = "tui")]
pub use nativeview_shader as shader;
/// Terminal leaf adapter painting `nv.shader` surfaces (`ShaderTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_shader_tui as shader_tui;
/// Native OS share sheet capability module (`ShareService`, `SharePayload`, `ShareResult`).
#[cfg(feature = "ui")]
pub use nativeview_share as share;
/// Platform-aware keyboard shortcut registration and chord matching module.
#[cfg(feature = "ui")]
pub use nativeview_shortcuts as shortcuts;
/// Native slider (`nv.slider`) schema, `SliderEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_slider as slider;
/// Skia leaf adapter painting standalone `nv.slider` controls (`SliderSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_slider_skia as slider_skia;
/// Terminal leaf adapter painting standalone `nv.slider` controls (`SliderTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_slider_tui as slider_tui;
/// Web DOM & SSR leaf adapter for `nv.slider` (`SliderWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_slider_web as slider_web;
/// Native OS launch screen hold, geometry metrics, and handoff transitions (`SplashService`, `SplashHandoff`).
#[cfg(feature = "ui")]
pub use nativeview_splash as splash;
/// Native stepper (`nv.stepper`) schema, `StepperEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_stepper as stepper;
/// Skia leaf adapter painting standalone `nv.stepper` controls (`StepperSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_stepper_skia as stepper_skia;
/// Terminal leaf adapter painting standalone `nv.stepper` controls (`StepperTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_stepper_tui as stepper_tui;
/// Web DOM & SSR leaf adapter for `nv.stepper` (`StepperWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_stepper_web as stepper_web;
/// Retained vector picture (`nv.svg`) module.
#[cfg(any(feature = "tui", feature = "web-svg"))]
pub use nativeview_svg as svg;
/// Terminal leaf adapter painting `nv.svg` vector graphics (`SvgTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_svg_tui as svg_tui;
/// Web DOM & SSR leaf adapter for `nv.svg` (`SvgWebSystem`).
#[cfg(feature = "web-svg")]
pub use nativeview_svg_web as svg_web;
/// OS appearance polarity, locale, and reduced-motion detection module.
#[cfg(feature = "docs")]
pub use nativeview_system_env as system_env;
/// Native single/multi-line text input, IME, selection, and autofill hints module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_text_input as text_input;
/// Skia direct-paint renderer and editing host for `nativeview-text-input` (`nv.text_input`).
#[cfg(feature = "desktop")]
pub use nativeview_text_input_skia as text_input_skia;
/// Terminal direct-paint renderer and editing host for `nv.text_input` (`TextInputTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_text_input_tui as text_input_tui;
/// Web DOM & SSR leaf adapter for `nv.text_input` (`TextInputWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_text_input_web as text_input_web;
/// Native time picker (`nv.time_picker`) schema, wall-clock helpers, `TimePickerEvent` ABI, policy, and layout hook module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_time_picker as time_picker;
/// Skia leaf adapter painting standalone `nv.time_picker` controls (`TimePickerSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_time_picker_skia as time_picker_skia;
/// Terminal leaf adapter painting standalone `nv.time_picker` controls (`TimePickerTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_time_picker_tui as time_picker_tui;
/// Web DOM & SSR leaf adapter for `nv.time_picker` (`TimePickerWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_time_picker_web as time_picker_web;
/// Accessible switch/checkbox toggle primitive module.
#[cfg(any(feature = "ui", feature = "desktop", feature = "tui", feature = "web-controls"))]
pub use nativeview_toggle as toggle;
/// Skia leaf adapter painting standalone `nv.toggle` switches (`ToggleSkiaSystem`).
#[cfg(feature = "desktop")]
pub use nativeview_toggle_skia as toggle_skia;
/// Terminal leaf adapter painting standalone `nv.toggle` switches (`ToggleTuiSystem`).
#[cfg(feature = "tui")]
pub use nativeview_toggle_tui as toggle_tui;
/// Web DOM & SSR leaf adapter for `nv.toggle` (`ToggleWebSystem`).
#[cfg(feature = "web-controls")]
pub use nativeview_toggle_web as toggle_web;
/// 2D geometric spatial focus navigation for TV remotes and gamepads.
#[cfg(feature = "tv")]
pub use nativeview_tv as tv;
/// Cross-platform browser OAuth / SSO authentication capability module.
#[cfg(feature = "ui")]
pub use nativeview_web_auth as web_auth;
/// Semantic HTML5 tag & attribute table module for web/SSR targets.
#[cfg(any(feature = "ui", feature = "web-html"))]
pub use nativeview_web_html as web_html;
/// Web DOM leaf rendering `nativeview-web-html` semantic tags.
#[cfg(feature = "web-html")]
pub use nativeview_web_html_web as web_html_web;
