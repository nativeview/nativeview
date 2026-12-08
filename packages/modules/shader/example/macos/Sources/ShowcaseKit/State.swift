import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import SwiftUI

/// All 6 selectable shader showcase modes: the 5 built-in `NvShaderPreset`s plus a custom MSL
/// fragment shader (`customPlasma`), matching `packages/modules/shader/example/src/state.rs`.
public enum ShaderShowcaseMode: String, CaseIterable, Identifiable, Sendable {
    case meshGradient
    case auroraGlow
    case rippleWave
    case noiseGrain
    case chromaticGlass
    case customPlasma

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .meshGradient: "Mesh"
        case .auroraGlow: "Aurora"
        case .rippleWave: "Ripple"
        case .noiseGrain: "Grain"
        case .chromaticGlass: "Glass"
        case .customPlasma: "Custom"
        }
    }

    public var fullName: String {
        switch self {
        case .meshGradient: "Mesh Gradient"
        case .auroraGlow: "Aurora Glow"
        case .rippleWave: "Ripple Wave"
        case .noiseGrain: "Noise Grain"
        case .chromaticGlass: "Chromatic Glass"
        case .customPlasma: "Custom Plasma (MSL)"
        }
    }

    public var preset: NvShaderPreset {
        switch self {
        case .meshGradient: .meshGradient
        case .auroraGlow: .auroraGlow
        case .rippleWave: .rippleWave
        case .noiseGrain: .noiseGrain
        case .chromaticGlass: .chromaticGlass
        case .customPlasma: .custom
        }
    }

    public var next: ShaderShowcaseMode {
        let all = Self.allCases
        let idx = all.firstIndex(of: self) ?? 0
        return all[(idx + 1) % all.count]
    }
}

/// Curated 4-color palettes bound to shader uniforms matching `packages/modules/shader/example/src/state.rs`.
public enum ShaderShowcasePalette: String, CaseIterable, Identifiable, Sendable {
    case oceanic
    case sunset
    case emerald

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .oceanic: "Oceanic"
        case .sunset: "Sunset"
        case .emerald: "Emerald"
        }
    }

    public var next: ShaderShowcasePalette {
        switch self {
        case .oceanic: .sunset
        case .sunset: .emerald
        case .emerald: .oceanic
        }
    }

    public var colors: (a: Rgba, b: Rgba, c: Rgba, d: Rgba, bg: Rgba) {
        switch self {
        case .oceanic:
            return (
                Rgba(r: 14, g: 165, b: 233),
                Rgba(r: 99, g: 102, b: 241),
                Rgba(r: 236, g: 72, b: 153),
                Rgba(r: 15, g: 23, b: 42),
                Rgba(r: 11, g: 17, b: 32)
            )
        case .sunset:
            return (
                Rgba(r: 249, g: 115, b: 22),
                Rgba(r: 239, g: 68, b: 68),
                Rgba(r: 168, g: 85, b: 247),
                Rgba(r: 30, g: 27, b: 75),
                Rgba(r: 24, g: 15, b: 34)
            )
        case .emerald:
            return (
                Rgba(r: 16, g: 185, b: 129),
                Rgba(r: 6, g: 182, b: 212),
                Rgba(r: 132, g: 204, b: 22),
                Rgba(r: 6, g: 78, b: 59),
                Rgba(r: 5, g: 26, b: 22)
            )
        }
    }

    public var swatchColors: [Color] {
        let p = colors
        return [p.a, p.b, p.c].map { c in
            Color(
                .sRGB,
                red: Double(c.r) / 255.0,
                green: Double(c.g) / 255.0,
                blue: Double(c.b) / 255.0,
                opacity: 1.0
            )
        }
    }
}

/// Corner curve option matching `Visual.cornerCurve` (`NvCornerCurve`).
public enum ShowcaseCornerCurve: String, CaseIterable, Identifiable, Sendable {
    case circular
    case continuous

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .circular: "Circular"
        case .continuous: "Continuous"
        }
    }

    public var wireValue: NvCornerCurve {
        switch self {
        case .circular: .circular
        case .continuous: .continuous
        }
    }
}

