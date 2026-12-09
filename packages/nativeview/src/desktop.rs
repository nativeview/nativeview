//! Batteries-included Skia desktop host bridge and composable [`SkiaDesktopBridgeBuilder`]
//! registering standard NativeView module Skia systems (`TextInputSkiaSystem`,
//! `ImageSkiaSystem` + `ImageMeasureHook`, `CanvasSkiaSystem`, `ProgressSkiaSystem`, and optional
//! `GpuSurfaceSkiaSystem` + `GpuSurfaceFrameHub`).

use std::path::PathBuf;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    MinimalDesktopHostBridge, ShellSkiaBackend,
};
use nativeview_button::{Button as ButtonTable, ButtonMeasureHook};
use nativeview_button_skia::ButtonSkiaSystem;
use nativeview_checkbox::{Checkbox as CheckboxTable, CheckboxMeasureHook};
use nativeview_checkbox_skia::CheckboxSkiaSystem;
use nativeview_color_picker::{ColorPicker as ColorPickerTable, ColorPickerMeasureHook};
use nativeview_color_picker_skia::ColorPickerSkiaSystem;
use nativeview_date_picker::{DatePicker as DatePickerTable, DatePickerMeasureHook};
use nativeview_date_picker_skia::DatePickerSkiaSystem;
use nativeview_canvas::DirectCanvasRegistry;
use nativeview_canvas_skia::CanvasSkiaSystem;
#[cfg(feature = "gpu-canvas-skia")]
use nativeview_gpu_canvas::GpuSurfaceFrameHub;
#[cfg(feature = "gpu-canvas-skia")]
use nativeview_gpu_canvas_skia::{install_shared_font_provider, GpuSurfaceSkiaSystem};
use nativeview_image::{DecodeMode, Image, ImageCache, ImageMeasureHook};
use nativeview_image_skia::ImageSkiaSystem;
use nativeview_interop::{AppPresence, SurfacePresentation};
use nativeview_layout::StoreLayoutEngine;
use nativeview_progress::{Progress as ProgressTable, ProgressMeasureHook};
use nativeview_progress_skia::ProgressSkiaSystem;
use nativeview_segmented_control::{
    SegmentedControl as SegmentedControlTable, SegmentedControlMeasureHook,
};
use nativeview_segmented_control_skia::SegmentedControlSkiaSystem;
use nativeview_select::{Select as SelectTable, SelectMeasureHook};
use nativeview_select_skia::SelectSkiaSystem;
use nativeview_slider::{Slider as SliderTable, SliderMeasureHook};
use nativeview_slider_skia::SliderSkiaSystem;
use nativeview_stepper::{Stepper as StepperTable, StepperMeasureHook};
use nativeview_stepper_skia::StepperSkiaSystem;
use nativeview_store::NvTable;
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_time_picker::{TimePicker as TimePickerTable, TimePickerMeasureHook};
use nativeview_time_picker_skia::TimePickerSkiaSystem;
use nativeview_toggle::{Toggle as ToggleTable, ToggleMeasureHook};
use nativeview_toggle_skia::ToggleSkiaSystem;
use nativeview_view::View;

type BackendConfigureHook = Arc<dyn Fn(&mut ShellSkiaBackend) + Send + Sync>;

fn register_standard_skia_systems_with_canvas<L: StoreLayoutEngine>(
    backend: &mut SkiaBackend<L>,
    canvas_sys: CanvasSkiaSystem,
) {
    backend
        .register_table_system(TextInputSkiaSystem::new())
        .register_table_system(ButtonSkiaSystem)
        .register_table_system(CheckboxSkiaSystem)
        .register_table_system(ColorPickerSkiaSystem)
        .register_table_system(DatePickerSkiaSystem)
        .register_table_system(SegmentedControlSkiaSystem)
        .register_table_system(SelectSkiaSystem)
        .register_table_system(SliderSkiaSystem)
        .register_table_system(StepperSkiaSystem)
        .register_table_system(TimePickerSkiaSystem)
        .register_table_system(ToggleSkiaSystem)
        .register_table_system(ImageSkiaSystem::new())
        .register_table_system(canvas_sys)
        .register_table_system(ProgressSkiaSystem::new());
    backend.register_measure_hook(Image::slot(), Arc::new(ImageMeasureHook));
    backend.register_measure_hook(ButtonTable::slot(), Arc::new(ButtonMeasureHook));
    backend.register_measure_hook(CheckboxTable::slot(), Arc::new(CheckboxMeasureHook));
    backend.register_measure_hook(ColorPickerTable::slot(), Arc::new(ColorPickerMeasureHook));
    backend.register_measure_hook(DatePickerTable::slot(), Arc::new(DatePickerMeasureHook));
    backend.register_measure_hook(
        SegmentedControlTable::slot(),
        Arc::new(SegmentedControlMeasureHook),
    );
    backend.register_measure_hook(SelectTable::slot(), Arc::new(SelectMeasureHook));
    backend.register_measure_hook(SliderTable::slot(), Arc::new(SliderMeasureHook));
    backend.register_measure_hook(StepperTable::slot(), Arc::new(StepperMeasureHook));
    backend.register_measure_hook(TimePickerTable::slot(), Arc::new(TimePickerMeasureHook));
    backend.register_measure_hook(ToggleTable::slot(), Arc::new(ToggleMeasureHook));
    backend.register_measure_hook(ProgressTable::slot(), Arc::new(ProgressMeasureHook));
}

