import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import XCTest

final class ShaderAppleCoreTests: XCTestCase {
    // MARK: - Uniforms Validation & Zero-Copy Lookup

    func testUniformsRoundTripAndLookupAllTypes() throws {
        let entries: [(String, NvShaderUniformValue)] = [
            ("uFloat", .float(1.75)),
            ("uVec2", .vec2(SIMD2<Float>(0.25, 0.75))),
            ("uVec3", .vec3(SIMD3<Float>(1.0, 2.0, 3.0))),
            ("uVec4", .vec4(SIMD4<Float>(0.1, 0.2, 0.3, 0.4))),
            ("uColorA", .color(Rgba(r: 255, g: 128, b: 64, a: 255))),
            ("uCount", .int(-42)),
            ("uNegZeroSanitized", .float(-0.0)),
            ("uNanSanitized", .float(.nan)),
        ]
        let bytes = try XCTUnwrap(NvShaderUniformsView.encode(entries))
        bytes.withUnsafeBytes { raw in
            guard let view = NvShaderUniformsView(bytes: raw) else {
                XCTFail("Expected encoded uniforms to validate")
                return
            }
            XCTAssertEqual(view.count, 8)
            XCTAssertFalse(view.isEmpty)
            XCTAssertEqual(view.lookup(key: Key64.of("uFloat")), .float(1.75))
            XCTAssertEqual(view.lookup(name: "uVec2"), .vec2(SIMD2<Float>(0.25, 0.75)))
            XCTAssertEqual(view.lookup(key: Key64.of("uVec3"), name: "uVec3"), .vec3(SIMD3<Float>(1.0, 2.0, 3.0)))
            XCTAssertEqual(view.lookup(name: "uVec4"), .vec4(SIMD4<Float>(0.1, 0.2, 0.3, 0.4)))
            XCTAssertEqual(view.lookup(key: NvShaderCpuReference.uColorA), .color(Rgba(r: 255, g: 128, b: 64, a: 255)))
            XCTAssertEqual(view.lookup(name: "uCount"), .int(-42))
            XCTAssertEqual(view.lookup(name: "uNegZeroSanitized")?.asFloat?.bitPattern, Float(0.0).bitPattern)
            XCTAssertEqual(view.lookup(name: "uNanSanitized"), .float(0.0))
            XCTAssertNil(view.lookup(key: Key64.of("uMissing")))

            var prevHash: UInt64 = 0
            var seen = 0
            view.forEachEntry { hash, _, _ in
                if seen > 0 { XCTAssertGreaterThanOrEqual(hash, prevHash) }
                prevHash = hash
                seen += 1
            }
            XCTAssertEqual(seen, 8)
        }
    }

