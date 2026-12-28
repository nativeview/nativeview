//! Runs apps in a terminal, and registers all standard TUI capability leaves, cell-sized measure
//! hooks, and motion compositor frame hooks on a [`TuiBackend`].

use std::sync::Arc;

use nativeview_backend_tui::TuiBackend;
use nativeview_tui_app::{TuiAppSource, TuiSystems};
use nativeview_canvas::DirectCanvasRegistry;
use nativeview_charts_tui::ChartsTuiCache;
use nativeview_gauge_tui::GaugeTuiCache;
use nativeview_gpu_canvas::GpuSurfaceFrameHub;
use nativeview_image::ImageCache;
use nativeview_layout::StoreLayoutEngine;
use nativeview_svg_tui::SvgTuiCache;
use nativeview_view::View;

pub use nativeview_backend_tui::ScreenMode;
pub use nativeview_tui_app::{ScreenReaderMode, TuiAppOptions, TuiSnapshot};

/// Installs or clears the process-wide wake sink triggered when an async `ImageTuiSystem`
/// background fetch/decode finishes.
pub fn set_shared_image_wake_sink(sink: Option<Arc<dyn Fn() + Send + Sync>>) {
    nativeview_image_tui::set_shared_wake_sink(sink);
}

/// All standard controls, for [`nativeview_tui_app`].
pub const STANDARD_SYSTEMS: TuiSystems = TuiSystems {
    register: register_standard_tui_systems,
    set_wake: set_shared_image_wake_sink,
};

/// Runs an app in the terminal of this process until it quits, and restores the terminal.
///
/// `Ctrl+C` quits unless the app or a text field uses it. The app follows the light or dark mode
/// of the terminal unless `options` pin one.
///
/// # Errors
///
/// When the process has no terminal or a frame does not commit.
///
/// # Examples
///
/// ```no_run
/// use nativeview::tui::{run_reactive_app, TuiAppOptions};
/// use nativeview::view::Text;
///
/// run_reactive_app(TuiAppOptions::default(), || Text("Hello, terminal"))?;
/// # Ok::<(), String>(())
/// ```
pub fn run_reactive_app<V: View + 'static>(
    options: TuiAppOptions,
    root: impl FnOnce() -> V + 'static,
) -> Result<(), String> {
    nativeview_tui_app::run(TuiAppSource::from_view(root), options, STANDARD_SYSTEMS)
}

/// Draws one frame of an app as a terminal of `cols` by `rows` cells shows it, without one.
///
/// # Errors
///
/// When the frame does not commit.
///
/// # Examples
///
/// ```
/// use nativeview::tui::{render_reactive_snapshot, TuiAppOptions};
/// use nativeview::view::Text;
///
/// let frame = render_reactive_snapshot(&TuiAppOptions::default(), 20, 3, || Text("Hello"))?;
/// assert!(frame.text.contains("Hello"));
/// # Ok::<(), String>(())
/// ```
pub fn render_reactive_snapshot<V: View + 'static>(
    options: &TuiAppOptions,
    cols: u16,
    rows: u16,
    root: impl FnOnce() -> V + 'static,
) -> Result<TuiSnapshot, String> {
    let source = TuiAppSource::from_view(root);
    nativeview_tui_app::snapshot(source, options, STANDARD_SYSTEMS, cols, rows)
}

/// Composable configuration builder for registering standard NativeView TUI module leaves with
/// custom registries, frame hubs, and raster caches.
///
/// Mirrors [`crate::desktop::SkiaDesktopBridgeBuilder`] so terminal apps and isolated tests can
/// inject custom [`DirectCanvasRegistry`], [`GpuSurfaceFrameHub`], [`ImageCache`],
/// [`ChartsTuiCache`], [`GaugeTuiCache`], or [`SvgTuiCache`] instances without manually wiring
/// all 20 leaves.
#[derive(Clone)]
pub struct TuiSystemsConfig {
    canvas_direct: Option<DirectCanvasRegistry>,
    gpu_surface_hub: Option<Arc<GpuSurfaceFrameHub>>,
    image_cache: Option<Arc<ImageCache>>,
    charts_cache: Option<Arc<ChartsTuiCache>>,
    gauge_cache: Option<Arc<GaugeTuiCache>>,
    svg_cache: Option<Arc<SvgTuiCache>>,
    include_motion: bool,
}

