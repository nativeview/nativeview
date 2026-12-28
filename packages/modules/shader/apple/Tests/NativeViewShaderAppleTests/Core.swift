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

        // Corrupt high-bit wire words (watchOS 32-bit `Int(UInt32)` trap regression)
        assertRejected(packWords([0, 0, 0xFFFF_FFFF]), "count 0xFFFF_FFFF")
        assertRejected(packWords([0, 0, 0x8000_0000]), "count 0x8000_0000")
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(1.0).bitPattern, 0x8000_0000]),
            "nameLen 0x8000_0000"
        )
        assertRejected(
            packWords([0, 0, 1, UInt32(truncatingIfNeeded: hA), UInt32(truncatingIfNeeded: hA >> 32), 1, Float(1.0).bitPattern, 0xFFFF_FFFF]),
            "nameLen 0xFFFF_FFFF"
        )

        // Invalid uniform names rejected by encoder
        XCTAssertNil(NvShaderUniformsView.encode([("1bad", .float(1.0))]))
        XCTAssertNil(NvShaderUniformsView.encode([("bad-name", .float(1.0))]))
        XCTAssertNil(NvShaderUniformsView.encode([("", .float(1.0))]))
    }

    // MARK: - Canonical Rust Wire & Pixel Parity Vectors

    func testCanonicalRustWireAndPixelParityVectors() throws {
        // Exact wire words emitted by Rust `nativeview_shader::ShaderUniforms::write_words`
        // (same ground-truth vector as `cxx/tests/core.cpp`).
        let rustUniformWords: [UInt32] = [
            0xA8B7_1634, 0xD47E_2648, 0x0000_000F, 0x40C8_4890, 0x03B9_5588, 0x0000_0001, 0x3F00_0000, 0x0000_0007,
            0x6F6D_4175, 0x0074_6E75, 0x7750_D1A7, 0x061F_2D55, 0x0000_0004, 0x3DCC_CCCD, 0x3E4C_CCCD, 0x3E99_999A,
            0x3ECC_CCCD, 0x0000_0006, 0x7478_4575, 0x0000_6172, 0x7D62_685B, 0x0A83_76AE, 0x0000_0001, 0x3ECC_CCCD,
            0x0000_000B, 0x7369_4475, 0x7372_6570, 0x006E_6F69, 0xD367_46F1, 0x1218_9A17, 0x0000_0001, 0x3F4C_CCCD,
            0x0000_000A, 0x706D_4175, 0x7574_696C, 0x0000_6564, 0x233F_2FBB, 0x22B3_9B66, 0x0000_0005, 0xFF28_B4F0,
            0x0000_0008, 0x6972_5075, 0x7972_616D, 0xDAFA_7639, 0x2E02_3288, 0x0000_0001, 0x3FE0_0000, 0x0000_0006,
            0x6570_5375, 0x0000_6465, 0x4023_3F16, 0x91DF_2F5A, 0x0000_0006, 0xFFFF_FFF9, 0x0000_0005, 0x646F_4D75,
            0x0000_0065, 0xF189_C601, 0xA872_ADA9, 0x0000_0005, 0xFFFF_C8B4, 0x0000_0005, 0x6E69_5475, 0x0000_0074,
            0x95BB_ECC0, 0xC2A6_ECC8, 0x0000_0003, 0x3E80_0000, 0x3F00_0000, 0x3F40_0000, 0x0000_0004, 0x7269_4475,
            0x894F_8B6F, 0xC4C1_D9F5, 0x0000_0002, 0x3E99_999A, 0x3F33_3333, 0x0000_0007, 0x6E65_4375, 0x0072_6574,
            0x78A9_04F1, 0xE0AB_AF76, 0x0000_0001, 0x4140_0000, 0x0000_000A, 0x6572_4675, 0x6E65_7571, 0x0000_7963,
            0x3FA2_FB8D, 0xE1D3_390C, 0x0000_0005, 0xFF20_40FF, 0x0000_0007, 0x6C6F_4375, 0x0041_726F, 0x5CD2_00FB,
            0xE244_D281, 0x0000_0005, 0xFF80_DC10, 0x0000_0007, 0x6C6F_4375, 0x0042_726F, 0x03AE_4AD6, 0xE478_BEC7,
            0x0000_0001, 0x3FA0_0000, 0x0000_000A, 0x746E_4975, 0x6973_6E65, 0x0000_7974, 0xD92B_C90A, 0xE753_B061,
            0x0000_0001, 0x4200_0000, 0x0000_0006, 0x6163_5375, 0x0000_656C,
        ]
        // Exact 6-target wire words emitted by Rust `nativeview_shader::ShaderSource::write_words`.
        let rustSourceWords: [UInt32] = [
            0xEC3A_0C3A, 0xCA10_76BE, 0x0000_003F, 0x0000_0007, 0x0723_0203, 0x0001_0300, 0x0008_0001, 0x0000_0007,
            0x0000_0000, 0x0002_0011, 0x0000_0001, 0x0000_002B, 0x0000_001E, 0x0000_004B, 0x0000_0038, 0x0000_005B,
            0x666C_6168, 0x616D_2034, 0x6628_6E69, 0x7461_6F6C, 0x2970_2032, 0x7220_7B20, 0x7275_7465, 0x6168_206E,
            0x2834_666C, 0x2930_2E31, 0x237D_203B, 0x7372_6576, 0x206E_6F69, 0x2030_3033, 0x760A_7365, 0x2064_696F,
            0x6E69_616D, 0x7B20_2928, 0x7266_407D, 0x656D_6761, 0x6620_746E, 0x7366_206E, 0x6961_6D5F, 0x2029_286E,
            0x4020_3E2D, 0x6163_6F6C, 0x6E6F_6974, 0x2029_3028, 0x3463_6576, 0x3233_663C, 0x207B_203E, 0x7574_6572,
            0x7620_6E72, 0x3C34_6365, 0x3E32_3366, 0x302E_3128, 0x7D20_3B29, 0x7473_5B5B, 0x6863_7469, 0x656C_6261,
            0x6820_5D5D, 0x3466_6C61, 0x6628_6620, 0x7461_6F6C, 0x2970_2032, 0x7220_7B20, 0x7275_7465, 0x6168_206E,
            0x2834_666C, 0x6830_2E31, 0x7D20_3B29, 0x616F_6C66, 0x6620_3474, 0x616D_5F73, 0x6628_6E69, 0x7461_6F6C,
            0x6F70_2034, 0x203A_2073, 0x505F_5653, 0x7469_736F, 0x296E_6F69, 0x5320_3A20, 0x6154_5F56, 0x7465_6772,
            0x7220_7B20, 0x7275_7465, 0x6C66_206E, 0x3474_616F, 0x302E_3128, 0x2E30_202C, 0x3020_2C30, 0x202C_302E,
            0x2930_2E31, 0x007D_203B,
        ]

        func wordsToBytes(_ words: [UInt32]) -> [UInt8] {
            var out: [UInt8] = []
            out.reserveCapacity(words.count * 4)
            for w in words {
                withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) }
            }
            return out
        }

        let uBytes = wordsToBytes(rustUniformWords)
        let sBytes = wordsToBytes(rustSourceWords)

        sBytes.withUnsafeBytes { raw in
            guard let sv = NvShaderSourceView(bytes: raw) else {
                XCTFail("Expected Rust ShaderSource vector to decode")
                return
            }
            XCTAssertEqual(sv.contentHash, 0xCA10_76BE_EC3A_0C3A)
            XCTAssertEqual(sv.sksl, "half4 main(float2 p) { return half4(1.0); }")
            XCTAssertEqual(sv.glslEs300, "#version 300 es\nvoid main() {}")
            XCTAssertEqual(sv.wgsl, "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
            XCTAssertEqual(sv.msl, "[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
            XCTAssertEqual(sv.hlsl, "float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }")
            XCTAssertEqual(sv.spirvWords, [0x0723_0203, 0x0001_0300, 0x0008_0001, 0x0000_0007, 0x0000_0000, 0x0002_0011, 0x0000_0001])
            XCTAssertEqual(sv.spirvWordCount, 7)
            XCTAssertTrue(sv.has(.hlsl))
            XCTAssertTrue(sv.has(.spirv))
            XCTAssertNil(sv.source(for: .spirv))
        }

        // Verify Swift `encode` produces the EXACT same 90-word payload & contentHash as Rust!
        let swiftEncoded = try XCTUnwrap(NvShaderSourceView.encode(
            sksl: "half4 main(float2 p) { return half4(1.0); }",
            glslEs300: "#version 300 es\nvoid main() {}",
            wgsl: "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }",
            msl: "[[stitchable]] half4 f(float2 p) { return half4(1.0h); }",
            hlsl: "float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }",
            spirv: [0x0723_0203, 0x0001_0300, 0x0008_0001, 0x0000_0007, 0x0000_0000, 0x0002_0011, 0x0000_0001]
        ))
        XCTAssertEqual(swiftEncoded, sBytes)

        // Exact pixel samples emitted by Rust `nativeview_shader::eval_preset_rgba(..., None)`.
        let defaultSamples: [(NvShaderPreset, Float, Float, Float, (UInt8, UInt8, UInt8, UInt8))] = [
            (.custom, 0.15, 0.25, 0.4, (15, 23, 42, 255)),
            (.custom, 0.85, 0.75, 1.25, (15, 23, 42, 255)),
            (.custom, 0.5, 0.5, 0.0, (15, 23, 42, 255)),
            (.meshGradient, 0.15, 0.25, 0.4, (52, 110, 230, 255)),
            (.meshGradient, 0.85, 0.75, 1.25, (196, 79, 174, 255)),
            (.meshGradient, 0.5, 0.5, 0.0, (130, 87, 208, 255)),
            (.auroraGlow, 0.15, 0.25, 0.4, (17, 56, 77, 255)),
            (.auroraGlow, 0.85, 0.75, 1.25, (109, 66, 177, 255)),
            (.auroraGlow, 0.5, 0.5, 0.0, (159, 237, 255, 255)),
            (.rippleWave, 0.15, 0.25, 0.4, (28, 77, 109, 255)),
            (.rippleWave, 0.85, 0.75, 1.25, (22, 50, 76, 255)),
            (.rippleWave, 0.5, 0.5, 0.0, (28, 77, 109, 255)),
            (.noiseGrain, 0.15, 0.25, 0.4, (56, 57, 65, 255)),
            (.noiseGrain, 0.85, 0.75, 1.25, (32, 32, 40, 255)),
            (.noiseGrain, 0.5, 0.5, 0.0, (63, 64, 72, 255)),
            (.chromaticGlass, 0.15, 0.25, 0.4, (151, 133, 103, 255)),
            (.chromaticGlass, 0.85, 0.75, 1.25, (149, 160, 146, 255)),
            (.chromaticGlass, 0.5, 0.5, 0.0, (67, 52, 72, 255)),
        ]
        for (preset, u, v, t, exp) in defaultSamples {
            let got = NvShaderCpuReference.evalPresetRgba(preset: preset, u: u, v: v, timeS: t)
            XCTAssertEqual(got.0, exp.0, "\(preset) R")
            XCTAssertEqual(got.1, exp.1, "\(preset) G")
            XCTAssertEqual(got.2, exp.2, "\(preset) B")
            XCTAssertEqual(got.3, exp.3, "\(preset) A")
        }

        uBytes.withUnsafeBytes { raw in
            guard let uv = NvShaderUniformsView(bytes: raw) else {
                XCTFail("Expected Rust ShaderUniforms vector to decode")
                return
            }
            XCTAssertEqual(uv.contentHash, 0xD47E_2648_A8B7_1634)
            XCTAssertEqual(uv.count, 15)
            XCTAssertEqual(uv.lookup(name: "uSpeed"), .float(1.75))
            XCTAssertEqual(uv.lookup(name: "uMode"), .int(-7))
            XCTAssertEqual(uv.lookup(key: NvShaderCpuReference.uColorA), .color(Rgba(r: 255, g: 64, b: 32)))

            let customSamples: [(NvShaderPreset, Float, Float, Float, (UInt8, UInt8, UInt8, UInt8))] = [
                (.custom, 0.35, 0.62, 0.75, (15, 23, 42, 255)),
                (.meshGradient, 0.35, 0.62, 0.75, (92, 135, 186, 255)),
                (.auroraGlow, 0.35, 0.62, 0.75, (255, 202, 255, 255)),
                (.rippleWave, 0.35, 0.62, 0.75, (180, 113, 62, 255)),
                (.noiseGrain, 0.35, 0.62, 0.75, (61, 66, 85, 255)),
                (.chromaticGlass, 0.35, 0.62, 0.75, (92, 155, 255, 255)),
            ]
            for (preset, u, v, t, exp) in customSamples {
                let got = NvShaderCpuReference.evalPresetRgba(preset: preset, u: u, v: v, timeS: t, uniforms: uv)
                XCTAssertEqual(got.0, exp.0, "custom \(preset) R")
                XCTAssertEqual(got.1, exp.1, "custom \(preset) G")
                XCTAssertEqual(got.2, exp.2, "custom \(preset) B")
                XCTAssertEqual(got.3, exp.3, "custom \(preset) A")
            }
        }
    }

    // MARK: - Source Validation

    func testSourceRoundTripAndValidation() throws {
        let sksl = "half4 main(float2 p) { return half4(1.0); }"
        let glsl = "void main() { fragColor = vec4(1.0); }"
        let wgsl = "/* /* nested */ */ @fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }"
        let msl = "[[stitchable]] half4 my_fx(float2 position) { return half4(1.0h); }"
        let hlsl = "float4 main(float4 pos : SV_Position) : SV_Target { return float4(1.0); }"
        let spirv: [UInt32] = [NvShaderSourceView.spirvMagic, 0x0001_0300, 0, 5, 0]

        let bytes = try XCTUnwrap(NvShaderSourceView.encode(
            sksl: sksl, glslEs300: glsl, wgsl: wgsl, msl: msl, hlsl: hlsl, spirv: spirv
        ))
        bytes.withUnsafeBytes { raw in
            guard let view = NvShaderSourceView(bytes: raw) else {
                XCTFail("Expected multi-target ShaderSource to validate")
                return
            }
            XCTAssertEqual(view.sksl, sksl)
            XCTAssertEqual(view.glslEs300, glsl)
            XCTAssertEqual(view.wgsl, wgsl)
            XCTAssertEqual(view.msl, msl)
            XCTAssertEqual(view.hlsl, hlsl)
            XCTAssertEqual(view.spirvWords, spirv)
            XCTAssertEqual(view.spirvBytes?.count, spirv.count * 4)
            XCTAssertEqual(view.source(for: .msl), msl)
            XCTAssertEqual(view.source(for: .hlsl), hlsl)
            XCTAssertNil(view.source(for: .spirv))
            XCTAssertTrue(view.has(.hlsl))
            XCTAssertTrue(view.has(.spirv))
        }

        // SPIR-V-only bundle roundtrips cleanly.
        let spvOnly = try XCTUnwrap(NvShaderSourceView.encode(spirv: spirv))
        spvOnly.withUnsafeBytes { raw in
            guard let view = NvShaderSourceView(bytes: raw) else {
                XCTFail("Expected SPIR-V-only ShaderSource to validate")
                return
            }
            XCTAssertTrue(view.has(.spirv))
            XCTAssertFalse(view.has(.sksl))
            XCTAssertEqual(view.spirvWords, spirv)
            XCTAssertNil(view.sksl)
        }

        // Reject missing entry points, comment-hidden entry points, unbalanced delimiters, NUL bytes, bad SPIR-V, forged hash
        XCTAssertNil(NvShaderSourceView.encode())
        XCTAssertNil(NvShaderSourceView.encode(msl: "// fragment\n/* [[stitchable]] */\nhalf4 helper() { return half4(1.0h); }"))
        XCTAssertNil(NvShaderSourceView.encode(msl: "fragment half4 f() { return half4(1.0h);"))
        XCTAssertNil(NvShaderSourceView.encode(msl: "fragment half4 f() { return half4(1.0h); }\0"))
        XCTAssertNil(NvShaderSourceView.encode(sksl: "half4 main_helper() { return half4(1.0); }"))
        XCTAssertNil(NvShaderSourceView.encode(hlsl: "// main()\n/* fs_main */\nfloat4 fs_main_helper() { return 1; }"))
        XCTAssertNil(NvShaderSourceView.encode(hlsl: "float4 main() { return 1;"))
        XCTAssertNil(NvShaderSourceView.encode(spirv: []))
        XCTAssertNil(NvShaderSourceView.encode(spirv: [NvShaderSourceView.spirvMagic, 0, 0, 1]))
        XCTAssertNil(NvShaderSourceView.encode(spirv: [0xDEAD_BEEF, 0, 0, 1, 0]))
        XCTAssertNil(NvShaderSourceView.encode(spirv: [NvShaderSourceView.spirvMagic, 0, 0, 0, 0]))
        XCTAssertNil(NvShaderSourceView.encode(spirv: [NvShaderSourceView.spirvMagic, 0, 0, 1, 1]))
        XCTAssertFalse("void main() {}".utf8.withContiguousStorageIfAvailable { buf in
            NvShaderSourceView.validateShaderBytes(UnsafeRawBufferPointer(buf), language: .spirv)
        } ?? true)

        var forged = bytes
        forged[0] ^= 0x01
        forged.withUnsafeBytes { raw in
            XCTAssertNil(NvShaderSourceView(bytes: raw))
        }

        // Corrupt high-bit length and spirv_word_count words (watchOS 32-bit Int trap regression)
        for badLen in [UInt32(0x8000_0000), UInt32(0xFFFF_FFFF)] {
            var badBytes: [UInt8] = []
            for w: UInt32 in [0, 0, NvShaderSourceView.bitMsl, 0, 0, 0, 0, badLen, 0] {
                withUnsafeBytes(of: w.littleEndian) { badBytes.append(contentsOf: $0) }
            }
            badBytes.withUnsafeBytes { raw in
                XCTAssertNil(NvShaderSourceView(bytes: raw))
            }

            var badSpvWc: [UInt8] = []
            for w: UInt32 in [0, 0, NvShaderSourceView.bitSpirv, badLen, 0, 0, 0, 0, 0] {
                withUnsafeBytes(of: w.littleEndian) { badSpvWc.append(contentsOf: $0) }
            }
            badSpvWc.withUnsafeBytes { raw in
                XCTAssertNil(NvShaderSourceView(bytes: raw))
            }
        }

        // Rehashed on-wire malformed SPIR-V payloads must still be rejected.
        func rehashWire(_ words: [UInt32]) -> [UInt8] {
            var raw: [UInt8] = []
            raw.reserveCapacity(words.count * 4)
            for w in words {
                withUnsafeBytes(of: w.littleEndian) { raw.append(contentsOf: $0) }
            }
            let digest = raw.withUnsafeBytes { buf -> UInt64 in
                var hasher = Xxh64Hasher(seed: NvShaderTables.Shader.sourceResourceKind.value)
                hasher.update(UnsafeRawBufferPointer(rebasing: buf[8..<buf.count]))
                return hasher.digest()
            }
            let lo = UInt32(truncatingIfNeeded: digest).littleEndian
            let hi = UInt32(truncatingIfNeeded: digest >> 32).littleEndian
            withUnsafeBytes(of: lo) { raw.replaceSubrange(0..<4, with: $0) }
            withUnsafeBytes(of: hi) { raw.replaceSubrange(4..<8, with: $0) }
            return raw
        }

        // BIT_SPIRV unset but spirvWordCount != 0
        let straySpvWords: [UInt32] = [0, 0, NvShaderSourceView.bitSksl, 5,
            NvShaderSourceView.spirvMagic, 0x0001_0300, 0, 1, 0, 0, 0, 0, 0, 0]
        rehashWire(straySpvWords).withUnsafeBytes { XCTAssertNil(NvShaderSourceView(bytes: $0)) }

        // Corrupted on-wire SPIR-V header words (bad magic, bound == 0, schema != 0)
        for badHdr: [UInt32] in [
            [0xDEAD_BEEF, 0x0001_0300, 0, 1, 0],
            [NvShaderSourceView.spirvMagic, 0x0001_0300, 0, 0, 0],
            [NvShaderSourceView.spirvMagic, 0x0001_0300, 0, 1, 1],
        ] {
            var w: [UInt32] = [0, 0, NvShaderSourceView.bitSpirv, 5]
            w.append(contentsOf: badHdr)
            w.append(contentsOf: [0, 0, 0, 0, 0])
            rehashWire(w).withUnsafeBytes { XCTAssertNil(NvShaderSourceView(bytes: $0)) }
        }

        // Oversize (> maxSpirvWords) on-wire SPIR-V payload
        let overWords = (NvShaderSourceView.maxSpirvBytes >> 2) + 1
        var overWire = [UInt32](repeating: 0, count: 4 + overWords + 5)
        overWire[2] = NvShaderSourceView.bitSpirv
        overWire[3] = UInt32(overWords)
        overWire[4] = NvShaderSourceView.spirvMagic
        overWire[7] = 1
        rehashWire(overWire).withUnsafeBytes { XCTAssertNil(NvShaderSourceView(bytes: $0)) }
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

        // 3. Packed unaligned struct (`uchar` + `packed_float2` + `half4`) — P0 #6 + P1 #12 regression
        let packedMsl = """
        #include <metal_stdlib>
        using namespace metal;
        struct PackedU {
            uchar uPad;
            packed_float2 uPair;
            half4 uHalfTint;
        };
        fragment half4 packed_frag(float4 pos [[position]], constant PackedU& u [[buffer(0)]]) {
            return half4(half(u.uPair.x), half(u.uPair.y), u.uHalfTint.b, 1.0h);
        }
        """
        let uPacked = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uPair", .vec2(SIMD2<Float>(0.8, 0.4))),
            ("uHalfTint", .color(Rgba(r: 0, g: 0, b: 200))),
        ]))
        try uPacked.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: packedMsl,
                uniforms: view,
                width: 8,
                height: 8,
                timeS: 0
            ))
            XCTAssertLessThanOrEqual(abs(Int(img[0]) - 204), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[1]) - 102), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[2]) - 200), 2)
            XCTAssertEqual(img[3], 255)
        }

        // 4. Direct `constant` scalar/vector bindings across multiple buffer slots — P1 #12 regression
        let multiBufMsl = """
        #include <metal_stdlib>
        using namespace metal;
        fragment float4 multi_buf_frag(
            float4 pos [[position]],
            constant float& uGain [[buffer(0)]],
            constant float4& uTint [[buffer(1)]]
        ) {
            return float4(uTint.r * uGain, uTint.g, uTint.b, 1.0);
        }
        """
        let uMulti = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uGain", .float(0.5)),
            ("uTint", .color(Rgba(r: 200, g: 120, b: 60))),
        ]))
        try uMulti.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: multiBufMsl,
                uniforms: view,
                width: 8,
                height: 8,
                timeS: 0
            ))
            XCTAssertLessThanOrEqual(abs(Int(img[0]) - 100), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[1]) - 120), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[2]) - 60), 2)
            XCTAssertEqual(img[3], 255)
        }

        // 5. `[[stitchable]]` WITHOUT `using namespace metal;`, with `const thread` qualifier and
        // an earlier helper symbol named `stitchable` — P1 #11 regression
        let noUsingMsl = """
        #include <metal_stdlib>
        static float helper_fn(float stitchable) { return stitchable * 0.5f; }
        [[ stitchable ]] metal::half4 qualified_fx(
            metal::float2 position,
            const thread metal::float4 uTint
        ) {
            return metal::half4(half(helper_fn(uTint.r)), half(uTint.g), half(uTint.b), 1.0h);
        }
        """
        try uMulti.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: noUsingMsl,
                uniforms: view,
                width: 8,
                height: 8,
                timeS: 0
            ))
            XCTAssertLessThanOrEqual(abs(Int(img[0]) - 100), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[1]) - 120), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[2]) - 60), 2)
            XCTAssertEqual(img[3], 255)
        }

        // 6. Unsupported fragment texture binding is rejected cleanly (never draws with unbound resource)
        let unboundTexMsl = """
        #include <metal_stdlib>
        using namespace metal;
        fragment half4 bad_tex_frag(float4 pos [[position]], texture2d<half> tex [[texture(0)]]) {
            return tex.read(uint2(0, 0));
        }
        """
        XCTAssertNil(renderer.renderRgbaBytes(preset: .custom, customMsl: unboundTexMsl, width: 8, height: 8, timeS: 0))

        // 7. Premultiplied RGBA clamping: RGB channels exceeding alpha are clamped to `<= alpha`
        // before wrapping into `CGImageAlphaInfo.premultipliedLast` (matching Metal.mm / uniform_packer.hpp).
        let unpremulMsl = """
        #include <metal_stdlib>
        using namespace metal;
        fragment float4 unpremul_frag(float4 pos [[position]]) {
            if (pos.x < 4.0) {
                return float4(1.0, 0.25, 0.8, 0.5);
            }
            return float4(1.0, 0.9, 0.7, 0.0);
        }
        """
        let clamped = try XCTUnwrap(renderer.renderRgbaBytes(
            preset: .custom,
            customMsl: unpremulMsl,
            width: 8,
            height: 2,
            timeS: 0
        ))
        // Left pixel (x=1, y=0): a ≈ 128 -> r clamped to a, g ≈ 64 (<= a), b clamped to a.
        let leftOff = 1 * 4
        let leftA = clamped[leftOff + 3]
        XCTAssertLessThanOrEqual(abs(Int(leftA) - 128), 1)
        XCTAssertEqual(clamped[leftOff], leftA)
        XCTAssertLessThanOrEqual(abs(Int(clamped[leftOff + 1]) - 64), 2)
        XCTAssertEqual(clamped[leftOff + 2], leftA)
        // Right pixel (x=6, y=0): a == 0 -> r, g, b all clamped to 0.
        let rightOff = 6 * 4
        XCTAssertEqual(clamped[rightOff], 0)
        XCTAssertEqual(clamped[rightOff + 1], 0)
        XCTAssertEqual(clamped[rightOff + 2], 0)
        XCTAssertEqual(clamped[rightOff + 3], 0)
    }

    func testMetalNagaEmittedMslWithPaddingReflectsAndRenders() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        #if os(macOS)
        XCTAssertTrue(renderer.isMetalAvailable, "Expected live Metal GPU device on macOS")
        #endif
        guard renderer.isMetalAvailable else { return }

        // Exact MSL emitted by `nativeview-shader-compiler` (naga 31.0.1 MSL 2.3 backend) for a
        // WGSL fragment shader whose std140 Uniforms struct requires both interior (`char _pad2[4]`)
        // and tail (`char _pad4[12]`) alignment padding.
        let nagaMsl = """
        // language: metal2.3
        #include <metal_stdlib>
        #include <simd/simd.h>

        using metal::uint;

        struct Uniforms {
            metal::float2 iResolution;
            float iTime;
            char _pad2[4];
            metal::float4 uTint;
            float uGain;
            char _pad4[12];
        };

        struct fs_mainInput {
        };
        struct fs_mainOutput {
            metal::float4 member [[color(0)]];
        };
        fragment fs_mainOutput fs_main(
          metal::float4 pos [[position]]
        , constant Uniforms& u [[buffer(0)]]
        ) {
            metal::float2 _e4 = u.iResolution;
            metal::float2 uv = pos.xy / metal::max(_e4, metal::float2(1.0));
            float _e12 = u.uTint.x;
            float _e15 = u.uGain;
            float r = metal::clamp(_e12 * _e15, 0.0, 1.0);
            float g = metal::clamp(uv.x, 0.0, 1.0);
            float _e26 = u.iTime;
            float b = metal::clamp(_e26 * 0.5, 0.0, 1.0);
            return fs_mainOutput { metal::float4(r, g, b, 1.0) };
        }
        """

        let uniformBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uTint", .color(Rgba(r: 200, g: 0, b: 0))),
            ("uGain", .float(0.5)),
        ]))

        try uniformBytes.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: nagaMsl,
                uniforms: view,
                width: 32,
                height: 16,
                timeS: 1.0
            ))
            // Pixel (16, 8): u = 16.5/32 ≈ 0.5156 -> g ≈ 131; r = 200*0.5 = 100; b = 0.5*255 ≈ 128
            let off = (8 * 32 + 16) * 4
            XCTAssertLessThanOrEqual(abs(Int(img[off]) - 100), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 1]) - 131), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[off + 2]) - 128), 2)
            XCTAssertEqual(img[off + 3], 255)
        }
        XCTAssertEqual(renderer.stats.gpuRenders, 1)
        XCTAssertEqual(renderer.stats.cpuFallbackRenders, 0)
    }

    func testMetalRealUserPaddingUniformIsReflectedWhileNagaCharPadIsSkipped() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        #if os(macOS)
        XCTAssertTrue(renderer.isMetalAvailable, "Expected live Metal GPU device on macOS")
        #endif
        guard renderer.isMetalAvailable else { return }

        // Struct has BOTH Naga's synthetic `char _pad2[4]` AND a real user `float _padding` uniform.
        // Only `char _pad<digits>[N]` must be skipped; `_padding` MUST be reflected and bound!
        let msl = """
        #include <metal_stdlib>
        using namespace metal;

        struct MixedPadUniforms {
            float2 iResolution;
            float _padding;
            char _pad2[4];
            float4 uTint;
        };

        fragment float4 mixed_pad_frag(
            float4 pos [[position]],
            constant MixedPadUniforms& u [[buffer(0)]]
        ) {
            return float4(clamp(u._padding, 0.0, 1.0), clamp(u.uTint.g, 0.0, 1.0), 0.25, 1.0);
        }
        """

        let uniformBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("_padding", .float(0.8)),
            ("uTint", .color(Rgba(r: 0, g: 153, b: 0))),
        ]))

        try uniformBytes.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            let img = try XCTUnwrap(renderer.renderRgbaBytes(
                preset: .custom,
                customMsl: msl,
                uniforms: view,
                width: 8,
                height: 8,
                timeS: 0.0
            ))
            // _padding = 0.8 -> r ≈ 204; uTint.g = 153; b = 0.25 -> 64; a = 255
            XCTAssertLessThanOrEqual(abs(Int(img[0]) - 204), 2, "real user uniform `_padding` must be bound")
            XCTAssertLessThanOrEqual(abs(Int(img[1]) - 153), 2)
            XCTAssertLessThanOrEqual(abs(Int(img[2]) - 64), 2)
            XCTAssertEqual(img[3], 255)
        }
        XCTAssertEqual(renderer.stats.gpuRenders, 1)
        XCTAssertEqual(renderer.stats.cpuFallbackRenders, 0)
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

    func testMetalParamOverridesLookupPackingAndCacheHash() throws {
        let kGain = Key64.of("uGain")
        let kVec2 = Key64.of("uVec2")
        let kVec3 = Key64.of("uVec3")
        let kVec4 = Key64.of("uVec4")
        let kTint = Key64.of("uTint")
        let kMode = Key64.of("uMode")
        let i32Bits = { (v: Int32) -> Float in Float(bitPattern: UInt32(bitPattern: v)) }

        var rawOverrides: [NvParamOverride] = [
            NvParamOverride(node_id: 2, kind: nvParamOverrideF32, key: kGain.value, values: (0.5, 0, 0, 0)),
            NvParamOverride(node_id: 2, kind: nvParamOverrideVec2, key: kVec2.value, values: (0.2, 0.8, 0, 0)),
            NvParamOverride(node_id: 2, kind: nvParamOverrideVec3, key: kVec3.value, values: (1, 2, 3, 0)),
            NvParamOverride(node_id: 2, kind: nvParamOverrideVec4, key: kVec4.value, values: (-1, 0.5, 2, 3)),
            NvParamOverride(node_id: 2, kind: nvParamOverrideColorRgba, key: kTint.value, values: (-0.2, 0.8, 1.5, 1.0)),
            NvParamOverride(node_id: 2, kind: nvParamOverrideI32, key: kMode.value, values: (i32Bits(Int32.min), 0, 0, 0)),
        ]
        rawOverrides.sort { $0.key < $1.key }

        XCTAssertEqual(NvShaderParamOverrides.empty.contentHash, 0)
        XCTAssertEqual(NvShaderParamOverrides.combineHash(base: 0x1234, overrides: 0), 0x1234)

        rawOverrides.withUnsafeBufferPointer { buf in
            let ov = NvShaderParamOverrides(buf)
            XCTAssertEqual(ov.lookup(key: kGain), .float(0.5))
            XCTAssertEqual(ov.lookup(key: kVec2), .vec2(SIMD2(0.2, 0.8)))
            XCTAssertEqual(ov.lookup(key: kVec3), .vec3(SIMD3(1, 2, 3)))
            XCTAssertEqual(ov.lookup(key: kVec4), .vec4(SIMD4(-1, 0.5, 2, 3)))
            XCTAssertEqual(ov.lookup(key: kTint), .vec4(SIMD4(0.0, 0.8, 1.0, 1.0)))
            XCTAssertEqual(ov.lookup(key: kMode), .int(Int32.min))
            XCTAssertNil(ov.lookup(key: Key64.of("uAbsent")))
            let h1 = ov.contentHash
            XCTAssertNotEqual(h1, 0)
            XCTAssertNotEqual(NvShaderParamOverrides.combineHash(base: 0x1234, overrides: h1), 0x1234)
        }

        // Live Metal GPU render + kind-mismatch fallback to base uniforms + clear restores base!
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        guard renderer.isMetalAvailable else { return }
        let msl = """
        #include <metal_stdlib>
        using namespace metal;
        struct U { float4 uTint; float uGain; int uMode; };
        fragment float4 ov_frag(float4 pos [[position]], constant U& u [[buffer(0)]]) {
            float3 c = (u.uMode < 0) ? float3(u.uTint.r * u.uGain, u.uTint.g, u.uTint.b)
                                     : float3(u.uTint.r, u.uTint.g * u.uGain, u.uTint.b);
            return float4(clamp(c, 0.0, 1.0), 1.0);
        }
        """
        let baseBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uTint", .color(Rgba(r: 240, g: 40, b: 20))),
            ("uGain", .float(1.0)),
            ("uMode", .int(1)),
        ]))
        try baseBytes.withUnsafeBytes { raw in
            let view = try XCTUnwrap(NvShaderUniformsView(bytes: raw))
            // Authored: (240, 40, 20)
            let imgBase = try XCTUnwrap(renderer.renderRgbaBytes(preset: .custom, customMsl: msl, uniforms: view, width: 8, height: 8, timeS: 0))
            XCTAssertLessThanOrEqual(abs(Int(imgBase[0]) - 240), 2)
            XCTAssertLessThanOrEqual(abs(Int(imgBase[1]) - 40), 2)
            XCTAssertLessThanOrEqual(abs(Int(imgBase[2]) - 20), 2)

            // Overridden: uTint=(0.8, 0.4, 0.6, 1.0), uGain=0.5, uMode=-7 -> r=0.4*255=102, g=102, b=153
            var ovs: [NvParamOverride] = [
                NvParamOverride(node_id: 2, kind: nvParamOverrideColorRgba, key: kTint.value, values: (0.8, 0.4, 0.6, 1.0)),
                NvParamOverride(node_id: 2, kind: nvParamOverrideF32, key: kGain.value, values: (0.5, 0, 0, 0)),
                NvParamOverride(node_id: 2, kind: nvParamOverrideI32, key: kMode.value, values: (i32Bits(-7), 0, 0, 0)),
            ]
            ovs.sort { $0.key < $1.key }
            try ovs.withUnsafeBufferPointer { buf in
                let imgOv = try XCTUnwrap(renderer.renderRgbaBytes(
                    preset: .custom, customMsl: msl, uniforms: view,
                    paramOverrides: NvShaderParamOverrides(buf), width: 8, height: 8, timeS: 0
                ))
                XCTAssertLessThanOrEqual(abs(Int(imgOv[0]) - 102), 2)
                XCTAssertLessThanOrEqual(abs(Int(imgOv[1]) - 102), 2)
                XCTAssertLessThanOrEqual(abs(Int(imgOv[2]) - 153), 2)
            }

            // Kind-mismatch override on uTint (`I32` instead of `ColorRgba`/`Vec4`) falls back cleanly to base uTint!
            let badOvs: [NvParamOverride] = [
                NvParamOverride(node_id: 2, kind: nvParamOverrideI32, key: kTint.value, values: (i32Bits(123), 0, 0, 0)),
            ]
            try badOvs.withUnsafeBufferPointer { buf in
                let imgFallback = try XCTUnwrap(renderer.renderRgbaBytes(
                    preset: .custom, customMsl: msl, uniforms: view,
                    paramOverrides: NvShaderParamOverrides(buf), width: 8, height: 8, timeS: 0
                ))
                XCTAssertLessThanOrEqual(abs(Int(imgFallback[0]) - 240), 2)
                XCTAssertLessThanOrEqual(abs(Int(imgFallback[1]) - 40), 2)
                XCTAssertLessThanOrEqual(abs(Int(imgFallback[2]) - 20), 2)
            }

            // CPU preset fallback also respects paramOverrides!
            let kColorA = NvShaderCpuReference.uColorA
            let cpuOvs = [NvParamOverride(node_id: 2, kind: nvParamOverrideColorRgba, key: kColorA.value, values: (0.0, 1.0, 0.0, 1.0))]
            let pxDef = NvShaderCpuReference.evalPresetRgba(preset: .meshGradient, u: 0, v: 0, timeS: 0, uniforms: view)
            cpuOvs.withUnsafeBufferPointer { buf in
                let pxOv = NvShaderCpuReference.evalPresetRgba(
                    preset: .meshGradient, u: 0, v: 0, timeS: 0, uniforms: view,
                    paramOverrides: NvShaderParamOverrides(buf)
                )
                XCTAssertNotEqual(pxDef.1, pxOv.1)
                XCTAssertGreaterThan(pxOv.1, 200)
            }
        }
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
