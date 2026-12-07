import Foundation
import NativeViewHost

/// Lowered Metal Shading Language (`[[stitchable]]`) preset sources matching
/// `packages/modules/shader/src/lower/msl.rs` plus custom MSL pipeline preparation.
public enum NvShaderMetalPresets {
    /// Default uniform entry for a built-in preset.
    public struct PresetUniformDefault: Sendable {
        public let name: String
        public let key: Key64
        public let value: NvShaderUniformValue

        public init(_ name: String, _ key: Key64, _ value: NvShaderUniformValue) {
            self.name = name
            self.key = key
            self.value = value
        }
    }

    /// Lowered MSL source for built-in presets, or `nil` for `.custom`.
    public static func mslSource(for preset: NvShaderPreset) -> String? {
        switch preset {
        case .custom: return nil
        case .meshGradient: return mslMeshGradient
        case .auroraGlow: return mslAuroraGlow
        case .rippleWave: return mslRippleWave
        case .noiseGrain: return mslNoiseGrain
        case .chromaticGlass: return mslChromaticGlass
        }
    }

    /// Default uniform values for `preset` matching `packages/modules/shader/src/presets.rs`.
    public static func defaultUniforms(for preset: NvShaderPreset) -> [PresetUniformDefault] {
        switch preset {
        case .custom:
            return []
        case .meshGradient:
            return [
                PresetUniformDefault("uColorA", NvShaderCpuReference.uColorA, .color(NvShaderCpuReference.defaultMeshA)),
                PresetUniformDefault("uColorB", NvShaderCpuReference.uColorB, .color(NvShaderCpuReference.defaultMeshB)),
                PresetUniformDefault("uColorC", NvShaderCpuReference.uColorC, .color(NvShaderCpuReference.defaultMeshC)),
                PresetUniformDefault("uColorD", NvShaderCpuReference.uColorD, .color(NvShaderCpuReference.defaultMeshD)),
                PresetUniformDefault("uSpeed", NvShaderCpuReference.uSpeed, .float(1.0)),
            ]
        case .auroraGlow:
            return [
                PresetUniformDefault("uPrimary", NvShaderCpuReference.uPrimary, .color(NvShaderCpuReference.defaultAuroraPrimary)),
                PresetUniformDefault("uSecondary", NvShaderCpuReference.uSecondary, .color(NvShaderCpuReference.defaultAuroraSecondary)),
                PresetUniformDefault("uBackground", NvShaderCpuReference.uBackground, .color(NvShaderCpuReference.defaultAuroraBg)),
                PresetUniformDefault("uIntensity", NvShaderCpuReference.uIntensity, .float(0.85)),
                PresetUniformDefault("uSpeed", NvShaderCpuReference.uSpeed, .float(1.0)),
            ]
        case .rippleWave:
            return [
                PresetUniformDefault("uColorA", NvShaderCpuReference.uColorA, .color(NvShaderCpuReference.defaultRippleA)),
                PresetUniformDefault("uColorB", NvShaderCpuReference.uColorB, .color(NvShaderCpuReference.defaultRippleB)),
                PresetUniformDefault("uCenter", NvShaderCpuReference.uCenter, .vec2(SIMD2<Float>(0.5, 0.5))),
                PresetUniformDefault("uFrequency", NvShaderCpuReference.uFrequency, .float(18.0)),
                PresetUniformDefault("uAmplitude", NvShaderCpuReference.uAmplitude, .float(0.65)),
                PresetUniformDefault("uSpeed", NvShaderCpuReference.uSpeed, .float(2.5)),
            ]
        case .noiseGrain:
            return [
                PresetUniformDefault("uTint", NvShaderCpuReference.uTint, .color(NvShaderCpuReference.defaultNoiseTint)),
                PresetUniformDefault("uBackground", NvShaderCpuReference.uBackground, .color(NvShaderCpuReference.defaultNoiseBg)),
                PresetUniformDefault("uAmount", NvShaderCpuReference.uAmount, .float(0.28)),
                PresetUniformDefault("uScale", NvShaderCpuReference.uScale, .float(64.0)),
            ]
        case .chromaticGlass:
            return [
                PresetUniformDefault("uTint", NvShaderCpuReference.uTint, .color(NvShaderCpuReference.defaultGlassTint)),
                PresetUniformDefault("uDispersion", NvShaderCpuReference.uDispersion, .float(0.25)),
                PresetUniformDefault("uIntensity", NvShaderCpuReference.uIntensity, .float(0.75)),
                PresetUniformDefault("uSpeed", NvShaderCpuReference.uSpeed, .float(1.0)),
            ]
        }
    }