impl Default for TuiSystemsConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl TuiSystemsConfig {
    /// Creates a default configuration using each module's shared cache/hub and enabling motion
    /// compositor frame hooks.
    #[must_use]
    pub fn new() -> Self {
        Self {
            canvas_direct: None,
            gpu_surface_hub: None,
            image_cache: None,
            charts_cache: None,
            gauge_cache: None,
            svg_cache: None,
            include_motion: true,
        }
    }

    /// Binds an in-process [`DirectCanvasRegistry`] to `CanvasTuiSystem`.
    #[must_use]
    pub fn with_canvas_direct(mut self, direct: DirectCanvasRegistry) -> Self {
        self.canvas_direct = Some(direct);
        self
    }

    /// Binds an explicit [`GpuSurfaceFrameHub`] to `GpuCanvasTuiSystem`.
    #[must_use]
    pub fn with_gpu_surface_hub(mut self, hub: Arc<GpuSurfaceFrameHub>) -> Self {
        self.gpu_surface_hub = Some(hub);
        self
    }

    /// Binds an explicit [`ImageCache`] to `ImageTuiSystem`.
    #[must_use]
    pub fn with_image_cache(mut self, cache: Arc<ImageCache>) -> Self {
        self.image_cache = Some(cache);
        self
    }

    /// Binds an explicit [`ChartsTuiCache`] to `ChartsTuiSystem`.
    #[must_use]
    pub fn with_charts_cache(mut self, cache: Arc<ChartsTuiCache>) -> Self {
        self.charts_cache = Some(cache);
        self
    }

    /// Binds an explicit [`GaugeTuiCache`] to `GaugeTuiSystem`.
    #[must_use]
    pub fn with_gauge_cache(mut self, cache: Arc<GaugeTuiCache>) -> Self {
        self.gauge_cache = Some(cache);
        self
    }

    /// Binds an explicit [`SvgTuiCache`] to `SvgTuiSystem`.
    #[must_use]
    pub fn with_svg_cache(mut self, cache: Arc<SvgTuiCache>) -> Self {
        self.svg_cache = Some(cache);
        self
    }

    /// Controls whether `MotionDriver` and `MotionValueHook` are registered alongside the table
    /// systems (defaults to `true`).
    #[must_use]
    pub fn with_motion(mut self, enabled: bool) -> Self {
        self.include_motion = enabled;
        self
    }

