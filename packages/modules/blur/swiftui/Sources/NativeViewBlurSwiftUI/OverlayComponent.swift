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
    public let hasForegroundContent: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        props: NvBlurSurfaceProps,
        baseOpacity: Double,
        hasForegroundContent: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvBlurMaterial.clampCornerRadius(cornerRadius, in: frame.size)
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
    }
}

#if os(macOS)
private struct NvPlatformBlurView: NSViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeNSView(context: Context) -> NvAppleBlurSurfaceView {
        let view = NvAppleBlurSurfaceView(frame: CGRect(origin: .zero, size: descriptor.frame.size))
        apply(to: view)
        return view
    }

    func updateNSView(_ nsView: NvAppleBlurSurfaceView, context: Context) {
        apply(to: nsView)
    }

    static func dismantleNSView(_ nsView: NvAppleBlurSurfaceView, coordinator: ()) {
        nsView.applyBlurMaterialRaw(
            NvBlurMaterial.regular.rawValue,
            intensity: 0,
            hasTint: false,
            tintRgba: 0,
            baseOpacity: 0,
            visible: false,
            cornerRadius: 0
        )
        nsView.removeFromSuperview()
    }

    private func apply(to view: NvAppleBlurSurfaceView) {
        view.applyBlurMaterialRaw(
            descriptor.props.material.rawValue,
            intensity: descriptor.props.intensity,
            hasTint: descriptor.props.tint != nil,
            tintRgba: descriptor.props.tint?.packed ?? 0,
            baseOpacity: Float(descriptor.baseOpacity),
            visible: true,
            cornerRadius: descriptor.cornerRadius
        )
    }
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NvPlatformBlurView: UIViewRepresentable {
    let descriptor: NvBlurSurfaceDescriptor

    func makeUIView(context: Context) -> NvAppleBlurSurfaceView {
        let view = NvAppleBlurSurfaceView(frame: CGRect(origin: .zero, size: descriptor.frame.size))
        apply(to: view)
        return view
    }

    func updateUIView(_ uiView: NvAppleBlurSurfaceView, context: Context) {
        apply(to: uiView)
    }

    static func dismantleUIView(_ uiView: NvAppleBlurSurfaceView, coordinator: ()) {
        uiView.applyBlurMaterialRaw(
            NvBlurMaterial.regular.rawValue,
            intensity: 0,
            hasTint: false,
            tintRgba: 0,
            baseOpacity: 0,
            visible: false,
            cornerRadius: 0
        )
        uiView.removeFromSuperview()
    }

    private func apply(to view: NvAppleBlurSurfaceView) {
        view.applyBlurMaterialRaw(
            descriptor.props.material.rawValue,
            intensity: descriptor.props.intensity,
            hasTint: descriptor.props.tint != nil,
            tintRgba: descriptor.props.tint?.packed ?? 0,
            baseOpacity: Float(descriptor.baseOpacity),
            visible: true,
            cornerRadius: descriptor.cornerRadius
        )
    }
}
#endif

#if !os(watchOS)
private struct NvBlurForegroundCanvas: View {
    @ObservedObject var store: NvSceneStore
    let nodeId: NodeId
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        let rev = (store.frameId, store.componentRevision, store.paintRevision)
        let scale = displayScale
        Canvas { context, _ in
            _ = rev
            NvSceneRenderer.drawOverlayChildren(
                of: nodeId,
                store: store,
                displayScale: scale,
                asyncAllowed: true,
                into: &context
            )
        }
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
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
        let radius = NvBlurMaterial.clampCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let hasForeground = !tables.paintOrderedChildren(nodeIndex).isEmpty || tables.borderWidth(nodeIndex) > 0
        let payload = NvBlurSurfaceDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            props: props,
            baseOpacity: opacity,
            hasForegroundContent: hasForeground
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
        #if os(watchOS)
        return AnyView(EmptyView())
        #else
        guard let desc = descriptor.payload(as: NvBlurSurfaceDescriptor.self) else {
            return AnyView(EmptyView())
        }
        let outer = desc.visibleClip.map { desc.frame.intersection($0) } ?? desc.frame
        let dx = desc.frame.minX - outer.minX
        let dy = desc.frame.minY - outer.minY
        return AnyView(
            Color.clear
                .frame(width: outer.width, height: outer.height)
                .overlay(alignment: .topLeading) {
                    ZStack(alignment: .topLeading) {
                        NvPlatformBlurView(descriptor: desc)
                            .frame(width: desc.frame.width, height: desc.frame.height)
                            .clipShape(RoundedRectangle(cornerRadius: desc.cornerRadius))
                        if desc.hasForegroundContent {
                            NvBlurForegroundCanvas(store: controller.store, nodeId: desc.id)
                                .frame(width: desc.frame.width, height: desc.frame.height)
                                .opacity(desc.baseOpacity)
                        }
                    }
                    .offset(x: dx, y: dy)
                }
                .clipped()
                .allowsHitTesting(false)
                .id(desc.id)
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