/// Registers all standard NativeView module Skia systems (`TextInputSkiaSystem`,
/// `ButtonSkiaSystem`, `CheckboxSkiaSystem`, `DatePickerSkiaSystem`, `SelectSkiaSystem`,
/// `SliderSkiaSystem`, `ToggleSkiaSystem`, `ImageSkiaSystem`, `CanvasSkiaSystem`,
/// `ProgressSkiaSystem`) and their layout measure hooks on `backend`.
pub fn register_standard_skia_systems<L: StoreLayoutEngine>(backend: &mut SkiaBackend<L>) {
    register_standard_skia_systems_with_canvas(backend, CanvasSkiaSystem::new());
}

/// Composable builder constructing a [`StandardSkiaDesktopBridge`] with standard NativeView module
/// Skia systems, optional synchronous image decode (for headless `--shot` captures), optional
/// [`DirectCanvasRegistry`], optional zero-copy GPU external surfaces (`gpu-canvas-skia`), and
/// arbitrary custom backend hooks.
#[derive(Default)]
pub struct SkiaDesktopBridgeBuilder {
    sync_image_decode: bool,
    canvas_direct: Option<DirectCanvasRegistry>,
    #[cfg(feature = "gpu-canvas-skia")]
    gpu_surface_hub: Option<Arc<GpuSurfaceFrameHub>>,
    extra_hooks: Vec<BackendConfigureHook>,
}

impl SkiaDesktopBridgeBuilder {
    /// Creates a new builder preconfigured with all standard Skia module systems.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Forces synchronous image decoding on [`ImageCache::shared()`] when `sync` is `true`
    /// (recommended for headless `--shot` captures so encoded assets resolve on frame 1).
    #[must_use]
    pub fn with_sync_image_decode(mut self, sync: bool) -> Self {
        self.sync_image_decode = sync;
        self
    }

    /// Attaches an in-process [`DirectCanvasRegistry`] to [`CanvasSkiaSystem`].
    #[must_use]
    pub fn with_canvas_direct(mut self, registry: DirectCanvasRegistry) -> Self {
        self.canvas_direct = Some(registry);
        self
    }

    /// Registers [`GpuSurfaceSkiaSystem`] and binds `hub` as an external frame source on every
    /// created [`ShellSkiaBackend`].
    #[cfg(feature = "gpu-canvas-skia")]
    #[must_use]
    pub fn with_gpu_surface(mut self, hub: Arc<GpuSurfaceFrameHub>) -> Self {
        let _ = install_shared_font_provider();
        self.gpu_surface_hub = Some(hub);
        self
    }

    /// Convenience shorthand registering [`GpuSurfaceSkiaSystem`] with
    /// [`GpuSurfaceFrameHub::shared()`].
    #[cfg(feature = "gpu-canvas-skia")]
    #[must_use]
    pub fn with_shared_gpu_surface(self) -> Self {
        let _ = install_shared_font_provider();
        self.with_gpu_surface(GpuSurfaceFrameHub::shared())
    }

    /// Appends a custom hook invoked on every [`ShellSkiaBackend`] after standard module systems
    /// are registered.
    #[must_use]
    pub fn with_configure_hook(
        mut self,
        hook: impl Fn(&mut ShellSkiaBackend) + Send + Sync + 'static,
    ) -> Self {
        self.extra_hooks.push(Arc::new(hook));
        self
    }

    /// Finalizes the builder into an `Arc<StandardSkiaDesktopBridge>`.
    #[must_use]
    pub fn build(self) -> Arc<StandardSkiaDesktopBridge> {
        if self.sync_image_decode {
            ImageCache::shared().set_decode_mode(DecodeMode::Sync);
        }
        Arc::new(StandardSkiaDesktopBridge {
            inner: MinimalDesktopHostBridge::new(),
            sync_image_decode: self.sync_image_decode,
            canvas_direct: self.canvas_direct,
            #[cfg(feature = "gpu-canvas-skia")]
            gpu_surface_hub: self.gpu_surface_hub,
            extra_hooks: self.extra_hooks,
        })
    }
}