    func testUniformsRejectMalformedBuffers() throws {
        func packWords(_ words: [UInt32], recomputeHash: Bool = true) -> [UInt8] {
            var bytes: [UInt8] = []
            bytes.reserveCapacity(words.count * 4)
            for w in words {
                withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) }
            }
            if recomputeHash, bytes.count >= 12 {
                let digest: UInt64 = bytes.withUnsafeBytes { raw in
                    var h = Xxh64Hasher(seed: NvShaderTables.Shader.uniformsResourceKind.value)
                    h.update(UnsafeRawBufferPointer(rebasing: raw[8..<raw.count]))
                    return h.digest()
                }
                let lo = UInt32(truncatingIfNeeded: digest).littleEndian
                let hi = UInt32(truncatingIfNeeded: digest >> 32).littleEndian
                withUnsafeBytes(of: lo) { for i in 0..<4 { bytes[i] = $0[i] } }
                withUnsafeBytes(of: hi) { for i in 0..<4 { bytes[4 + i] = $0[i] } }
            }
            return bytes
        }

        func assertRejected(_ bytes: [UInt8], _ label: String) {
            bytes.withUnsafeBytes { raw in
                XCTAssertNil(NvShaderUniformsView(bytes: raw), "Expected rejection for: \(label)")
            }
        }

        // Empty / truncated / unaligned
        assertRejected([], "empty")
        assertRejected([0, 0, 0, 0], "too short")
        assertRejected([UInt8](repeating: 0, count: 13), "unaligned")

        // Forged content hash
        var forged = try XCTUnwrap(NvShaderUniformsView.encode([("uA", .float(1.0))]))
        forged[0] ^= 0xFF
        assertRejected(forged, "forged content hash")

        // Count > 32
        var tooMany: [(String, NvShaderUniformValue)] = []
        for i in 0..<33 { tooMany.append(("u_\(i)", .float(Float(i)))) }
        XCTAssertNil(NvShaderUniformsView.encode(tooMany))
        assertRejected(packWords([0, 0, 33]), "count > 32")

        // Negative zero (-0.0) and NaN / Inf in float payload
        let hA = Xxh64.constId("uA")
        let nameA: UInt32 = 0x0000_4175 // "uA\0\0"
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(-0.0).bitPattern, 2, nameA]),
            "negative zero"
        )
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float.nan.bitPattern, 2, nameA]),
            "NaN"
        )
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float.infinity.bitPattern, 2, nameA]),
            "Inf"
        )

        // Non-zero string padding bytes
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(1.0).bitPattern, 2, nameA | 0xFF00_0000]),
            "non-zero string padding"
        )

        // Unsorted / descending hashes
        let hB = Xxh64.constId("uB")
        let nameB: UInt32 = 0x0000_4275 // "uB\0\0"
        let (hiHash, hiName, loHash, loName) = hA > hB ? (hA, nameA, hB, nameB) : (hB, nameB, hA, nameA)
        assertRejected(
            packWords([
                0, 0, 2,
                UInt32(truncatingIfNeeded: hiHash), UInt32(truncatingIfNeeded: hiHash >> 32), 1, Float(1.0).bitPattern, 2, hiName,
                UInt32(truncatingIfNeeded: loHash), UInt32(truncatingIfNeeded: loHash >> 32), 1, Float(2.0).bitPattern, 2, loName,
            ]),
            "descending hashes"
        )

        // Duplicate entry
        assertRejected(
            packWords([
                0, 0, 2,
                UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(1.0).bitPattern, 2, nameA,
                UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(2.0).bitPattern, 2, nameA,
            ]),
            "duplicate entry"
        )

        // Invalid uniform names rejected by encoder
        XCTAssertNil(NvShaderUniformsView.encode([("1bad", .float(1.0))]))
        XCTAssertNil(NvShaderUniformsView.encode([("bad-name", .float(1.0))]))
        XCTAssertNil(NvShaderUniformsView.encode([("", .float(1.0))]))
    }

    // MARK: - Source Validation

    func testSourceRoundTripAndValidation() throws {
        let sksl = "half4 main(float2 p) { return half4(1.0); }"
        let glsl = "void main() { fragColor = vec4(1.0); }"
        let wgsl = "/* /* nested */ */ @fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }"
        let msl = "[[stitchable]] half4 my_fx(float2 position) { return half4(1.0h); }"

        let bytes = try XCTUnwrap(NvShaderSourceView.encode(sksl: sksl, glslEs300: glsl, wgsl: wgsl, msl: msl))
        bytes.withUnsafeBytes { raw in
            guard let view = NvShaderSourceView(bytes: raw) else {
                XCTFail("Expected multi-target ShaderSource to validate")
                return
            }
            XCTAssertEqual(view.sksl, sksl)
            XCTAssertEqual(view.glslEs300, glsl)
            XCTAssertEqual(view.wgsl, wgsl)
            XCTAssertEqual(view.msl, msl)
            XCTAssertEqual(view.source(for: .msl), msl)
        }

        // Reject missing entry points, comment-hidden entry points, unbalanced delimiters, NUL bytes, forged hash
        XCTAssertNil(NvShaderSourceView.encode())
        XCTAssertNil(NvShaderSourceView.encode(msl: "// fragment\n/* [[stitchable]] */\nhalf4 helper() { return half4(1.0h); }"))
        XCTAssertNil(NvShaderSourceView.encode(msl: "fragment half4 f() { return half4(1.0h);"))
        XCTAssertNil(NvShaderSourceView.encode(msl: "fragment half4 f() { return half4(1.0h); }\0"))
        XCTAssertNil(NvShaderSourceView.encode(sksl: "half4 main_helper() { return half4(1.0); }"))

        var forged = bytes
        forged[0] ^= 0x01
        forged.withUnsafeBytes { raw in
            XCTAssertNil(NvShaderSourceView(bytes: raw))
        }
    }

    // MARK: - Live Apple Metal GPU vs CpuReference Parity

    func testMetalGpuMatchesCpuReferenceAllFivePresets() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        #if os(macOS)
        XCTAssertTrue(renderer.isMetalAvailable, "Expected live Metal GPU device on macOS")
        #endif
        guard renderer.isMetalAvailable else { return }

        let width = 64
        let height = 48
        let timeS: Float = 1.35

        // Verify all 5 built-in presets with default uniforms AND with custom uniform overrides.
        let customUniformBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uColorA", .color(Rgba(r: 220, g: 45, b: 80))),
            ("uColorB", .color(Rgba(r: 30, g: 190, b: 140))),
            ("uPrimary", .color(Rgba(r: 250, g: 120, b: 40))),
            ("uTint", .color(Rgba(r: 180, g: 210, b: 255))),
            ("uSpeed", .float(1.4)),
            ("uIntensity", .float(0.9)),
            ("uFrequency", .float(14.0)),
            ("uScale", .float(32.0)),
        ]))

        for preset in NvShaderPreset.builtins {
            // 1. Default uniforms
            let gpuDefault = try XCTUnwrap(
                renderer.renderRgbaBytes(preset: preset, width: width, height: height, timeS: timeS),
                "GPU render failed for \(preset)"
            )
            var cpuDefault = Data(count: width * height * 4)
            XCTAssertTrue(cpuDefault.withUnsafeMutableBytes {
                NvShaderCpuReference.renderPresetRgbaBuffer(preset: preset, width: width, height: height, timeS: timeS, into: $0)
            })
            assertBuffersMatch(gpuDefault, cpuDefault, maxDiff: 3, label: "\(preset) (defaults)")

            // 2. Custom uniforms
            try customUniformBytes.withUnsafeBytes { raw in
                let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
                let gpuCustom = try XCTUnwrap(
                    renderer.renderRgbaBytes(preset: preset, uniforms: view, width: width, height: height, timeS: timeS),
                    "GPU custom uniform render failed for \(preset)"
                )
                var cpuCustom = Data(count: width * height * 4)
                XCTAssertTrue(cpuCustom.withUnsafeMutableBytes {
                    NvShaderCpuReference.renderPresetRgbaBuffer(
                        preset: preset, width: width, height: height, timeS: timeS, uniforms: view, into: $0
                    )
                })
                assertBuffersMatch(gpuCustom, cpuCustom, maxDiff: 3, label: "\(preset) (custom uniforms)")
            }
        }

        let stats = renderer.stats
        XCTAssertEqual(stats.gpuRenders, 10)
        XCTAssertEqual(stats.cpuFallbackRenders, 0)
        XCTAssertEqual(stats.compileAttempts, 5, "Each built-in preset must compile once and hit cache on second render")
        XCTAssertEqual(stats.pipelineHits, 5)
    }

    func testMetalCustomFragmentAndStitchableShaders() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        guard renderer.isMetalAvailable else { return }

        // 1. Direct custom `fragment` MSL shader with reflected `Uniforms` buffer
        let directMsl = """
        #include <metal_stdlib>
        using namespace metal;

        struct CustomUniforms {
            float2 iResolution;
            float iTime;
            float uGain;
            float4 uTint;
        };

        fragment float4 nv_custom_frag(
            float4 pos [[position]],
            constant CustomUniforms& u [[buffer(0)]]
        ) {
            float2 uv = pos.xy / max(u.iResolution, float2(1.0));
            float r = clamp(u.uTint.r * u.uGain, 0.0, 1.0);
            float g = clamp(uv.x, 0.0, 1.0);
            float b = clamp(u.iTime * 0.5, 0.0, 1.0);
            return float4(r, g, b, 1.0);
        }
        """

        let uniformBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uGain", .float(0.5)),
            ("uTint", .color(Rgba(r: 200, g: 0, b: 0))),
        ]))

        try uniformBytes.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: directMsl,
                uniforms: view,
                width: 32,
                height: 16,
                timeS: 1.0
            ))
            // Sample pixel (x = 16, y = 8): u = 16.5/32 ≈ 0.5156 -> g ≈ 131, r ≈ 100, b ≈ 128, a = 255
            let off = (8 * 32 + 16) * 4
            XCTAssertLessThanOrEqual(abs(Int(img[off]) - 100), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 1]) - 131), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 2]) - 128), 2)
            XCTAssertEqual(img[off + 3], 255)
        }

        // 2. Custom `[[stitchable]]` MSL shader
        let stitchableMsl = """
        #include <metal_stdlib>
        using namespace metal;

        [[stitchable]] half4 user_stripes(
            float2 position,
            float2 iResolution,
            float4 uColorA
        ) {
            float2 uv = position / max(iResolution, float2(1.0));
            return half4(half(uColorA.r), half(uv.y), 0.25h, 1.0h);
        }
        """

        let u2 = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uColorA", .color(Rgba(r: 255, g: 0, b: 0))),
        ]))
        try u2.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: stitchableMsl,
                uniforms: view,
                width: 16,
                height: 16,
                timeS: 0
            ))
            // Pixel (8, 8): v = 8.5/16 = 0.53125 -> g ≈ 135, r = 255, b ≈ 64
            let off = (8 * 16 + 8) * 4
            XCTAssertLessThanOrEqual(abs(Int(img[off]) - 255), 1)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 1]) - 135), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 2]) - 64), 2)
            XCTAssertEqual(img[off + 3], 255)
        }
    }

    func testMetalNegativeCachingAndTrimMemory() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        guard renderer.isMetalAvailable else { return }

        // Broken MSL (has `fragment` entry point so ShaderSource accepts it, but fails Metal compiler)
        let brokenMsl = """
        #include <metal_stdlib>
        using namespace metal;
        fragment half4 broken_frag(float4 pos [[position]]) {
            return half4(totally_undefined_symbol, 1.0h);
        }
        """

        XCTAssertNil(renderer.renderRgbaBytes(preset: .custom, customMsl: brokenMsl, width: 16, height: 16, timeS: 0))
        let s1 = renderer.stats
        XCTAssertEqual(s1.compileAttempts, 1)
        XCTAssertEqual(s1.negativeHits, 0)
        XCTAssertEqual(s1.cachedPipelines, 1)

        // Repeated calls MUST hit negative cache with ZERO additional compile attempts!
        XCTAssertNil(renderer.renderRgbaBytes(preset: .custom, customMsl: brokenMsl, width: 16, height: 16, timeS: 0))
        XCTAssertNil(renderer.renderRgbaBytes(preset: .custom, customMsl: brokenMsl, width: 16, height: 16, timeS: 0))
        let s2 = renderer.stats
        XCTAssertEqual(s2.compileAttempts, 1)
        XCTAssertEqual(s2.negativeHits, 2)

        // Populate 4 built-in presets + pooled texture
        for preset in [NvShaderPreset.meshGradient, .auroraGlow, .rippleWave, .noiseGrain] {
            XCTAssertNotNil(renderer.renderRgbaBytes(preset: preset, width: 32, height: 24, timeS: 0.5))
        }
        let beforeTrim = renderer.stats
        XCTAssertEqual(beforeTrim.cachedPipelines, 5)
        XCTAssertGreaterThan(beforeTrim.pooledTextures, 0)

        // Moderate memory pressure releases textures and halves cached pipelines
        renderer.trimMemory(NV_MEMORY_PRESSURE_MODERATE)
        let afterMod = renderer.stats
        XCTAssertEqual(afterMod.pooledTextures, 0)
        XCTAssertEqual(afterMod.cachedPipelines, 2)

        // Critical / background memory pressure clears all pipelines and textures
        renderer.trimMemory(NV_MEMORY_PRESSURE_CRITICAL)
        let afterCrit = renderer.stats
        XCTAssertEqual(afterCrit.pooledTextures, 0)
        XCTAssertEqual(afterCrit.cachedPipelines, 0)
    }

    func testCpuFallbackRendererAllPresetsAndCustomFallback() throws {
        let cpuRenderer = NvShaderMetalRenderer(forceCpuFallback: true)
        XCTAssertFalse(cpuRenderer.isMetalAvailable)

        for preset in NvShaderPreset.builtins {
            let img = try XCTUnwrap(cpuRenderer.renderCGImage(preset: preset, width: 24, height: 16, timeS: 0.5))
            XCTAssertEqual(img.width, 24)
            XCTAssertEqual(img.height, 16)
        }

        // Custom preset on CPU fallback renders deterministic dark slate (15, 23, 42, 255)
        let customBytes = try XCTUnwrap(cpuRenderer.renderRgbaBytes(preset: .custom, width: 8, height: 8, timeS: 0))
        XCTAssertEqual(customBytes[0], 15)
        XCTAssertEqual(customBytes[1], 23)
        XCTAssertEqual(customBytes[2], 42)
        XCTAssertEqual(customBytes[3], 255)
        XCTAssertEqual(cpuRenderer.stats.gpuRenders, 0)
        XCTAssertEqual(cpuRenderer.stats.cpuFallbackRenders, 6)
    }

    private func assertBuffersMatch(_ lhs: Data, _ rhs: Data, maxDiff: Int, label: String) {
        XCTAssertEqual(lhs.count, rhs.count, "\(label): byte length mismatch")
        var worst = 0
        var worstIdx = 0
        for i in 0..<min(lhs.count, rhs.count) {
            let diff = abs(Int(lhs[i]) - Int(rhs[i]))
            if diff > worst {
                worst = diff
                worstIdx = i
            }
        }
        XCTAssertLessThanOrEqual(
            worst,
            maxDiff,
            "\(label): max channel diff \(worst) > \(maxDiff) at byte \(worstIdx) (gpu=\(lhs[worstIdx]), cpu=\(rhs[worstIdx]))"
        )
    }
}