/// Custom MSL shader sources used by the `CustomPlasma` showcase mode and fallback tests.
public enum CustomShaderSources {
    /// Real Metal Shading Language plasma fragment shader matching `CUSTOM_PLASMA_MSL` in Rust.
    public static let plasmaMsl = """
    #include <metal_stdlib>
    using namespace metal;
    struct Uniforms {
        float2 iResolution;
        float iTime;
        float uIntensity;
        float4 uColorA;
        float4 uColorB;
    };
    fragment float4 nv_fragment(float4 pos [[position]], constant Uniforms& u [[buffer(0)]]) {
        float2 uv = pos.xy / max(u.iResolution, float2(1.0));
        float wave = 0.5 + 0.5 * sin(uv.x * 8.0 + u.iTime * 2.0) * cos(uv.y * 6.0 - u.iTime * 1.5);
        float mixFactor = clamp(wave * u.uIntensity, 0.0, 1.0);
        float3 rgb = mix(u.uColorA.rgb, u.uColorB.rgb, mixFactor);
        return float4(rgb, 1.0);
    }
    """

    /// Intentionally invalid MSL source with a `fragment` entry point that fails Metal compilation.
    public static let invalidMsl = """
    #include <metal_stdlib>
    using namespace metal;
    fragment half4 nv_broken_showcase_frag(float4 pos [[position]]) {
        return half4(nv_undefined_showcase_symbol, 1.0h);
    }
    """

    /// Canonical `nv.res.shader_source` wire bytes encoding `plasmaMsl`.
    public static func encodedPlasmaSource() -> [UInt8] {
        guard let bytes = NvShaderSourceView.encode(msl: plasmaMsl) else {
            preconditionFailure("CustomShaderSources.plasmaMsl failed NvShaderSourceView.encode")
        }
        return bytes
    }
}

/// Formatted uniform entry for the live readout panel.
public struct UniformReadoutItem: Equatable, Identifiable, Sendable {
    public let name: String
    public let value: String

    public var id: String { name }

    public init(name: String, value: String) {
        self.name = name
        self.value = value
    }
}

/// Interactive configuration driving the macOS SwiftUI + Metal shader showcase.
public struct ShaderShowcaseConfig: Equatable, Sendable {
    public static let stageSize = CGSize(width: 560, height: 280)
    public static let defaultTimeS: Float = 0.75

    public var mode: ShaderShowcaseMode
    public var palette: ShaderShowcasePalette
    public var timeS: Float
    public var animate: Bool
    public var paused: Bool
    public var clipToBounds: Bool
    public var cornerCurve: ShowcaseCornerCurve
    public var cornerRadius: CGFloat
    public var intensity: Float

    public init(
        mode: ShaderShowcaseMode = .meshGradient,
        palette: ShaderShowcasePalette = .oceanic,
        timeS: Float = defaultTimeS,
        animate: Bool = false,
        paused: Bool = false,
        clipToBounds: Bool = true,
        cornerCurve: ShowcaseCornerCurve = .continuous,
        cornerRadius: CGFloat = 24.0,
        intensity: Float = 1.0
    ) {
        self.mode = mode
        self.palette = palette
        self.timeS = timeS
        self.animate = animate
        self.paused = paused
        self.clipToBounds = clipToBounds
        self.cornerCurve = cornerCurve
        self.cornerRadius = cornerRadius
        self.intensity = intensity
    }

    public var sanitizedTimeS: Float {
        NvShaderUniformValue.sanitizeFloat(timeS)
    }

    public var sanitizedIntensity: Float {
        guard intensity.isFinite else { return 1.0 }
        return min(max(intensity, 0.0), 2.0)
    }