    internal static let fullscreenVertexSnippet = """
    struct _NvFullscreenVertOut {
        metal::float4 position [[position]];
    };
    vertex _NvFullscreenVertOut _nv_fullscreen_vert(uint32_t vid [[vertex_id]]) {
        const metal::float2 pos[3] = {
            metal::float2(-1.0f, -1.0f),
            metal::float2( 3.0f, -1.0f),
            metal::float2(-1.0f,  3.0f)
        };
        _NvFullscreenVertOut out;
        out.position = metal::float4(pos[vid], 0.0f, 1.0f);
        return out;
    }
    """

    /// Prepared MSL compilation unit ready for `MTLDevice.makeLibrary(source:options:)`.
    internal struct PreparedMsl {
        let source: String
        let preferredVertexName: String?
        let preferredFragmentName: String?
    }

    /// Wraps either a direct `fragment` MSL shader or a `[[stitchable]]` MSL function into a
    /// complete Metal render pipeline source with a fullscreen-triangle vertex shader.
    internal static func prepareMslForPipeline(_ rawSource: String) -> PreparedMsl {
        let stripped = stripComments(rawSource)
        let hasFragment = containsIdent(stripped, "fragment")
        let hasVertex = containsIdent(stripped, "vertex")
        let prefix = rawSource.contains("metal_stdlib") ? "" : "#include <metal_stdlib>\n"

        if hasFragment {
            if hasVertex {
                return PreparedMsl(source: prefix + rawSource, preferredVertexName: nil, preferredFragmentName: nil)
            }
            let combined = prefix + rawSource + "\n" + fullscreenVertexSnippet
            return PreparedMsl(source: combined, preferredVertexName: "_nv_fullscreen_vert", preferredFragmentName: nil)
        }

        if let sig = parseStitchableSignature(stripped) {
            let cleanedSource = stripStitchableAttribute(rawSource)
            var wrapper = "\n"
            if !sig.uniformParams.isEmpty {
                wrapper += "struct _NvStitchableUniforms {\n"
                for param in sig.uniformParams {
                    wrapper += "    \(param.typeName) \(param.name);\n"
                }
                wrapper += "};\n"
            }
            wrapper += fullscreenVertexSnippet + "\n"
            if sig.uniformParams.isEmpty {
                wrapper += """
                fragment metal::half4 _nv_stitchable_frag(_NvFullscreenVertOut in [[stage_in]]) {
                    return \(sig.functionName)(in.position.xy);
                }
                """
            } else {
                let args = sig.uniformParams.map { "_nv_u.\($0.name)" }.joined(separator: ", ")
                wrapper += """
                fragment metal::half4 _nv_stitchable_frag(
                    _NvFullscreenVertOut in [[stage_in]],
                    constant _NvStitchableUniforms& _nv_u [[buffer(0)]]
                ) {
                    return \(sig.functionName)(in.position.xy, \(args));
                }
                """
            }
            return PreparedMsl(
                source: prefix + cleanedSource + wrapper,
                preferredVertexName: "_nv_fullscreen_vert",
                preferredFragmentName: "_nv_stitchable_frag"
            )
        }

        // Fallback: pass source directly so Metal produces an authentic compile error for negative caching.
        return PreparedMsl(source: prefix + rawSource, preferredVertexName: nil, preferredFragmentName: nil)
    }

    private struct StitchableSignature {
        let functionName: String
        let uniformParams: [(typeName: String, name: String)]
    }

    /// Finds the exact `[[ ... stitchable ... ]]` attribute range in `src`, ignoring bare
    /// identifier occurrences of `stitchable` outside `[[ ... ]]`.
    private static func findStitchableAttributeRange(in src: String, from start: String.Index) -> Range<String.Index>? {
        var cursor = start
        while let open = src.range(of: "[[", range: cursor..<src.endIndex) {
            guard let close = src.range(of: "]]", range: open.upperBound..<src.endIndex) else { break }
            let inner = src[open.upperBound..<close.lowerBound]
            let items = inner.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            if items.contains("stitchable") {
                return open.lowerBound..<close.upperBound
            }
            cursor = close.upperBound
        }
        return nil
    }

    private static func stripStitchableAttribute(_ src: String) -> String {
        var result = src
        var cursor = result.startIndex
        while let range = findStitchableAttributeRange(in: result, from: cursor) {
            let inner = result[result.index(range.lowerBound, offsetBy: 2)..<result.index(range.upperBound, offsetBy: -2)]
            let remaining = inner
                .split(separator: ",")
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                .filter { $0 != "stitchable" && !$0.isEmpty }
            let replacement = remaining.isEmpty ? "" : "[[\(remaining.joined(separator: ", "))]]"
            result.replaceSubrange(range, with: replacement)
            cursor = result.index(range.lowerBound, offsetBy: replacement.count)
        }
        return result
    }

