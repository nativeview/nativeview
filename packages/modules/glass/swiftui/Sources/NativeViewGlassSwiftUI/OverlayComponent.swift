import CoreGraphics
import Foundation
import NativeViewGlassApple
import NativeViewGlassAppleCore
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Mounted overlay descriptor for one live visible `nv.glass` node in surface coordinates.
public struct NvGlassSurfaceDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let cornerRadius: CGFloat
    public let continuousCorners: Bool
    public let props: NvGlassProps
    public let baseOpacity: Double
    public let hasForegroundContent: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        props: NvGlassProps,
        baseOpacity: Double,
        hasForegroundContent: Bool = false,
        continuousCorners: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvGlassVariant.clampCornerRadius(cornerRadius, in: frame.size)
        self.continuousCorners = continuousCorners || props.forcesContinuousCorners
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
    }
}

#if !os(visionOS)
@available(macOS 26.0, iOS 26.0, tvOS 26.0, watchOS 26.0, *)
private struct NvNativeSwiftUIGlassView: View {
    let descriptor: NvGlassSurfaceDescriptor

    private var resolvedGlass: SwiftUI.Glass {
        var g: SwiftUI.Glass = (descriptor.props.variant == .clear) ? .clear : .regular
        if let tint = descriptor.props.tint, let c = NvColor(tint), c.alpha > 0 {
            g = g.tint(Color(.sRGB, red: c.red, green: c.green, blue: c.blue, opacity: c.alpha))
        } else if descriptor.props.variant == .tinted {
            g = g.tint(Color(.sRGB, red: 0.945, green: 0.961, blue: 0.976, opacity: 0.25))
        }
        if descriptor.props.isInteractive {
            g = g.interactive()
        }
        return g
    }

    var body: some View {
        let style: RoundedCornerStyle = descriptor.continuousCorners ? .continuous : .circular
        if descriptor.props.variant == .container {
            GlassEffectContainer(spacing: descriptor.props.mergeSpacing) {
                Color.clear
            }
            .opacity(descriptor.baseOpacity)
        } else {
            Color.clear
                .glassEffect(
                    resolvedGlass,
                    in: RoundedRectangle(cornerRadius: descriptor.cornerRadius, style: style)
                )
                .opacity(descriptor.baseOpacity)
        }
    }
}
#endif

#if !os(watchOS)
@MainActor
private func nvMakeGlassSurfaceView(for descriptor: NvGlassSurfaceDescriptor) -> NvAppleGlassSurfaceView {
    let view = NvAppleGlassSurfaceView(
        frame: CGRect(origin: .zero, size: descriptor.frame.size),
        isContainer: descriptor.props.variant == .container
    )
    nvApplyGlassSurface(descriptor, to: view)
    return view
}

@MainActor
private func nvApplyGlassSurface(_ descriptor: NvGlassSurfaceDescriptor, to view: NvAppleGlassSurfaceView) {
    view.applyGlassVariantRaw(
        descriptor.props.variant.rawValue,
        flags: descriptor.props.flags,
        hasTint: descriptor.props.tint != nil,
        tintRgba: descriptor.props.tint?.packed ?? 0,
        refraction: descriptor.props.refraction,
        specular: descriptor.props.specular,
        mergeSpacing: descriptor.props.mergeSpacing,
        baseOpacity: Float(descriptor.baseOpacity),
        visible: true,
        cornerRadius: descriptor.cornerRadius,
        continuousCorners: descriptor.continuousCorners
    )
}

