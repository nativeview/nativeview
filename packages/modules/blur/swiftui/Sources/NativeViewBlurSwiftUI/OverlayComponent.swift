import CoreGraphics
import Foundation
import NativeViewBlurApple
import NativeViewBlurAppleCore
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

public extension NvBlurMaterial {
    /// Canonical SwiftUI `Material` corresponding to this blur material tier.
    var swiftUIMaterial: Material {
        switch self {
        case .ultraThin: return .ultraThinMaterial
        case .thin: return .thinMaterial
        case .regular: return .regularMaterial
        case .thick: return .thickMaterial
        case .chrome: return .bar
        case .systemMaterial: return .regularMaterial
        }
    }
}

/// Mounted overlay descriptor for one live visible `nv.blur_surface` node in surface coordinates.
public struct NvBlurSurfaceDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let cornerRadius: CGFloat
    public let props: NvBlurSurfaceProps
    public let baseOpacity: Double

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        props: NvBlurSurfaceProps,
        baseOpacity: Double
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvBlurMaterial.clampCornerRadius(cornerRadius, in: frame.size)
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
    }
}

#if os(macOS)
private struct NvPlatformBlurView: NSViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeNSView(context: Context) -> NvAppleBlurSurfaceView {
        let view = NvAppleBlurSurfaceView(frame: .zero)
        apply(to: view)
        return view
    }

    func updateNSView(_ nsView: NvAppleBlurSurfaceView, context: Context) {
        apply(to: nsView)
    }

    static func dismantleNSView(_ nsView: NvAppleBlurSurfaceView, coordinator: ()) {
        nsView.applyBlurCornerRadius(0)
        nsView.applyBlurMaterialRaw(
            NvBlurMaterial.regular.rawValue,
            intensity: 0,
            hasTint: false,
            tintRgba: 0,
            baseOpacity: 0,
            visible: false
        )
        nsView.removeFromSuperview()
    }

    private func apply(to view: NvAppleBlurSurfaceView) {
        view.applyBlurCornerRadius(descriptor.cornerRadius)
        view.applyBlurMaterialRaw(
            descriptor.props.material.rawValue,
            intensity: descriptor.props.intensity,
            hasTint: descriptor.props.tint != nil,
            tintRgba: descriptor.props.tint?.packed ?? 0,
            baseOpacity: Float(descriptor.baseOpacity),
            visible: true
        )
    }
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NvPlatformBlurView: UIViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeUIView(context: Context) -> NvAppleBlurSurfaceView {
        let view = NvAppleBlurSurfaceView(frame: .zero)
        apply(to: view)
        return view
    }

    func updateUIView(_ uiView: NvAppleBlurSurfaceView, context: Context) {
        apply(to: uiView)
    }

    static func dismantleUIView(_ uiView: NvAppleBlurSurfaceView, coordinator: ()) {
        uiView.applyBlurCornerRadius(0)
        uiView.applyBlurMaterialRaw(
            NvBlurMaterial.regular.rawValue,
            intensity: 0,
            hasTint: false,
            tintRgba: 0,
            baseOpacity: 0,
            visible: false
        )
    }

    private func apply(to view: NvAppleBlurSurfaceView) {
        view.applyBlurCornerRadius(descriptor.cornerRadius)
        view.applyBlurMaterialRaw(
            descriptor.props.material.rawValue,
            intensity: descriptor.props.intensity,
            hasTint: descriptor.props.tint != nil,
            tintRgba: descriptor.props.tint?.packed ?? 0,
            baseOpacity: Float(descriptor.baseOpacity),
            visible: true
        )
    }
}
#else
private struct NvPlatformBlurView: View {
    let descriptor: NvBlurSurfaceDescriptor

    var body: some View {
        ZStack {
            Rectangle().fill(descriptor.props.material.swiftUIMaterial)
            if let tint = descriptor.props.tint, let color = NvColor(tint) {
                Color(.sRGB, red: color.red, green: color.green, blue: color.blue, opacity: color.alpha)
            }
        }
        .opacity(descriptor.baseOpacity * Double(descriptor.props.intensity))
    }
}
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.blur_surface`
/// (`NvBlurTables.BlurSurface.key`): mounts native AppKit `NSVisualEffectView` / UIKit
/// `UIVisualEffectView` via `NativeViewBlurAppleCore` on macOS/iOS/tvOS/visionOS and draws a
/// passive translucent fallback on watchOS or offscreen Canvas snapshots.
public final class NvBlurSurfaceOverlayComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
    public init() {}

    public var tableKey: Key64 { NvBlurTables.BlurSurface.key }

    public var mountsNativeOverlays: Bool {
        #if os(watchOS)
        return false
        #else
        return true
        #endif
    }

    public func makeDescriptor(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        let props = NvBlurSurfaceProps.decode(table: table, row: rowIndex)
        let radius = NvBlurMaterial.clampCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let payload = NvBlurSurfaceDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            props: props,
            baseOpacity: opacity
        )
        // Effective alpha (`baseOpacity * intensity`) is applied once inside `NvAppleBlurSurfaceView`.
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: 1.0,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let props = NvBlurSurfaceProps.decode(table: paintContext.table, row: paintContext.rowIndex)
        guard props.intensity > 0 else { return }
        let shape = paintContext.cornerRadius > 0
            ? Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius)
            : Path(paintContext.rect)
        let frostedAlpha: Double = switch props.material {
        case .ultraThin: 0.22
        case .thin: 0.34
        case .regular, .systemMaterial: 0.48
        case .thick: 0.66
        case .chrome: 0.56
        }
        var layer = context
        layer.opacity *= Double(props.intensity)
        layer.fill(shape, with: .color(Color(.sRGB, red: 0.92, green: 0.94, blue: 0.97, opacity: frostedAlpha)))
        if let tint = props.tint, let color = NvColor(tint) {
            layer.fill(
                shape,
                with: .color(Color(.sRGB, red: color.red, green: color.green, blue: color.blue, opacity: color.alpha))
            )
        }
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvBlurSurfaceDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(
            NvPlatformBlurView(descriptor: desc)
                .clipShape(RoundedRectangle(cornerRadius: desc.cornerRadius))
                .allowsHitTesting(false)
                .id(desc.id)
        )
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.blur_surface` overlay descriptor collected by a registered
    /// ``NvBlurSurfaceOverlayComponent`` in paint order.
    func blurSurfaces() -> [NvBlurSurfaceDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvBlurSurfaceDescriptor.self)
        }
    }
}