    private static func stripComments(_ src: String) -> String {
        let bytes = Array(src.utf8)
        var out: [UInt8] = []
        out.reserveCapacity(bytes.count)
        var i = 0
        let n = bytes.count
        var inLine = false
        var inBlock = false
        while i < n {
            let b = bytes[i]
            if inLine {
                if b == 0x0A {
                    inLine = false
                    out.append(b)
                }
                i += 1
            } else if inBlock {
                if b == 0x2A, i + 1 < n, bytes[i + 1] == 0x2F {
                    inBlock = false
                    out.append(0x20)
                    i += 2
                } else {
                    i += 1
                }
            } else if b == 0x2F, i + 1 < n, bytes[i + 1] == 0x2F {
                inLine = true
                i += 2
            } else if b == 0x2F, i + 1 < n, bytes[i + 1] == 0x2A {
                inBlock = true
                i += 2
            } else {
                out.append(b)
                i += 1
            }
        }
        return String(decoding: out, as: UTF8.self)
    }

    private static func isIdentChar(_ c: Character) -> Bool {
        c.isASCII && (c.isLetter || c.isNumber || c == "_")
    }

    private static func containsIdent(_ src: String, _ token: String) -> Bool {
        var searchStart = src.startIndex
        while let range = src.range(of: token, range: searchStart..<src.endIndex) {
            let beforeOk = range.lowerBound == src.startIndex || !isIdentChar(src[src.index(before: range.lowerBound)])
            let afterOk = range.upperBound == src.endIndex || !isIdentChar(src[range.upperBound])
            if beforeOk && afterOk { return true }
            searchStart = range.upperBound
        }
        return false
    }

    private static let strippedParamQualifiers: Set<String> = [
        "const", "thread", "constant", "device", "threadgroup", "volatile",
    ]

    private static func parseStitchableSignature(_ src: String) -> StitchableSignature? {
        guard let attrRange = findStitchableAttributeRange(in: src, from: src.startIndex) else { return nil }
        guard let openParen = src[attrRange.upperBound...].firstIndex(of: "(") else { return nil }
        let headerTokens = src[attrRange.upperBound..<openParen]
            .split { $0.isWhitespace }
            .map(String.init)
        guard let fnName = headerTokens.last, !fnName.isEmpty else { return nil }

        // Find matching ')'
        var depth = 0
        var closeParen: String.Index?
        var idx = openParen
        while idx < src.endIndex {
            let ch = src[idx]
            if ch == "(" { depth += 1 }
            else if ch == ")" {
                depth -= 1
                if depth == 0 { closeParen = idx; break }
            }
            idx = src.index(after: idx)
        }
        guard let endParen = closeParen else { return nil }

        let paramList = src[src.index(after: openParen)..<endParen]
        let rawParams = paramList.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        guard !rawParams.isEmpty else { return nil }

        // First parameter is `float2 position`; remaining parameters become uniform struct fields.
        var uniformParams: [(String, String)] = []
        for rawParam in rawParams.dropFirst() {
            // Strip any parameter attribute `[[...]]` and leading/trailing reference/pointer tokens.
            var cleaned = rawParam
            while let aOpen = cleaned.range(of: "[["), let aClose = cleaned.range(of: "]]", range: aOpen.upperBound..<cleaned.endIndex) {
                cleaned.removeSubrange(aOpen.lowerBound..<aClose.upperBound)
            }
            let rawTokens = cleaned.split { $0.isWhitespace || $0 == "&" || $0 == "*" }.map(String.init)
            guard let rawName = rawTokens.last, !rawName.isEmpty else { return nil }
            let typeTokens = rawTokens.dropLast().filter { !strippedParamQualifiers.contains($0) }
            guard !typeTokens.isEmpty else { return nil }
            let typeName = typeTokens.joined(separator: " ")
            uniformParams.append((typeName, rawName))
        }
        return StitchableSignature(functionName: fnName, uniformParams: uniformParams)
    }

    // Exact MSL preset sources matching `packages/modules/shader/src/lower/msl.rs`.
    private static let mslMeshGradient = """
    #include <metal_stdlib>
    using namespace metal;

    [[stitchable]] half4 nv_mesh_gradient(
        float2 position,
        float2 iResolution,
        float iTime,
        float4 uColorA,
        float4 uColorB,
        float4 uColorC,
        float4 uColorD,
        float uSpeed
    ) {
        float2 res = max(iResolution, float2(1.0));
        float2 uv = position / res;
        float t = iTime * uSpeed;
        float wx = clamp(uv.x + 0.12 * sin(uv.y * 3.1415926 + t), 0.0, 1.0);
        float wy = clamp(uv.y + 0.12 * cos(uv.x * 3.1415926 - t * 0.8), 0.0, 1.0);
        float sx = wx * wx * (3.0 - 2.0 * wx);
        float sy = wy * wy * (3.0 - 2.0 * wy);
        float3 top = mix(uColorA.rgb, uColorB.rgb, sx);
        float3 bot = mix(uColorC.rgb, uColorD.rgb, sx);
        float3 rgb = clamp(mix(top, bot, sy), 0.0, 1.0);
        return half4(half3(rgb), 1.0h);
    }
    """

