import CoreGraphics
import Foundation
import NativeViewHost

/// Deterministic CPU reference evaluator for built-in `NvShaderPreset`s matching
/// `packages/modules/shader/src/cpu.rs` formula-for-formula.
public enum NvShaderCpuReference {
    // Precomputed `xxh64(name, 0)` keys for built-in preset uniform names.
    public static let uColorA = Key64.of("uColorA")
    public static let uColorB = Key64.of("uColorB")
    public static let uColorC = Key64.of("uColorC")
    public static let uColorD = Key64.of("uColorD")
    public static let uPrimary = Key64.of("uPrimary")
    public static let uSecondary = Key64.of("uSecondary")
    public static let uBackground = Key64.of("uBackground")
    public static let uTint = Key64.of("uTint")
    public static let uCenter = Key64.of("uCenter")
    public static let uSpeed = Key64.of("uSpeed")
    public static let uIntensity = Key64.of("uIntensity")
    public static let uFrequency = Key64.of("uFrequency")
    public static let uAmplitude = Key64.of("uAmplitude")
    public static let uAmount = Key64.of("uAmount")
    public static let uScale = Key64.of("uScale")
    public static let uDispersion = Key64.of("uDispersion")

    // Default colors matching `packages/modules/shader/src/presets.rs`.
    public static let defaultMeshA = Rgba(r: 37, g: 99, b: 235)
    public static let defaultMeshB = Rgba(r: 124, g: 58, b: 237)
    public static let defaultMeshC = Rgba(r: 14, g: 165, b: 233)
    public static let defaultMeshD = Rgba(r: 236, g: 72, b: 153)

    public static let defaultAuroraPrimary = Rgba(r: 34, g: 211, b: 238)
    public static let defaultAuroraSecondary = Rgba(r: 168, g: 85, b: 247)
    public static let defaultAuroraBg = Rgba(r: 9, g: 13, b: 28)

    public static let defaultRippleA = Rgba(r: 15, g: 23, b: 42)
    public static let defaultRippleB = Rgba(r: 56, g: 189, b: 248)

    public static let defaultNoiseTint = Rgba(r: 226, g: 232, b: 240)
    public static let defaultNoiseBg = Rgba(r: 24, g: 24, b: 32)

    public static let defaultGlassTint = Rgba(r: 30, g: 41, b: 59)

    private static let srgbColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!

    @inline(__always)
    private static func clamp01(_ v: Float) -> Float {
        min(max(v, 0), 1)
    }

    @inline(__always)
    private static func mix3(_ a: SIMD3<Float>, _ b: SIMD3<Float>, _ t: Float) -> SIMD3<Float> {
        a + (b - a) * t
    }

    @inline(__always)
    private static func toU8(_ v: Float) -> UInt8 {
        let clamped = v.isFinite ? clamp01(v) : 0
        return UInt8(clamped * 255.0 + 0.5)
    }

    @inline(__always)
    private static func rgbOr(_ uniforms: NvShaderUniformsView?, _ key: Key64, _ def: Rgba) -> SIMD3<Float> {
        let c = uniforms?.rgba(for: key, default: def) ?? NvShaderUniformValue.colorToFloat4(def)
        return SIMD3<Float>(c.x, c.y, c.z)
    }

    @inline(__always)
    private static func floatOr(_ uniforms: NvShaderUniformsView?, _ key: Key64, _ def: Float) -> Float {
        uniforms?.float(for: key, default: def) ?? def
    }

    @inline(__always)
    private static func vec2Or(_ uniforms: NvShaderUniformsView?, _ key: Key64, _ def: SIMD2<Float>) -> SIMD2<Float> {
        uniforms?.vec2(for: key, default: def) ?? def
    }

