import NativeViewBlurSwiftUI
import NativeViewChartsSwiftUI
import NativeViewDateTextSwiftUI
import NativeViewGaugeSwiftUI
import NativeViewImageSwiftUI
import NativeViewProgressSwiftUI
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewTextInputSwiftUI
import NativeViewToggleSwiftUI

/// Registers the standard Wave 1 SwiftUI paint & interactive overlay module leaves (`nv.svg`,
/// `nv.image`, `nv.toggle`, `nv.gauge`, `nv.progress`, `nv.date_text`, `nv.chart`,
/// `nv.text_input`, and `nv.blur_surface`).
public enum NvStandardComponents {
    /// Registers all 7 standard visual `PaintComponent` modules and the `nv.text_input` + `nv.blur_surface` overlay components onto `registry`.
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([
            NvSvgPaintComponent(), NvImagePaintComponent(),
            NvTogglePaintComponent(), NvGaugePaintComponent(), NvProgressPaintComponent(),
            NvDateTextPaintComponent(), NvChartPaintComponent(),
        ])
        registry.registerOverlays([NvTextInputOverlayComponent(), NvBlurSurfaceOverlayComponent()])
    }

    /// Creates a new `NvSwiftUIComponentRegistry` pre-populated with all 9 standard components.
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
