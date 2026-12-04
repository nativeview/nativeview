import NativeViewCanvasSwiftUI
import NativeViewChartsSwiftUI
import NativeViewDateTextSwiftUI
import NativeViewGaugeSwiftUI
import NativeViewImageSwiftUI
import NativeViewProgressSwiftUI
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewTextInputSwiftUI
import NativeViewToggleSwiftUI

/// Registers the standard SwiftUI paint & interactive overlay module leaves (`nv.svg`,
/// `nv.canvas`, `nv.image`, `nv.toggle`, `nv.gauge`, `nv.progress`, `nv.date_text`,
/// `nv.chart`, and `nv.text_input`).
public enum NvStandardComponents {
    /// Registers all 8 standard visual `PaintComponent` modules and the `nv.text_input` overlay component onto `registry`.
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([
            NvSvgPaintComponent(), NvCanvasPaintComponent(), NvImagePaintComponent(),
            NvTogglePaintComponent(), NvGaugePaintComponent(), NvProgressPaintComponent(),
            NvDateTextPaintComponent(), NvChartPaintComponent(),
        ])
        registry.register(NvTextInputOverlayComponent())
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
