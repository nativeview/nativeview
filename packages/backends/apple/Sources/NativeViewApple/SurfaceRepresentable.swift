#if !os(watchOS)
import Foundation
import NativeViewAppleSurface
import NativeViewHost
import SwiftUI

#if os(macOS)
import AppKit
public typealias NvAppleSurfaceView = NvAppKitSurfaceView
#elseif canImport(UIKit)
import UIKit
public typealias NvAppleSurfaceView = NvUiKitSurfaceView
#endif

/// Source used to attach a Native View app onto ``NvAppleSurfaceRepresentable``.
public enum NvAppleSurfaceSource: Equatable, Sendable {
    /// Exported symbol in the current process image (`nv_get_interface` or `nv_get_interface_*`).
    case symbol(String)
    /// Dynamic library path (`cdylib` exporting `nv_get_interface`).
    case dylib(String)
}

/// Thin SwiftUI wrapper over `packages/backends/apple`'s native `NSView` (`NvAppKitSurfaceView`)
/// and `UIView` (`NvUiKitSurfaceView`) surface on macOS, iOS, iPadOS, tvOS, and visionOS.
///
/// Renders directly through UIKit / AppKit + Core Animation with zero SwiftUI scene diffing,
/// deduplicates prop updates via canonical `NvBinValue` bytes, and negotiates intrinsic size
/// through ABI v6 `measure_surface`.
public struct NvAppleSurfaceRepresentable {
    public let componentName: String
    public let source: NvAppleSurfaceSource
    public let surfaceId: UInt32
    public let propsBytes: Data?
    public let onEventBytes: ((String, Data) -> Void)?
    public let onConfigure: ((NvAppleSurfaceView) -> Void)?

    public init(
        componentName: String,
        vtableSymbol: String = "nv_get_interface",
        surfaceId: UInt32 = 1,
        propsBytes: Data? = nil,
        onEventBytes: ((String, Data) -> Void)? = nil,
        onConfigure: ((NvAppleSurfaceView) -> Void)? = nil
    ) {
        self.componentName = componentName
        self.source = .symbol(vtableSymbol)
        self.surfaceId = surfaceId
        self.propsBytes = propsBytes
        self.onEventBytes = onEventBytes
        self.onConfigure = onConfigure
    }

    public init(
        componentName: String,
        dylibPath: String,
        surfaceId: UInt32 = 1,
        propsBytes: Data? = nil,
        onEventBytes: ((String, Data) -> Void)? = nil,
        onConfigure: ((NvAppleSurfaceView) -> Void)? = nil
    ) {
        self.componentName = componentName
        self.source = .dylib(dylibPath)
        self.surfaceId = surfaceId
        self.propsBytes = propsBytes
        self.onEventBytes = onEventBytes
        self.onConfigure = onConfigure
    }

    /// `props` holds what `BinWriter.writeAny` accepts; any other value leaves `propsBytes` `nil`.
    public init(
        componentName: String,
        source: NvAppleSurfaceSource = .symbol("nv_get_interface"),
        surfaceId: UInt32 = 1,
        props: [String: Any],
        onEventBytes: ((String, Data) -> Void)? = nil,
        onConfigure: ((NvAppleSurfaceView) -> Void)? = nil
    ) {
        self.componentName = componentName
        self.source = source
        self.surfaceId = surfaceId
        var encoded = BinWriter()
        self.propsBytes = (try? encoded.writeAny(props)).map { Data(encoded.bytes) }
        self.onEventBytes = onEventBytes
        self.onConfigure = onConfigure
    }

    @MainActor
    public final class Coordinator {
        var attachedSource: NvAppleSurfaceSource?
        var attachedSurfaceId: UInt32 = 0
        var lastPropsBytes: Data?

        func sync(view: NvAppleSurfaceView, representable: NvAppleSurfaceRepresentable) {
            view.onNvEventBytes = representable.onEventBytes
            if attachedSource != representable.source || attachedSurfaceId != representable.surfaceId {
                attachedSource = representable.source
                attachedSurfaceId = representable.surfaceId
                lastPropsBytes = nil
                switch representable.source {
                case let .symbol(sym):
                    _ = view.attachNvSymbol(sym, surfaceId: representable.surfaceId)
                case let .dylib(path):
                    _ = try? view.loadNvDylib(atPath: path, surfaceId: representable.surfaceId)
                }
            }
            if let bytes = representable.propsBytes, bytes != lastPropsBytes {
                lastPropsBytes = bytes
                _ = view.applyNvPropsBytes(bytes)
            }
        }
    }

    @MainActor
    public func makeCoordinator() -> Coordinator { Coordinator() }

    @MainActor
    private static func measure(view: NvAppleSurfaceView, proposal: ProposedViewSize) -> CGSize? {
        let maxW = proposal.width.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil } ?? 0
        let maxH = proposal.height.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil } ?? 0
        var out = CGSize.zero
        guard view.measureNvSurface(withMaxWidth: maxW, maxHeight: maxH, outSize: &out) else {
            return nil
        }
        return out
    }
}

#if os(macOS)
extension NvAppleSurfaceRepresentable: NSViewRepresentable {
    public func makeNSView(context: Context) -> NvAppKitSurfaceView {
        let view = NvAppKitSurfaceView(frame: .zero)
        onConfigure?(view)
        context.coordinator.sync(view: view, representable: self)
        return view
    }

    public func updateNSView(_ nsView: NvAppKitSurfaceView, context: Context) {
        context.coordinator.sync(view: nsView, representable: self)
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: NvAppKitSurfaceView, context: Context) -> CGSize? {
        Self.measure(view: nsView, proposal: proposal)
    }

    public static func dismantleNSView(_ nsView: NvAppKitSurfaceView, coordinator: Coordinator) {
        nsView.onNvEventBytes = nil
        nsView.teardownNvSession()
    }
}
#elseif canImport(UIKit)
extension NvAppleSurfaceRepresentable: UIViewRepresentable {
    public func makeUIView(context: Context) -> NvUiKitSurfaceView {
        let view = NvUiKitSurfaceView(frame: .zero)
        onConfigure?(view)
        context.coordinator.sync(view: view, representable: self)
        return view
    }

    public func updateUIView(_ uiView: NvUiKitSurfaceView, context: Context) {
        context.coordinator.sync(view: uiView, representable: self)
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: NvUiKitSurfaceView, context: Context) -> CGSize? {
        Self.measure(view: uiView, proposal: proposal)
    }

    public static func dismantleUIView(_ uiView: NvUiKitSurfaceView, coordinator: Coordinator) {
        uiView.onNvEventBytes = nil
        uiView.teardownNvSession()
    }
}
#endif
#endif