    /// Registers the configured TUI table systems and cell-sized measure hooks on `backend`
    /// without registering motion frame hooks.
    ///
    /// Call once during backend initialization. Do not re-run on terminal resize or
    /// [`TuiBackend::set_cell_metrics`]: all TUI measure hooks resolve live cell metrics
    /// dynamically through `ctx.text_measurer`, and re-registering replaces stateful systems
    /// (such as `TextInputTuiSystem`, `CanvasTuiSystem`, and `ShaderTuiSystem`), discarding
    /// active editing state and scratch pools.
    pub fn register_table_systems_on<L: StoreLayoutEngine>(&self, backend: &mut TuiBackend<L>) {
        nativeview_button_tui::register_on(backend);
        if let Some(direct) = &self.canvas_direct {
            nativeview_canvas_tui::register_on_with_direct(backend, direct.clone());
        } else {
            nativeview_canvas_tui::register_on(backend);
        }
        if let Some(cache) = &self.charts_cache {
            nativeview_charts_tui::register_on_with_cache(backend, Arc::clone(cache));
        } else {
            nativeview_charts_tui::register_on(backend);
        }
        nativeview_checkbox_tui::register_on(backend);
        nativeview_toggle_tui::register_on(backend);
        nativeview_select_tui::register_on(backend);
        nativeview_date_picker_tui::register_on(backend);
        nativeview_date_text_tui::register_on(backend);
        nativeview_time_picker_tui::register_on(backend);
        nativeview_color_picker_tui::register_on(backend);
        if let Some(cache) = &self.gauge_cache {
            nativeview_gauge_tui::register_on_with_cache(backend, Arc::clone(cache));
        } else {
            nativeview_gauge_tui::register_on(backend);
        }
        if let Some(hub) = &self.gpu_surface_hub {
            nativeview_gpu_canvas_tui::register_on_with_hub(backend, Arc::clone(hub));
        } else {
            nativeview_gpu_canvas_tui::register_on(backend);
        }
        if let Some(cache) = &self.image_cache {
            nativeview_image_tui::register_on_with_cache(backend, Arc::clone(cache));
        } else {
            nativeview_image_tui::register_on(backend);
        }
        nativeview_text_input_tui::register_on(backend);
        nativeview_shader_tui::register_on(backend);
        nativeview_slider_tui::register_on(backend);
        nativeview_progress_tui::register_on(backend);
        nativeview_stepper_tui::register_on(backend);
        if let Some(cache) = &self.svg_cache {
            nativeview_svg_tui::register_on_with_cache(backend, Arc::clone(cache));
        } else {
            nativeview_svg_tui::register_on(backend);
        }
        nativeview_segmented_control_tui::register_on(backend);
    }

    /// Registers all configured TUI table systems, measure hooks, and (when enabled) motion
    /// compositor frame hooks on `backend`.
    pub fn register_on<L: StoreLayoutEngine>(&self, backend: &mut TuiBackend<L>) {
        self.register_table_systems_on(backend);
        if self.include_motion {
            backend.register_frame_hook(nativeview_motion::MotionDriver::new());
            backend.register_frame_hook(nativeview_motion::MotionValueHook::new(
                nativeview_motion::MotionValues::global(),
            ));
        }
    }
}

/// Registers all standard NativeView TUI module leaves (`ButtonTuiSystem`, `CanvasTuiSystem`,
/// `ChartsTuiSystem`, `CheckboxTuiSystem`, `ToggleTuiSystem`, `SelectTuiSystem`,
/// `DatePickerTuiSystem`, `DateTextTuiSystem`, `TimePickerTuiSystem`, `ColorPickerTuiSystem`,
/// `GaugeTuiSystem`, `GpuCanvasTuiSystem`, `ImageTuiSystem`, `TextInputTuiSystem`,
/// `ShaderTuiSystem`, `SliderTuiSystem`, `ProgressTuiSystem`, `StepperTuiSystem`,
/// `SvgTuiSystem`, `SegmentedControlTuiSystem`), their cell-multiple measure hooks, and
/// `MotionDriver` / `MotionValueHook` on `backend`.
///
/// Call once during backend setup; measure hooks automatically observe runtime
/// [`TuiBackend::set_cell_metrics`] updates without re-registration.
pub fn register_standard_tui_systems<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    TuiSystemsConfig::new().register_on(backend);
}

/// Registers only the standard TUI `TuiTableSystem` leaves and cell-sized measure hooks (without
/// motion compositor frame hooks).
///
/// Call once during backend initialization. Do not call again after
/// [`TuiBackend::set_cell_metrics`]: measure hooks read live metrics dynamically from
/// `ctx.text_measurer`, whereas re-registering replaces stateful systems (`TextInputTuiSystem`,
/// `CanvasTuiSystem`, `ShaderTuiSystem`, `GpuCanvasTuiSystem`) and discards active edits, focus
/// state, and scratch pools.
pub fn register_standard_tui_table_systems<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    TuiSystemsConfig::new().register_table_systems_on(backend);
}
