import NativeViewBlurSwiftUI
import NativeViewButtonSwiftUI
import NativeViewChartsSwiftUI
import NativeViewDateTextSwiftUI
import NativeViewGaugeSwiftUI
import NativeViewImageSwiftUI
import NativeViewProgressSwiftUI
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import NativeViewTextInputSwiftUI
import NativeViewToggleSwiftUI
import NativeViewVideoSwiftUI
import NativeViewWebViewSwiftUI

/// Registers the standard SwiftUI paint & interactive overlay module leaves (`nv.svg`,
/// `nv.image`, `nv.toggle`, `nv.gauge`, `nv.progress`, `nv.date_text`, `nv.chart`,
/// `nv.text_input`, `nv.button`, `nv.blur_surface`, `nv.web_view`, and `nv.video_player`).
public enum NvStandardComponents {
    /// Registers all 5 standard visual `PaintComponent` modules and the 7 overlay components (`nv.text_input`, `nv.button`, `nv.toggle`, `nv.progress`, `nv.blur_surface`, `nv.web_view`, `nv.video_player`) onto `registry`.
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([
            NvSvgPaintComponent(), NvImagePaintComponent(), NvGaugePaintComponent(),
            NvDateTextPaintComponent(), NvChartPaintComponent(),
        ])
        registry.registerOverlays([
            NvTextInputOverlayComponent(), NvButtonOverlayComponent(), NvToggleOverlayComponent(),
            NvProgressOverlayComponent(), NvBlurOverlayComponent(), NvWebViewOverlayComponent(),
            NvVideoOverlayComponent(),
        ])
    }

    /// Creates a new `NvSwiftUIComponentRegistry` pre-populated with all 12 standard components.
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
