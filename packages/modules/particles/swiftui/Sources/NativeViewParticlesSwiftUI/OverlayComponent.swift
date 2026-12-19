import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewParticlesApple
import NativeViewParticlesAppleCore
import NativeViewSwiftUI
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Mounted overlay descriptor for one live visible `nv.particles` emitter in surface coordinates.
public struct NvParticlesOverlayDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NvParticlesProps
    public let baseOpacity: Double

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        props: NvParticlesProps,
        baseOpacity: Double
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.props = props
        self.baseOpacity = baseOpacity.isFinite ? min(1.0, max(0.0, baseOpacity)) : 1.0
    }
}

#if !os(watchOS)
@MainActor
private func nvMakeParticlesView(for descriptor: NvParticlesOverlayDescriptor) -> NvAppleParticlesView {
    let view = NvAppleParticlesView(frame: CGRect(origin: .zero, size: descriptor.frame.size))
    view.apply(descriptor.props.toCParams(baseOpacity: Float(descriptor.baseOpacity), visible: true))
    return view
}

@MainActor
private func nvApplyParticles(_ descriptor: NvParticlesOverlayDescriptor, to view: NvAppleParticlesView) {
    view.apply(descriptor.props.toCParams(baseOpacity: Float(descriptor.baseOpacity), visible: true))
}

#if os(macOS)
private struct NvPlatformParticlesView: NSViewRepresentable {
    let descriptor: NvParticlesOverlayDescriptor
    func makeNSView(context: Context) -> NvAppleParticlesView { nvMakeParticlesView(for: descriptor) }
    func updateNSView(_ nsView: NvAppleParticlesView, context: Context) { nvApplyParticles(descriptor, to: nsView) }
}
#elseif canImport(UIKit)
private struct NvPlatformParticlesView: UIViewRepresentable {
    let descriptor: NvParticlesOverlayDescriptor
    func makeUIView(context: Context) -> NvAppleParticlesView { nvMakeParticlesView(for: descriptor) }
    func updateUIView(_ uiView: NvAppleParticlesView, context: Context) { nvApplyParticles(descriptor, to: uiView) }
}
#endif
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.particles` (`NvParticlesTables.Particles.key`)
/// via native `CAEmitterLayer` (`NvAppleParticlesView`) with hit-test pass-through (`allowsHitTesting(false)`).
public final class NvParticlesOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvParticlesTables.Particles.key }

    public var mountsNativeOverlays: Bool { true }

    public var rendersChildrenInOverlay: Bool { false }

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
        let props = NvParticlesProps.decode(table: table, row: rowIndex)
        let payload = NvParticlesOverlayDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            props: props,
            baseOpacity: opacity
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
        let props = NvParticlesProps.decode(table: paintContext.table, row: paintContext.rowIndex)
        guard props.burstSeq > 0 || props.mode == .stream else { return }
        let count = Int(min(props.effectiveCount, 32))
        let w = paintContext.rect.width
        let h = paintContext.rect.height
        guard w > 0, h > 0 else { return }
        let plen = max(1, Int(props.paletteLen))
        var state: UInt64 = (UInt64(props.burstSeq) << 32) ^ 0x9E37_79B9_7F4A_7C15
        for i in 0..<count {
            state = state &+ 0x9E37_79B9_7F4A_7C15
            var z = state
            z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
            z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
            let r1 = Double((z ^ (z >> 31)) >> 40) / 16_777_216.0
            state = state &+ 0x9E37_79B9_7F4A_7C15
            let r2 = Double((state ^ (state >> 29)) >> 40) / 16_777_216.0
            let px = paintContext.rect.minX + (0.12 + 0.76 * r1) * w
            let py = paintContext.rect.minY + (0.12 + 0.76 * r2) * h
            let sz = NvParticlesProps.baseSizePx * CGFloat(props.scale)
            let packed = props.palette[i % plen]
            let color = Color(
                .sRGB,
                red: Double(packed & 0xFF) / 255.0,
                green: Double((packed >> 8) & 0xFF) / 255.0,
                blue: Double((packed >> 16) & 0xFF) / 255.0,
                opacity: Double((packed >> 24) & 0xFF) / 255.0 * 0.9
            )
            let dot = CGRect(x: px - sz * 0.4, y: py - sz * 0.4, width: sz * 0.8, height: sz * 0.8)
            context.fill(Path(ellipseIn: dot), with: .color(color))
        }
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvParticlesOverlayDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(
            NvClippedOverlayHost(
                nodeId: desc.id,
                frame: desc.frame,
                visibleClip: desc.visibleClip,
                cornerRadius: 0,
                store: controller.store,
                hasForegroundContent: false,
                foregroundOpacity: desc.baseOpacity,
                allowsHitTesting: false
            ) {
                #if !os(watchOS)
                NvPlatformParticlesView(descriptor: desc)
                    .allowsHitTesting(false)
                #else
                EmptyView()
                #endif
            }
            .allowsHitTesting(false)
        )
    }
}

public extension NvSceneStore {
    /// Returns all currently mounted `nv.particles` overlays in surface order.
    func particleEmitters() -> [NvParticlesOverlayDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvParticlesOverlayDescriptor.self)
        }
    }
}