#if os(macOS)
private struct NvPlatformGlassView: NSViewRepresentable {
    let descriptor: NvGlassSurfaceDescriptor
    func makeNSView(context: Context) -> NvAppleGlassSurfaceView { nvMakeGlassSurfaceView(for: descriptor) }
    func updateNSView(_ nsView: NvAppleGlassSurfaceView, context: Context) { nvApplyGlassSurface(descriptor, to: nsView) }
}
#elseif canImport(UIKit)
private struct NvPlatformGlassView: UIViewRepresentable {
    let descriptor: NvGlassSurfaceDescriptor
    func makeUIView(context: Context) -> NvAppleGlassSurfaceView { nvMakeGlassSurfaceView(for: descriptor) }
    func updateUIView(_ uiView: NvAppleGlassSurfaceView, context: Context) { nvApplyGlassSurface(descriptor, to: uiView) }
}
#endif
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.glass` (`NvGlassTables.Glass.key`):
/// uses native SwiftUI `.glassEffect(...)` and `GlassEffectContainer` on OS 26+, falling back to
/// `NvAppleGlassSurfaceView` on older macOS/iOS/tvOS/visionOS and translucent frosted glass +
/// dual-angle specular rim stroke on offscreen Canvas snapshots.
public final class NvGlassOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvGlassTables.Glass.key }

    public var mountsNativeOverlays: Bool { true }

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
        let props = NvGlassProps.decode(table: table, row: rowIndex)
        let visualR = tables.borderRadius(nodeIndex)
        let rawR: CGFloat = (props.cornerRadiusOverride.isFinite && props.cornerRadiusOverride >= 0)
            ? CGFloat(props.cornerRadiusOverride)
            : visualR
        let radius = NvOverlayGeometry.clampedCornerRadius(rawR, in: borderBox.size)
        let continuous = tables.cornerCurveContinuous(nodeIndex) || props.forcesContinuousCorners
        let hasForeground = NvOverlayGeometry.hasForegroundContent(tables: tables, nodeIndex: nodeIndex)
        let payload = NvGlassSurfaceDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            props: props,
            baseOpacity: opacity,
            hasForegroundContent: hasForeground,
            continuousCorners: continuous
        )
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
        let props = NvGlassProps.decode(table: paintContext.table, row: paintContext.rowIndex)
        guard props.variant != .container else { return }
        let continuous = paintContext.tables.cornerCurveContinuous(paintContext.nodeIndex) || props.forcesContinuousCorners
        let cornerStyle: RoundedCornerStyle = continuous ? .continuous : .circular
        let rawR: CGFloat = (props.cornerRadiusOverride.isFinite && props.cornerRadiusOverride >= 0)
            ? CGFloat(props.cornerRadiusOverride)
            : paintContext.cornerRadius
        let r = NvGlassVariant.clampCornerRadius(rawR, in: paintContext.rect.size)
        let shape = r > 0
            ? Path(roundedRect: paintContext.rect, cornerRadius: r, style: cornerStyle)
            : Path(paintContext.rect)
        let washAlpha: Double = switch props.variant {
        case .clear: 0.10
        case .regular: 0.22
        case .tinted: 0.34
        case .container: 0.0
        }
        context.fill(shape, with: .color(Color(.sRGB, red: 0.96, green: 0.98, blue: 1.0, opacity: washAlpha)))
        if let tint = props.tint, let c = NvColor(tint), c.alpha > 0 {
            context.fill(shape, with: .color(Color(.sRGB, red: c.red, green: c.green, blue: c.blue, opacity: c.alpha)))
        }
        let rimGradient = Gradient(stops: [
            .init(color: Color.white.opacity(0.68), location: 0.0),
            .init(color: Color.white.opacity(0.14), location: 0.48),
            .init(color: Color.white.opacity(0.42), location: 1.0),
        ])
        context.stroke(
            shape,
            with: .linearGradient(
                rimGradient,
                startPoint: paintContext.rect.origin,
                endPoint: CGPoint(x: paintContext.rect.maxX, y: paintContext.rect.maxY)
            ),
            lineWidth: 1.25
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvGlassSurfaceDescriptor.self) else {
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
                #if !os(visionOS)
                if #available(macOS 26.0, iOS 26.0, tvOS 26.0, watchOS 26.0, *) {
                    NvNativeSwiftUIGlassView(descriptor: desc)
                } else {
                    #if !os(watchOS)
                    NvPlatformGlassView(descriptor: desc)
                    #else
                    EmptyView()
                    #endif
                }
                #else
                NvPlatformGlassView(descriptor: desc)
                #endif
            }
        )
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.glass` overlay descriptor collected by a registered
    /// ``NvGlassOverlayComponent`` in paint order.
    func glassSurfaces() -> [NvGlassSurfaceDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvGlassSurfaceDescriptor.self)
        }
    }
}
