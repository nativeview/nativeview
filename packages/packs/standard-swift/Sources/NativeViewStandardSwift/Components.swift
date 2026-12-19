import NativeViewButtonSwiftUI
import NativeViewCanvasSwiftUI
import NativeViewChartsSwiftUI
import NativeViewContextMenuSwiftUI
import NativeViewCheckboxSwiftUI
import NativeViewColorPickerSwiftUI
import NativeViewDatePickerSwiftUI
import NativeViewDateTextSwiftUI
import NativeViewGaugeSwiftUI
import NativeViewGlassSwiftUI
import NativeViewImageSwiftUI
import NativeViewLottieSwiftUI
import NativeViewNativeComponentSwiftUI
import NativeViewParticlesSwiftUI
import NativeViewProgressSwiftUI
import NativeViewSegmentedControlSwiftUI
import NativeViewSelectSwiftUI
import NativeViewShaderSwiftUI
import NativeViewSliderSwiftUI
import NativeViewStepperSwiftUI
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewTextInputSwiftUI
import NativeViewTimePickerSwiftUI
import NativeViewToggleSwiftUI
import NativeViewVideoSwiftUI
import NativeViewWebViewSwiftUI

/// Registers the standard SwiftUI paint & interactive overlay module leaves (`nv.svg`,
/// `nv.image`, `nv.canvas`, `nv.shader`, `nv.toggle`, `nv.gauge`, `nv.progress`, `nv.checkbox`,
/// `nv.slider`, `nv.select`, `nv.date_picker`, `nv.time_picker`, `nv.stepper`,
/// `nv.segmented_control`, `nv.color_picker`, `nv.date_text`, `nv.chart`, `nv.text_input`,
/// `nv.button`, `nv.pressable`, `nv.glass`, `nv.web_view`, `nv.video_player`,
/// `nv.native_component`, and `nv.context_menu`).
public enum NvStandardComponents {
    /// Registers all 7 standard visual `PaintComponent` modules and the 18 overlay components onto `registry`.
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
            NvSelectOverlayComponent(), NvDatePickerOverlayComponent(),
            NvTimePickerOverlayComponent(), NvStepperOverlayComponent(),
            NvSegmentedControlOverlayComponent(), NvColorPickerOverlayComponent(),
            NvGlassOverlayComponent(), NvLottieOverlayComponent(), NvParticlesOverlayComponent(), NvWebViewOverlayComponent(), NvVideoOverlayComponent(),
            NvNativeComponentOverlayComponent(), NvContextMenuOverlayComponent(),
        ])
    }

    /// Creates a new `NvSwiftUIComponentRegistry` pre-populated with all 25 standard components.
    public static func makeRegistry() -> NvSwiftUIComponentRegistry {
        let registry = NvSwiftUIComponentRegistry()
        register(on: registry)
        return registry
    }
}

public extension NvSceneStore {
    /// Registers the standard SwiftUI `PaintComponent` modules on this store.
    func registerStandardComponents() { NvStandardComponents.register(on: components) }
}

public extension NvSurfaceController {
    /// Registers the standard SwiftUI `PaintComponent` modules on this controller's store.
    func registerStandardComponents() { store.registerStandardComponents() }
}
