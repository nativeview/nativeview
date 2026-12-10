import Foundation
import NativeViewHost

/// Lowered Metal Shading Language (`MSL 2.3`) preset sources compiled from
/// `packages/modules/shader/shaders/*.wesl` (see `MetalPresetSources.swift`) plus custom MSL
/// (`fragment` and `[[stitchable]]`) pipeline preparation.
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
}
