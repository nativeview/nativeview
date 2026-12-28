import CoreGraphics
import Foundation
import NativeViewParticlesAppleCore
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Standalone SwiftUI particle emitter backed by platform-native `CAEmitterLayer` + `CAEmitterCell`
/// (`NvAppleParticlesView`), requiring no `NvSurfaceController` or `NvSceneView`.
///
/// Always passes pointer/touch hit-testing through (`allowsHitTesting(false)`) and returns to 0 Hz
/// idle (`birthRate = 0`) once bursts finish or when paused.
public struct NvParticles: View {
    public let props: NvParticlesProps
    public let opacity: Double
    public let onBurstComplete: (@Sendable () -> Void)?

    /// Creates a standalone particle emitter from explicit `NvParticlesProps`.
    public init(
        props: NvParticlesProps,
        burstSeq: UInt32? = nil,
        opacity: Double = 1.0,
        onBurstComplete: (@Sendable () -> Void)? = nil
    ) {
        self.props = burstSeq.map { props.with(burstSeq: $0) } ?? props
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.onBurstComplete = onBurstComplete
    }

    /// Creates a standalone particle emitter from a built-in preset (`confetti`, `sparkles`,
    /// `celebrationBurst`, `coinBurst`).
    public init(
        preset: NvParticlesPreset = .confetti,
        burstSeq: UInt32 = 0,
        mode: NvEmissionMode = .burst,
        reducedMotion: Bool = false,
        paused: Bool = false,
        clipToBounds: Bool = false,
        opacity: Double = 1.0,
        onBurstComplete: (@Sendable () -> Void)? = nil
    ) {
        var flags: UInt32 = 0
        if reducedMotion { flags |= UInt32(NvParticlesPolicy.particlesFlagReducedMotion) }
        if paused { flags |= UInt32(NvParticlesPolicy.particlesFlagPaused) }
        if clipToBounds { flags |= UInt32(NvParticlesPolicy.particlesFlagClipToBounds) }
        self.props = NvParticlesProps.preset(preset, burstSeq: burstSeq, mode: mode, flags: flags)
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.onBurstComplete = onBurstComplete
    }

    public var body: some View {
        #if !os(watchOS)
        NvStandaloneParticlesRepresentable(
            props: props,
            opacity: opacity,
            onBurstComplete: onBurstComplete
        )
        .allowsHitTesting(false)
        #else
        Canvas { context, size in
            nvPaintParticlesFallback(props: props, rect: CGRect(origin: .zero, size: size), into: &context)
        }
        .opacity(opacity)
        .allowsHitTesting(false)
        #endif
    }
}

/// Deterministic static Canvas fallback used on watchOS.
public func nvPaintParticlesFallback(
    props: NvParticlesProps,
    rect: CGRect,
    into context: inout GraphicsContext
) {
    guard props.burstSeq > 0 || props.mode == .stream else { return }
    let count = Int(min(props.effectiveCount, 32))
    let w = rect.width
    let h = rect.height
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
        let px = rect.minX + (0.12 + 0.76 * r1) * w
        let py = rect.minY + (0.12 + 0.76 * r2) * h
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

#if !os(watchOS)
@MainActor
private final class NvParticlesCoordinator {
    var lastBurstSeq: UInt32 = 0
    var completionWork: DispatchWorkItem?

    func sync(
        props: NvParticlesProps,
        opacity: Double,
        onBurstComplete: (@Sendable () -> Void)?,
        view: NvAppleParticlesView
    ) {
        let isNewBurst = props.mode == .burst && !props.isPaused && props.burstSeq > lastBurstSeq && props.burstSeq > 0
        lastBurstSeq = props.burstSeq
        view.apply(props.toCParams(baseOpacity: Float(opacity), visible: true))

        if isNewBurst, let callback = onBurstComplete {
            completionWork?.cancel()
            let delaySeconds = Double(props.lifetimeMs) * 0.001 * 1.28 + 0.08
            let item = DispatchWorkItem {
                callback()
            }
            completionWork = item
            DispatchQueue.main.asyncAfter(deadline: .now() + delaySeconds, execute: item)
        } else if props.isPaused || props.mode == .stream {
            completionWork?.cancel()
            completionWork = nil
        }
    }

    func cancel() {
        completionWork?.cancel()
        completionWork = nil
    }
}

private struct NvStandaloneParticlesRepresentable {
    let props: NvParticlesProps
    let opacity: Double
    let onBurstComplete: (@Sendable () -> Void)?

    @MainActor
    func makeCoordinator() -> NvParticlesCoordinator { NvParticlesCoordinator() }

    @MainActor
    func makePlatformView(coordinator: NvParticlesCoordinator) -> NvAppleParticlesView {
        let view = NvAppleParticlesView(frame: .zero)
        coordinator.sync(props: props, opacity: opacity, onBurstComplete: onBurstComplete, view: view)
        return view
    }

    @MainActor
    func updatePlatformView(_ view: NvAppleParticlesView, coordinator: NvParticlesCoordinator) {
        coordinator.sync(props: props, opacity: opacity, onBurstComplete: onBurstComplete, view: view)
    }

    @MainActor
    static func dismantlePlatformView(_ view: NvAppleParticlesView, coordinator: NvParticlesCoordinator) {
        coordinator.cancel()
        view.stopEmission()
    }
}

#if os(macOS)
extension NvStandaloneParticlesRepresentable: NSViewRepresentable {
    func makeNSView(context: Context) -> NvAppleParticlesView {
        makePlatformView(coordinator: context.coordinator)
    }

    func updateNSView(_ nsView: NvAppleParticlesView, context: Context) {
        updatePlatformView(nsView, coordinator: context.coordinator)
    }

    static func dismantleNSView(_ nsView: NvAppleParticlesView, coordinator: NvParticlesCoordinator) {
        dismantlePlatformView(nsView, coordinator: coordinator)
    }
}
#elseif canImport(UIKit)
extension NvStandaloneParticlesRepresentable: UIViewRepresentable {
    func makeUIView(context: Context) -> NvAppleParticlesView {
        makePlatformView(coordinator: context.coordinator)
    }

    func updateUIView(_ uiView: NvAppleParticlesView, context: Context) {
        updatePlatformView(uiView, coordinator: context.coordinator)
    }

    static func dismantleUIView(_ uiView: NvAppleParticlesView, coordinator: NvParticlesCoordinator) {
        dismantlePlatformView(uiView, coordinator: coordinator)
    }
}
#endif
#endif
