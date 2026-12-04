import NveCanvasSwiftUI
import NveChartsSwiftUI
import NveDateTextSwiftUI
import NveGaugeSwiftUI
import NveImageSwiftUI
import NveProgressSwiftUI
import NveSvgSwiftUI
import NveSwiftUI
import NveToggleSwiftUI

/// Registers the 8 standard SwiftUI `PaintComponent` module leaves (`nve.svg`, `nve.canvas`,
/// `nve.image`, `nve.toggle`, `nve.gauge`, `nve.progress`, `nve.date_text`, `nve.chart`).
public enum NveStandardComponents {
    /// Registers all 8 standard visual `PaintComponent` modules onto `registry`.
    public static func register(on registry: NveSwiftUIComponentRegistry) {
        registry.register([
            NveSvgPaintComponent(), NveCanvasPaintComponent(), NveImagePaintComponent(),
            NveTogglePaintComponent(), NveGaugePaintComponent(), NveProgressPaintComponent(),
            NveDateTextPaintComponent(), NveChartPaintComponent(),
        ])
    }

    /// Creates a new `NveSwiftUIComponentRegistry` pre-populated with all 8 standard components.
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