    private static let mslAuroraGlow = """
    #include <metal_stdlib>
    using namespace metal;

    [[stitchable]] half4 nv_aurora_glow(
        float2 position,
        float2 iResolution,
        float iTime,
        float4 uPrimary,
        float4 uSecondary,
        float4 uBackground,
        float uIntensity,
        float uSpeed
    ) {
        float2 res = max(iResolution, float2(1.0));
        float2 uv = position / res;
        float t = iTime * uSpeed;
        float wave1 = 0.35 + 0.16 * sin(uv.x * 4.2 + t * 0.9) + 0.08 * cos(uv.x * 7.5 - t * 0.6);
        float wave2 = 0.62 + 0.14 * cos(uv.x * 3.4 - t * 0.7) + 0.07 * sin(uv.x * 6.3 + t * 1.1);
        float d1 = uv.y - wave1;
        float d2 = uv.y - wave2;
        float band1 = exp(-18.0 * d1 * d1);
        float band2 = exp(-14.0 * d2 * d2);
        float inten = clamp(uIntensity, 0.0, 2.0);
        float3 rgb = clamp(uBackground.rgb + (uPrimary.rgb * band1 + uSecondary.rgb * band2) * inten, 0.0, 1.0);
        return half4(half3(rgb), 1.0h);
    }
    """

    private static let mslRippleWave = """
    #include <metal_stdlib>
    using namespace metal;

    [[stitchable]] half4 nv_ripple_wave(
        float2 position,
        float2 iResolution,
        float iTime,
        float4 uColorA,
        float4 uColorB,
        float2 uCenter,
        float uFrequency,
        float uAmplitude,
        float uSpeed
    ) {
        float2 res = max(iResolution, float2(1.0));
        float2 uv = position / res;
        float2 delta = uv - uCenter;
        float dist = sqrt(delta.x * delta.x + delta.y * delta.y);
        float wave = 0.5 + 0.5 * sin(dist * uFrequency - iTime * uSpeed);
        float atten = exp(-dist * 2.5);
        float k = clamp(wave * atten * uAmplitude + (1.0 - atten) * 0.25, 0.0, 1.0);
        float3 rgb = clamp(mix(uColorA.rgb, uColorB.rgb, k), 0.0, 1.0);
        return half4(half3(rgb), 1.0h);
    }
    """

    private static let mslNoiseGrain = """
    #include <metal_stdlib>
    using namespace metal;

    [[stitchable]] half4 nv_noise_grain(
        float2 position,
        float2 iResolution,
        float iTime,
        float4 uTint,
        float4 uBackground,
        float uAmount,
        float uScale
    ) {
        float2 res = max(iResolution, float2(1.0));
        float2 uv = position / res;
        float sc = max(uScale, 1.0);
        float gx = floor(uv.x * sc);
        float gy = floor(uv.y * sc);
        float grain = 0.5 + 0.5 * sin(gx * 12.9898 + gy * 78.233 + iTime * 1.7) * cos(gx * 37.719 - gy * 19.137);
        float k = clamp(grain * clamp(uAmount, 0.0, 1.0), 0.0, 1.0);
        float3 rgb = clamp(mix(uBackground.rgb, uTint.rgb, k), 0.0, 1.0);
        return half4(half3(rgb), 1.0h);
    }
    """

    private static let mslChromaticGlass = """
    #include <metal_stdlib>
    using namespace metal;

    [[stitchable]] half4 nv_chromatic_glass(
        float2 position,
        float2 iResolution,
        float iTime,
        float4 uTint,
        float uDispersion,
        float uIntensity,
        float uSpeed
    ) {
        float2 res = max(iResolution, float2(1.0));
        float2 uv = position / res;
        float t = iTime * uSpeed;
        float phase = (uv.x * 0.7 + uv.y * 0.5) * 6.2831853 + t;
        float disp = uDispersion * 3.1415926;
        float3 irid = float3(
            0.5 + 0.5 * sin(phase),
            0.5 + 0.5 * sin(phase + disp),
            0.5 + 0.5 * sin(phase + disp * 2.0)
        );
        float edge = 1.0 - 4.0 * min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
        float sheen = clamp(edge, 0.0, 1.0) * 0.35 + 0.65 * (0.5 + 0.5 * cos((uv.x - uv.y) * 4.5 - t * 0.6));
        float k = clamp(uIntensity, 0.0, 1.0);
        float3 rgb = clamp(mix(uTint.rgb, irid, k * 0.55) + float3(sheen * k * 0.22), 0.0, 1.0);
        return half4(half3(rgb), 1.0h);
    }
    """
}