    /// Evaluates `preset` at normalized top-left `(u, v)` and `timeS`, returning sRGB RGBA8.
    /// Matches `packages/modules/shader/src/cpu.rs::eval_preset_rgba`.
    public static func evalPresetRgba(
        preset: NvShaderPreset,
        u rawU: Float,
        v rawV: Float,
        timeS rawTime: Float,
        uniforms: NvShaderUniformsView? = nil
    ) -> (UInt8, UInt8, UInt8, UInt8) {
        let u = NvShaderUniformValue.sanitizeFloat(rawU)
        let v = NvShaderUniformValue.sanitizeFloat(rawV)
        let time = NvShaderUniformValue.sanitizeFloat(rawTime)

        let rgb: SIMD3<Float>
        switch preset {
        case .custom:
            return (15, 23, 42, 255)
        case .meshGradient:
            let ca = rgbOr(uniforms, uColorA, defaultMeshA)
            let cb = rgbOr(uniforms, uColorB, defaultMeshB)
            let cc = rgbOr(uniforms, uColorC, defaultMeshC)
            let cd = rgbOr(uniforms, uColorD, defaultMeshD)
            let speed = floatOr(uniforms, uSpeed, 1.0)
            rgb = evalMesh(u: u, v: v, t: time * speed, ca: ca, cb: cb, cc: cc, cd: cd)
        case .auroraGlow:
            let primary = rgbOr(uniforms, uPrimary, defaultAuroraPrimary)
            let secondary = rgbOr(uniforms, uSecondary, defaultAuroraSecondary)
            let bg = rgbOr(uniforms, uBackground, defaultAuroraBg)
            let intensity = min(max(floatOr(uniforms, uIntensity, 0.85), 0), 2.0)
            let speed = floatOr(uniforms, uSpeed, 1.0)
            rgb = evalAurora(u: u, v: v, t: time * speed, primary: primary, secondary: secondary, bg: bg, intensity: intensity)
        case .rippleWave:
            let ca = rgbOr(uniforms, uColorA, defaultRippleA)
            let cb = rgbOr(uniforms, uColorB, defaultRippleB)
            let center = vec2Or(uniforms, uCenter, SIMD2<Float>(0.5, 0.5))
            let freq = floatOr(uniforms, uFrequency, 18.0)
            let amp = floatOr(uniforms, uAmplitude, 0.65)
            let speed = floatOr(uniforms, uSpeed, 2.5)
            rgb = evalRipple(u: u, v: v, time: time, ca: ca, cb: cb, center: center, freq: freq, amp: amp, speed: speed)
        case .noiseGrain:
            let tint = rgbOr(uniforms, uTint, defaultNoiseTint)
            let bg = rgbOr(uniforms, uBackground, defaultNoiseBg)
            let amount = clamp01(floatOr(uniforms, uAmount, 0.28))
            let scale = max(floatOr(uniforms, uScale, 64.0), 1.0)
            rgb = evalNoise(u: u, v: v, time: time, tint: tint, bg: bg, amount: amount, scale: scale)
        case .chromaticGlass:
            let tint = rgbOr(uniforms, uTint, defaultGlassTint)
            let dispersion = floatOr(uniforms, uDispersion, 0.25)
            let intensity = clamp01(floatOr(uniforms, uIntensity, 0.75))
            let speed = floatOr(uniforms, uSpeed, 1.0)
            rgb = evalChromatic(u: u, v: v, t: time * speed, tint: tint, dispersion: dispersion, intensity: intensity)
        }
        return (toU8(rgb.x), toU8(rgb.y), toU8(rgb.z), 255)
    }

    @inline(__always)
    private static func evalMesh(
        u: Float, v: Float, t: Float,
        ca: SIMD3<Float>, cb: SIMD3<Float>, cc: SIMD3<Float>, cd: SIMD3<Float>
    ) -> SIMD3<Float> {
        let wx = clamp01(u + 0.12 * sinf(v * Float.pi + t))
        let wy = clamp01(v + 0.12 * cosf(u * Float.pi - t * 0.8))
        let sx = wx * wx * (3.0 - 2.0 * wx)
        let sy = wy * wy * (3.0 - 2.0 * wy)
        return mix3(mix3(ca, cb, sx), mix3(cc, cd, sx), sy)
    }

    @inline(__always)
    private static func evalAurora(
        u: Float, v: Float, t: Float,
        primary: SIMD3<Float>, secondary: SIMD3<Float>, bg: SIMD3<Float>, intensity: Float
    ) -> SIMD3<Float> {
        let wave1: Float = 0.35 + 0.16 * sinf(u * 4.2 + t * 0.9) + 0.08 * cosf(u * 7.5 - t * 0.6)
        let wave2: Float = 0.62 + 0.14 * cosf(u * 3.4 - t * 0.7) + 0.07 * sinf(u * 6.3 + t * 1.1)
        let d1 = v - wave1
        let d2 = v - wave2
        let band1 = expf(-18.0 * d1 * d1)
        let band2 = expf(-14.0 * d2 * d2)
        return bg + (primary * band1 + secondary * band2) * intensity
    }

