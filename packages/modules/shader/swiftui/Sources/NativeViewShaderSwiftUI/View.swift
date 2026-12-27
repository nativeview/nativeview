import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import SwiftUI

/// Standalone SwiftUI fragment shader `View` (`NvShader`) backed by `NvShaderMetalRenderer`
/// (Metal GPU pipeline with automatic `NvShaderCpuReference` fallback).
///
/// Uses `TimelineView(.animation)` only when `animate && !paused` (0 Hz at rest) and requires
/// zero `NvSurfaceController` or Rust scene host.
public struct NvShader: View {
    public let preset: NvShaderPreset
    public let customMsl: String?
    public let sourceData: Data?
    public let uniformsData: Data?
    public let timeS: Float
    public let animate: Bool
    public let paused: Bool
    public let clipToBounds: Bool
    public let cornerRadius: CGFloat
    public let continuousCorners: Bool
    public let renderer: NvShaderMetalRenderer

    @Environment(\.displayScale) private var displayScale
    @Environment(\.accessibilityReduceMotion) private var reducedMotion
    @State private var clock = ShaderAnimationClock()

    private struct Playback: Equatable {
        let time: Float
        let animate, paused, reduced: Bool
    }

    /// Creates a standalone shader view rendering a built-in preset or custom MSL source.
    public init(
        preset: NvShaderPreset = .meshGradient,
        customMsl: String? = nil,
        sourceData: Data? = nil,
        uniformsData: Data? = nil,
        timeS: Float = 0.0,
        animate: Bool = false,
        paused: Bool = false,
        clipToBounds: Bool = true,
        cornerRadius: CGFloat = 0.0,
        continuousCorners: Bool = false,
        renderer: NvShaderMetalRenderer = .shared
    ) {
        self.preset = preset
        self.customMsl = customMsl
        self.sourceData = sourceData
        self.uniformsData = uniformsData
        self.timeS = NvShaderUniformValue.sanitizeFloat(timeS)
        self.animate = animate
        self.paused = paused
        self.clipToBounds = clipToBounds
        self.cornerRadius = (cornerRadius.isFinite && cornerRadius > 0) ? cornerRadius : 0
        self.continuousCorners = continuousCorners
        self.renderer = renderer
    }

    /// Authored playback intent, before applying accessibility settings.
    public var isRunning: Bool { animate && !paused }

    public var body: some View {
        let playback = Playback(time: timeS, animate: animate, paused: paused, reduced: reducedMotion)
        TimelineView(.animation(paused: !isRunning || reducedMotion)) { _ in
            let now = ProcessInfo.processInfo.systemUptime
            canvasView(resolvedTimeS: sample(playback, at: now))
        }
        .onAppear { sync(playback) }
        .onChange(of: playback) { sync($0) }
    }

    private func sample(_ playback: Playback, at now: TimeInterval) -> Float {
        var frame = clock
        frame.sync(time: playback.time, animate: playback.animate, paused: playback.paused,
                   reduced: playback.reduced, now: now)
        return frame.value(at: now)
    }

    private func sync(_ playback: Playback) {
        clock.sync(time: playback.time, animate: playback.animate, paused: playback.paused,
                   reduced: playback.reduced, now: ProcessInfo.processInfo.systemUptime)
    }

    @ViewBuilder
    private func canvasView(resolvedTimeS: Float) -> some View {
        let rawCanvas = Canvas { context, size in
            guard size.width > 0, size.height > 0 else { return }
            let scale = max(1.0, min(4.0, Double(displayScale)))
            let maxDim = Double(NvShaderMetalRenderer.maxRenderDimension)
            var pw = ceil(Double(size.width) * scale)
            var ph = ceil(Double(size.height) * scale)
            if pw > maxDim || ph > maxDim {
                let ratio = maxDim / max(pw, ph)
                pw = floor(pw * ratio)
                ph = floor(ph * ratio)
            }
            let w = max(1, Int(pw))
            let h = max(1, Int(ph))
            guard let image = renderFrame(width: w, height: h, timeS: resolvedTimeS, scale: Float(scale)) else {
                return
            }
            context.draw(Image(decorative: image, scale: CGFloat(scale)), in: CGRect(origin: .zero, size: size))
        }

        if clipToBounds {
            if cornerRadius > 0 {
                let style: RoundedCornerStyle = continuousCorners ? .continuous : .circular
                rawCanvas.clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: style))
            } else {
                rawCanvas.clipped()
            }
        } else {
            rawCanvas
        }
    }

    /// Synchronously renders one frame for testing or offscreen snapshots.
    public func renderFrame(width: Int, height: Int, timeS: Float? = nil, scale: Float = 1.0) -> CGImage? {
        let effectiveTime = NvShaderUniformValue.sanitizeFloat(timeS ?? self.timeS)
        let resolvedMsl: String?
        if let customMsl, !customMsl.isEmpty {
            resolvedMsl = customMsl
        } else if let sourceData, !sourceData.isEmpty {
            resolvedMsl = sourceData.withUnsafeBytes { raw in
                NvShaderSourceView(bytes: raw)?.msl
            }
        } else {
            resolvedMsl = nil
        }

        if let uniformsData, !uniformsData.isEmpty {
            return uniformsData.withUnsafeBytes { raw in
                let view = NvShaderUniformsView(bytes: raw)
                return renderer.renderCGImage(
                    preset: preset,
                    customMsl: resolvedMsl,
                    uniforms: view,
                    width: width,
                    height: height,
                    timeS: effectiveTime,
                    displayScale: scale
                )
            }
        }

        return renderer.renderCGImage(
            preset: preset,
            customMsl: resolvedMsl,
            uniforms: nil,
            width: width,
            height: height,
            timeS: effectiveTime,
            displayScale: scale
        )
    }
}
