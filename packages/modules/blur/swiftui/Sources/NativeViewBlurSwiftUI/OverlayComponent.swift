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
    @available(watchOS 10.0, *)
    var swiftUIMaterial: Material {
        switch self {
        case .ultraThin: return .ultraThinMaterial
        case .thin: return .thinMaterial
        case .regular: return .regularMaterial
        case .thick: return .thickMaterial
        case .chrome:
            #if os(tvOS) || os(watchOS)
            return .regularMaterial
            #else
            return .bar
            #endif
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
    public let continuousCorners: Bool
    public let props: NvBlurSurfaceProps
    public let baseOpacity: Double
    public let hasForegroundContent: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        props: NvBlurSurfaceProps,
        baseOpacity: Double,
        hasForegroundContent: Bool = false,
        continuousCorners: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvBlurMaterial.clampCornerRadius(cornerRadius, in: frame.size)
        self.continuousCorners = continuousCorners
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
    }
}

#if !os(watchOS)
@MainActor
private func nvMakeBlurSurfaceView(for descriptor: NvBlurSurfaceDescriptor) -> NvAppleBlurSurfaceView {
    let view = NvAppleBlurSurfaceView(frame: CGRect(origin: .zero, size: descriptor.frame.size))
    nvApplyBlurSurface(descriptor, to: view)
    return view
}

@MainActor
private func nvApplyBlurSurface(_ descriptor: NvBlurSurfaceDescriptor, to view: NvAppleBlurSurfaceView) {
    view.applyBlurMaterialRaw(
        descriptor.props.material.rawValue,
        intensity: descriptor.props.intensity,
        hasTint: descriptor.props.tint != nil,
        tintRgba: descriptor.props.tint?.packed ?? 0,
        baseOpacity: Float(descriptor.baseOpacity),
        visible: true,
        cornerRadius: descriptor.cornerRadius,
        continuousCorners: descriptor.continuousCorners
    )
}

@MainActor
private func nvDismantleBlurSurfaceView(_ view: NvAppleBlurSurfaceView) {
    view.applyBlurMaterialRaw(
        NvBlurMaterial.regular.rawValue,
        intensity: 0,
        hasTint: false,
        tintRgba: 0,
        baseOpacity: 0,
        visible: false,
        cornerRadius: 0,
        continuousCorners: false
    )
    view.removeFromSuperview()
}
#endif

#if os(macOS)
private struct NvPlatformBlurView: NSViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeNSView(context: Context) -> NvAppleBlurSurfaceView { nvMakeBlurSurfaceView(for: descriptor) }
    func updateNSView(_ nsView: NvAppleBlurSurfaceView, context: Context) { nvApplyBlurSurface(descriptor, to: nsView) }
    static func dismantleNSView(_ nsView: NvAppleBlurSurfaceView, coordinator: ()) { nvDismantleBlurSurfaceView(nsView) }
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NvPlatformBlurView: UIViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeUIView(context: Context) -> NvAppleBlurSurfaceView { nvMakeBlurSurfaceView(for: descriptor) }
    func updateUIView(_ uiView: NvAppleBlurSurfaceView, context: Context) { nvApplyBlurSurface(descriptor, to: uiView) }
    static func dismantleUIView(_ uiView: NvAppleBlurSurfaceView, coordinator: ()) { nvDismantleBlurSurfaceView(uiView) }
}
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.blur_surface`
/// (`NvBlurTables.BlurSurface.key`): mounts native AppKit `NSVisualEffectView` / UIKit
/// `UIVisualEffectView` via `NativeViewBlurAppleCore` on macOS/iOS/tvOS/visionOS, paints its
/// children and border crisp above the native blur surface, and draws a passive translucent
/// fallback on watchOS or offscreen Canvas snapshots.
public final class NvBlurOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvBlurTables.BlurSurface.key }

    public var mountsNativeOverlays: Bool {
        #if os(watchOS)
        return false
        #else
        return true
        #endif
    }

    public var rendersChildrenInOverlay: Bool { true }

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
        let radius = NvOverlayGeometry.clampedCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let continuous = tables.cornerCurveContinuous(nodeIndex)
        let hasForeground = NvOverlayGeometry.hasForegroundContent(tables: tables, nodeIndex: nodeIndex)
        let payload = NvBlurSurfaceDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            props: props,
            baseOpacity: opacity,
            hasForegroundContent: hasForeground,
            continuousCorners: continuous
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
        let cornerStyle: RoundedCornerStyle = paintContext.tables.cornerCurveContinuous(paintContext.nodeIndex) ? .continuous : .circular
        let shape = paintContext.cornerRadius > 0
            ? Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius, style: cornerStyle)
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
        #if os(watchOS)
        return AnyView(EmptyView())
        #else
        guard let desc = descriptor.payload(as: NvBlurSurfaceDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(
            NvClippedOverlayHost(
                nodeId: desc.id,
                frame: desc.frame,
                visibleClip: desc.visibleClip,
                cornerRadius: desc.cornerRadius,
                store: controller.store,
                hasForegroundContent: desc.hasForegroundContent,
                foregroundOpacity: desc.baseOpacity,
                allowsHitTesting: false,
                cornerStyle: desc.continuousCorners ? .continuous : .circular
            ) {
                NvPlatformBlurView(descriptor: desc)
            }
        )
        #endif
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.blur_surface` overlay descriptor collected by a registered
    /// ``NvBlurOverlayComponent`` in paint order.
    func blurSurfaces() -> [NvBlurSurfaceDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvBlurSurfaceDescriptor.self)
        }
    }
}