    @inline(__always)
    private static func evalRipple(
        u: Float, v: Float, time: Float,
        ca: SIMD3<Float>, cb: SIMD3<Float>, center: SIMD2<Float>,
        freq: Float, amp: Float, speed: Float
    ) -> SIMD3<Float> {
        let dx = u - center.x
        let dy = v - center.y
        let dist = sqrtf(dx * dx + dy * dy)
        let wave: Float = 0.5 + 0.5 * sinf(dist * freq - time * speed)
        let atten = expf(-dist * 2.5)
        let k = clamp01(wave * atten * amp + (1.0 - atten) * 0.25)
        return mix3(ca, cb, k)
    }

    @inline(__always)
    private static func evalNoise(
        u: Float, v: Float, time: Float,
        tint: SIMD3<Float>, bg: SIMD3<Float>, amount: Float, scale: Float
    ) -> SIMD3<Float> {
        let gx = floorf(u * scale)
        let gy = floorf(v * scale)
        let grain: Float = 0.5 + 0.5 * sinf(gx * 12.9898 + gy * 78.233 + time * 1.7) * cosf(gx * 37.719 - gy * 19.137)
        let k = clamp01(grain * amount)
        return mix3(bg, tint, k)
    }

    @inline(__always)
    private static func evalChromatic(
        u: Float, v: Float, t: Float,
        tint: SIMD3<Float>, dispersion: Float, intensity: Float
    ) -> SIMD3<Float> {
        let tau: Float = 2.0 * Float.pi
        let phase = (u * 0.7 + v * 0.5) * tau + t
        let disp = dispersion * Float.pi
        let irid = SIMD3<Float>(
            0.5 + 0.5 * sinf(phase),
            0.5 + 0.5 * sinf(phase + disp),
            0.5 + 0.5 * sinf(phase + disp * 2.0)
        )
        let edge = 1.0 - 4.0 * min(min(u, 1.0 - u), min(v, 1.0 - v))
        let sheen = clamp01(edge) * 0.35 + 0.65 * (0.5 + 0.5 * cosf((u - v) * 4.5 - t * 0.6))
        let base = mix3(tint, irid, intensity * 0.55)
        let add = sheen * intensity * 0.22
        return base + SIMD3<Float>(repeating: add)
    }

