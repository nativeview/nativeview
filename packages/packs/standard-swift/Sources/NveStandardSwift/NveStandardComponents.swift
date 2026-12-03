import NveCanvasSwiftUI
import NveSvgSwiftUI
import NveSwiftUI

/// Registers the standard SwiftUI `PaintComponent` module leaves (`nve.svg`, `nve.canvas`).
public enum NveStandardComponents {
    /// Registers `NveSvgPaintComponent` and `NveCanvasPaintComponent` onto `registry`.
    public static func register(on registry: NveSwiftUIComponentRegistry) {
        registry.register(NveSvgPaintComponent())
        registry.register(NveCanvasPaintComponent())
    }

    /// Creates a new `NveSwiftUIComponentRegistry` pre-populated with standard components.
    public static func makeRegistry() -> NveSwiftUIComponentRegistry {
        let registry = NveSwiftUIComponentRegistry()
        register(on: registry)
        return registry
    }
}

public extension NveSceneStore {
    /// Registers the standard SwiftUI `PaintComponent` modules (`nve.svg`, `nve.canvas`) on this store.
    func registerStandardComponents() {
        NveStandardComponents.register(on: components)
    }
}

public extension NveSurfaceController {
    /// Registers the standard SwiftUI `PaintComponent` modules (`nve.svg`, `nve.canvas`) on this controller's store.
    func registerStandardComponents() {
        store.registerStandardComponents()
    }
}
