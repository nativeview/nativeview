import NveCanvasSwiftUI
import NveChartsSwiftUI
import NveDateTextSwiftUI
import NveGaugeSwiftUI
import NveImageSwiftUI
import NveProgressSwiftUI
import NveSvgSwiftUI
import NveSwiftUI
import NveTextInputSwiftUI
import NveToggleSwiftUI

/// Registers the standard SwiftUI paint & interactive overlay module leaves (`nve.svg`,
/// `nve.canvas`, `nve.image`, `nve.toggle`, `nve.gauge`, `nve.progress`, `nve.date_text`,
/// `nve.chart`, and `nve.text_input`).
public enum NveStandardComponents {
    /// Registers all 8 standard visual `PaintComponent` modules and the `nve.text_input` overlay component onto `registry`.
    public static func register(on registry: NveSwiftUIComponentRegistry) {
        registry.register([
            NveSvgPaintComponent(), NveCanvasPaintComponent(), NveImagePaintComponent(),
            NveTogglePaintComponent(), NveGaugePaintComponent(), NveProgressPaintComponent(),
            NveDateTextPaintComponent(), NveChartPaintComponent(),
        ])
        registry.register(NveTextInputOverlayComponent())
    }

    /// Creates a new `NveSwiftUIComponentRegistry` pre-populated with all 9 standard components.
    public static func makeRegistry() -> NveSwiftUIComponentRegistry {
        let registry = NveSwiftUIComponentRegistry()
        register(on: registry)
        return registry
    }
}

public extension NveSceneStore {
    /// Registers the standard SwiftUI `PaintComponent` modules on this store.
    func registerStandardComponents() { NveStandardComponents.register(on: components) }
}

public extension NveSurfaceController {
    /// Registers the standard SwiftUI `PaintComponent` modules on this controller's store.
    func registerStandardComponents() { store.registerStandardComponents() }
}