    /// Evaluates `preset` into a caller-supplied tightly packed RGBA8 buffer (`width * height * 4` bytes)
    /// using pixel centers `((x + 0.5) / width, (y + 0.5) / height)`. Pre-resolves uniforms once per frame.
    @discardableResult
    public static func renderPresetRgbaBuffer(
        preset: NvShaderPreset,
        width: Int,
        height: Int,
        timeS rawTime: Float,
        uniforms: NvShaderUniformsView? = nil,
        into out: UnsafeMutableRawBufferPointer
    ) -> Bool {
        guard width > 0, height > 0 else { return false }
        let (pxCount, o1) = width.multipliedReportingOverflow(by: height)
        let (byteLen, o2) = pxCount.multipliedReportingOverflow(by: 4)
        guard !o1, !o2, out.count >= byteLen else { return false }

        let time = NvShaderUniformValue.sanitizeFloat(rawTime)
        let invW: Float = 1.0 / Float(width)
        let invH: Float = 1.0 / Float(height)
        let dst = out.bindMemory(to: UInt8.self)

        switch preset {
        case .custom:
            var off = 0
            while off < byteLen {
                dst[off] = 15
                dst[off + 1] = 23
                dst[off + 2] = 42
                dst[off + 3] = 255
                off += 4
            }
        case .meshGradient:
            let ca = rgbOr(uniforms, uColorA, defaultMeshA)
            let cb = rgbOr(uniforms, uColorB, defaultMeshB)
            let cc = rgbOr(uniforms, uColorC, defaultMeshC)
            let cd = rgbOr(uniforms, uColorD, defaultMeshD)
            let t = time * floatOr(uniforms, uSpeed, 1.0)
            var off = 0
            for y in 0..<height {
                let v = (Float(y) + 0.5) * invH
                for x in 0..<width {
                    let u = (Float(x) + 0.5) * invW
                    let rgb = evalMesh(u: u, v: v, t: t, ca: ca, cb: cb, cc: cc, cd: cd)
                    dst[off] = toU8(rgb.x); dst[off + 1] = toU8(rgb.y); dst[off + 2] = toU8(rgb.z); dst[off + 3] = 255
                    off += 4
                }
            }
        case .auroraGlow:
            let primary = rgbOr(uniforms, uPrimary, defaultAuroraPrimary)
            let secondary = rgbOr(uniforms, uSecondary, defaultAuroraSecondary)
            let bg = rgbOr(uniforms, uBackground, defaultAuroraBg)
            let intensity = min(max(floatOr(uniforms, uIntensity, 0.85), 0), 2.0)
            let t = time * floatOr(uniforms, uSpeed, 1.0)
            var off = 0
            for y in 0..<height {
                let v = (Float(y) + 0.5) * invH
                for x in 0..<width {
                    let u = (Float(x) + 0.5) * invW
                    let rgb = evalAurora(u: u, v: v, t: t, primary: primary, secondary: secondary, bg: bg, intensity: intensity)
                    dst[off] = toU8(rgb.x); dst[off + 1] = toU8(rgb.y); dst[off + 2] = toU8(rgb.z); dst[off + 3] = 255
                    off += 4
                }
            }
        case .rippleWave:
            let ca = rgbOr(uniforms, uColorA, defaultRippleA)
            let cb = rgbOr(uniforms, uColorB, defaultRippleB)
            let center = vec2Or(uniforms, uCenter, SIMD2<Float>(0.5, 0.5))
            let freq = floatOr(uniforms, uFrequency, 18.0)
            let amp = floatOr(uniforms, uAmplitude, 0.65)
            let speed = floatOr(uniforms, uSpeed, 2.5)
            var off = 0
            for y in 0..<height {
                let v = (Float(y) + 0.5) * invH
                for x in 0..<width {
                    let u = (Float(x) + 0.5) * invW
                    let rgb = evalRipple(u: u, v: v, time: time, ca: ca, cb: cb, center: center, freq: freq, amp: amp, speed: speed)
                    dst[off] = toU8(rgb.x); dst[off + 1] = toU8(rgb.y); dst[off + 2] = toU8(rgb.z); dst[off + 3] = 255
                    off += 4
                }
            }
        case .noiseGrain:
            let tint = rgbOr(uniforms, uTint, defaultNoiseTint)
            let bg = rgbOr(uniforms, uBackground, defaultNoiseBg)
            let amount = clamp01(floatOr(uniforms, uAmount, 0.28))
            let scale = max(floatOr(uniforms, uScale, 64.0), 1.0)
            var off = 0
            for y in 0..<height {
                let v = (Float(y) + 0.5) * invH
                for x in 0..<width {
                    let u = (Float(x) + 0.5) * invW
                    let rgb = evalNoise(u: u, v: v, time: time, tint: tint, bg: bg, amount: amount, scale: scale)
                    dst[off] = toU8(rgb.x); dst[off + 1] = toU8(rgb.y); dst[off + 2] = toU8(rgb.z); dst[off + 3] = 255
                    off += 4
                }
            }
        case .chromaticGlass:
            let tint = rgbOr(uniforms, uTint, defaultGlassTint)
            let dispersion = floatOr(uniforms, uDispersion, 0.25)
            let intensity = clamp01(floatOr(uniforms, uIntensity, 0.75))
            let t = time * floatOr(uniforms, uSpeed, 1.0)
            var off = 0
            for y in 0..<height {
                let v = (Float(y) + 0.5) * invH
                for x in 0..<width {
                    let u = (Float(x) + 0.5) * invW
                    let rgb = evalChromatic(u: u, v: v, t: t, tint: tint, dispersion: dispersion, intensity: intensity)
                    dst[off] = toU8(rgb.x); dst[off + 1] = toU8(rgb.y); dst[off + 2] = toU8(rgb.z); dst[off + 3] = 255
                    off += 4
                }
            }
        }
        return true
    }

    /// Renders `preset` into an sRGB `CGImage` on CPU (fallback when Metal is unavailable).
    public static func renderCGImage(
        preset: NvShaderPreset,
        width: Int,
        height: Int,
        timeS: Float,
        uniforms: NvShaderUniformsView? = nil
    ) -> CGImage? {
        guard width > 0, height > 0 else { return nil }
        let (pxCount, o1) = width.multipliedReportingOverflow(by: height)
        let (byteLen, o2) = pxCount.multipliedReportingOverflow(by: 4)
        guard !o1, !o2 else { return nil }
        var data = Data(count: byteLen)
        let ok = data.withUnsafeMutableBytes { buf in
            renderPresetRgbaBuffer(preset: preset, width: width, height: height, timeS: timeS, uniforms: uniforms, into: buf)
        }
        guard ok else { return nil }
        return makeCGImage(rgbaBytes: data, width: width, height: height)
    }

    /// Wraps a tightly packed sRGB premultiplied RGBA8 `Data` buffer as a `CGImage`.
    public static func makeCGImage(rgbaBytes: Data, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0, rgbaBytes.count == width * height * 4,
              let provider = CGDataProvider(data: rgbaBytes as CFData)
        else { return nil }
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: srgbColorSpace,
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        )
    }
}
