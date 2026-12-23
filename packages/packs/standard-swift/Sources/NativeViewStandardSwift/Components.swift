import NativeViewButtonWatchOS
import NativeViewCanvasWatchOS
import NativeViewChartsWatchOS
import NativeViewContextMenuWatchOS
import NativeViewCheckboxWatchOS
import NativeViewDateTextWatchOS
import NativeViewGaugeWatchOS
import NativeViewGlassWatchOS
import NativeViewImageWatchOS
import NativeViewProgressWatchOS
import NativeViewSegmentedControlWatchOS
import NativeViewSelectWatchOS
import NativeViewShaderWatchOS
import NativeViewSliderWatchOS
import NativeViewStepperWatchOS
import NativeViewSvgWatchOS
import NativeViewTextInputWatchOS
import NativeViewTimePickerWatchOS
import NativeViewToggleWatchOS
import NativeViewWatchOS

/// Registers the 19 watchOS-capable SwiftUI paint & interactive overlay module leaves (`nv.svg`,
/// `nv.image`, `nv.canvas`, `nv.shader`, `nv.toggle`, `nv.gauge`, `nv.progress`, `nv.checkbox`,
/// `nv.slider`, `nv.select`, `nv.time_picker`, `nv.stepper`, `nv.segmented_control`,
/// `nv.date_text`, `nv.chart`, `nv.text_input`, `nv.button`, `nv.pressable`, `nv.glass`, and
/// `nv.context_menu`). On iOS, iPadOS, macOS, tvOS, and visionOS, `NativeViewApple` renders
/// directly through UIKit / AppKit + Core Animation.
public enum NvStandardComponents {
    /// Registers all 7 watchOS `PaintComponent` modules and 13 overlay components onto `registry`.
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([
            NvSvgPaintComponent(), NvImagePaintComponent(), NvCanvasPaintComponent(),
            NvShaderSwiftUIPaintComponent(), NvGaugePaintComponent(),
            NvDateTextPaintComponent(), NvChartPaintComponent(),
        ])
        registry.registerOverlays([
            NvTextInputOverlayComponent(), NvButtonOverlayComponent(), NvPressableOverlayComponent(),
            NvToggleOverlayComponent(),
            NvProgressOverlayComponent(), NvCheckboxOverlayComponent(), NvSliderOverlayComponent(),
            NvSelectOverlayComponent(),
            NvTimePickerOverlayComponent(), NvStepperOverlayComponent(),
            NvSegmentedControlOverlayComponent(),
            NvGlassOverlayComponent(),
            NvContextMenuOverlayComponent(),
        ])
    }

    /// Creates a new `NvSwiftUIComponentRegistry` pre-populated with all 20 watchOS components.
    public static func makeRegistry() -> NvSwiftUIComponentRegistry {
        let registry = NvSwiftUIComponentRegistry()
        register(on: registry)
        return registry
    }
}

public extension NvSceneStore {
    /// Registers the standard watchOS `PaintComponent` and overlay modules on this store.
    func registerStandardComponents() { NvStandardComponents.register(on: components) }
}

public extension NvSurfaceController {
    /// Registers the standard watchOS `PaintComponent` and overlay modules on this controller's store.
    func registerStandardComponents() { store.registerStandardComponents() }
}