/// Standard desktop host bridge wrapping [`MinimalDesktopHostBridge`] and registering standard
/// NativeView Skia module systems (`TextInputSkiaSystem`, `ImageSkiaSystem` + `ImageMeasureHook`,
/// `CanvasSkiaSystem`, `ProgressSkiaSystem`, plus any optional GPU surface hub or custom hooks
/// configured via [`SkiaDesktopBridgeBuilder`]).
pub struct StandardSkiaDesktopBridge {
    inner: Arc<MinimalDesktopHostBridge>,
    sync_image_decode: bool,
    canvas_direct: Option<DirectCanvasRegistry>,
    #[cfg(feature = "gpu-canvas-skia")]
    gpu_surface_hub: Option<Arc<GpuSurfaceFrameHub>>,
    extra_hooks: Vec<BackendConfigureHook>,
}

impl StandardSkiaDesktopBridge {
    /// Creates a default [`StandardSkiaDesktopBridge`] with all standard Skia module systems.
    #[must_use]
    pub fn new() -> Arc<Self> {
        SkiaDesktopBridgeBuilder::new().build()
    }

    /// Returns a [`SkiaDesktopBridgeBuilder`] for customizing image decoding, direct canvas
    /// callbacks, GPU external surfaces, or extra backend hooks.
    #[must_use]
    pub fn builder() -> SkiaDesktopBridgeBuilder {
        SkiaDesktopBridgeBuilder::new()
    }
}

impl DesktopHostBridge for StandardSkiaDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        self.inner.core_services()
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        if self.sync_image_decode {
            ImageCache::shared().set_decode_mode(DecodeMode::Sync);
        }
        let canvas_sys = match &self.canvas_direct {
            Some(reg) => CanvasSkiaSystem::with_direct(reg.clone()),
            None => CanvasSkiaSystem::new(),
        };
        register_standard_skia_systems_with_canvas(backend, canvas_sys);

        #[cfg(feature = "gpu-canvas-skia")]
        if let Some(hub) = &self.gpu_surface_hub {
            backend.register_table_system(GpuSurfaceSkiaSystem::with_hub(Arc::clone(hub)));
            let source: Arc<GpuSurfaceFrameHub> = Arc::clone(hub);
            let _handle = backend.register_external_frame_source(source);
        }

        for hook in &self.extra_hooks {
            hook(backend);
        }
    }

    fn register_initial_surface(
        &self,
        surface_id: SurfaceId,
        surface_key: &str,
        presentation: SurfacePresentation,
        presence: AppPresence,
    ) {
        self.inner
            .register_initial_surface(surface_id, surface_key, presentation, presence);
    }

    fn on_os_surface_closed(&self, surface_id: SurfaceId) {
        self.inner.on_os_surface_closed(surface_id);
    }

    fn active_modal_blocker(&self, surface_id: SurfaceId) -> Option<SurfaceId> {
        self.inner.active_modal_blocker(surface_id)
    }
}

/// Runs an in-process reactive [`View`] in a live Skia desktop window with
/// [`StandardSkiaDesktopBridge`].
pub fn run_app<V: View + 'static>(
    options: DesktopPreviewOptions,
    root: impl FnOnce() -> V + 'static,
) -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(options, StandardSkiaDesktopBridge::new(), root)
}

/// Headlessly renders one frame of an in-process reactive [`View`] with
/// [`StandardSkiaDesktopBridge`] and writes a PNG or `P6` PPM screenshot.
pub fn render_headless_screenshot<V: View + 'static>(
    options: DesktopPreviewOptions,
    screenshot_path: PathBuf,
    root: impl FnOnce() -> V + 'static,
) -> Result<(), DesktopHostError> {
    render_reactive_headless_screenshot_with_bridge(
        options,
        screenshot_path,
        StandardSkiaDesktopBridge::new(),
        root,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[test]
    fn builder_configures_standard_systems_and_custom_hooks() {
        let hook_ran = Arc::new(AtomicBool::new(false));
        let hook_flag = Arc::clone(&hook_ran);

        let builder = SkiaDesktopBridgeBuilder::new()
            .with_sync_image_decode(true)
            .with_configure_hook(move |_backend| {
                hook_flag.store(true, Ordering::SeqCst);
            });
        #[cfg(feature = "gpu-canvas-skia")]
        let builder = builder.with_gpu_surface(Arc::new(GpuSurfaceFrameHub::new()));

        let bridge = builder.build();
        let mut backend =
            ShellSkiaBackend::with_layout(Box::new(nativeview_layout::TaffyStoreLayout::new()));
        bridge.configure_backend(&mut backend);
        assert!(hook_ran.load(Ordering::SeqCst));
    }
}