    public var shaderFlags: NvShaderFlags {
        var raw: UInt32 = 0
        if animate { raw |= NvShaderFlags.animateBit }
        if paused { raw |= NvShaderFlags.pausedBit }
        if clipToBounds { raw |= NvShaderFlags.clipToBoundsBit }
        return NvShaderFlags(rawValue: raw)
    }

    public var isRunning: Bool {
        shaderFlags.isRunning
    }

    public mutating func stepTime(by delta: Float = 0.25) {
        let next = sanitizedTimeS + NvShaderUniformValue.sanitizeFloat(delta)
        timeS = (next * 100.0).rounded() / 100.0
    }

    public mutating func resetTime() {
        timeS = 0.0
    }

    public mutating func toggleAnimate() {
        animate.toggle()
        if !animate {
            paused = false
        }
    }

    public mutating func togglePause() {
        paused.toggle()
    }

    /// Typed uniform entries matching `build_uniforms` in `packages/modules/shader/example/src/state.rs`.
    public func uniformEntries() -> [(String, NvShaderUniformValue)] {
        let p = palette.colors
        let inten = sanitizedIntensity
        switch mode {
        case .meshGradient:
            return [
                ("uColorA", .color(p.a)),
                ("uColorB", .color(p.b)),
                ("uColorC", .color(p.c)),
                ("uColorD", .color(p.d)),
                ("uSpeed", .float(1.0)),
            ]
        case .auroraGlow:
            return [
                ("uPrimary", .color(p.a)),
                ("uSecondary", .color(p.c)),
                ("uBackground", .color(p.bg)),
                ("uIntensity", .float(inten)),
                ("uSpeed", .float(1.1)),
            ]
        case .rippleWave:
            return [
                ("uColorA", .color(p.a)),
                ("uColorB", .color(p.d)),
                ("uAmplitude", .float(0.65 * inten)),
                ("uFrequency", .float(18.0)),
                ("uSpeed", .float(2.4)),
            ]
        case .noiseGrain:
            return [
                ("uTint", .color(p.b)),
                ("uBackground", .color(p.bg)),
                ("uAmount", .float(min(0.45 * inten, 1.0))),
                ("uScale", .float(32.0)),
            ]
        case .chromaticGlass:
            return [
                ("uTint", .color(p.a)),
                ("uDispersion", .float(0.25 * inten)),
                ("uIntensity", .float(min(inten, 1.0))),
                ("uSpeed", .float(1.0)),
            ]
        case .customPlasma:
            return [
                ("uColorA", .color(p.a)),
                ("uColorB", .color(p.c)),
                ("uIntensity", .float(inten)),
            ]
        }
    }

    /// Encodes `uniformEntries()` into canonical `nv.res.shader_uniforms` wire bytes.
    public func encodedUniformBytes() -> [UInt8] {
        guard let bytes = NvShaderUniformsView.encode(uniformEntries()) else {
            preconditionFailure("ShaderShowcaseConfig.uniformEntries failed NvShaderUniformsView.encode")
        }
        return bytes
    }

    /// Human-readable uniform readout reflecting the active palette and mode.
    public var uniformReadout: [UniformReadoutItem] {
        uniformEntries().map { name, val in
            UniformReadoutItem(name: name, value: Self.formatUniform(val))
        }
    }

    private static func formatUniform(_ value: NvShaderUniformValue) -> String {
        switch value {
        case let .float(v):
            return String(format: "%.2f", v)
        case let .vec2(v):
            return String(format: "(%.2f, %.2f)", v.x, v.y)
        case let .vec3(v):
            return String(format: "(%.2f, %.2f, %.2f)", v.x, v.y, v.z)
        case let .vec4(v):
            return String(format: "(%.2f, %.2f, %.2f, %.2f)", v.x, v.y, v.z, v.w)
        case let .color(c):
            return String(format: "#%02X%02X%02X", c.r, c.g, c.b)
        case let .int(i):
            return "\(i)"
        }
    }
}
