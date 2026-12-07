import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
@testable import NativeViewShaderSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

final class NvShaderSwiftUIPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testAllPresetsRenderThroughSwiftUISceneAndMatchCpuReference() throws {
        let d = NvSwiftUISceneDouble.shared
        let width: CGFloat = 64
        let height: CGFloat = 48
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: width, height: height))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
        d.setChildren(root, [node])

        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        let painter = NvShaderSwiftUIPaintComponent(renderer: renderer, maxCachedFrames: 16)
        let controller = try d.makeController(surfaceId: 701, components: NvSwiftUIComponentRegistry([painter]))

        let timeS: Float = 0.75
        for preset in NvShaderPreset.builtins {
            d.edit(
                NvShaderTables.Shader.key,
                words: NvShaderTables.Shader.words,
                sparse: true,
                defaults: NvShaderTables.Shader.defaults,
                node,
                primary: true
            ) {
                NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, preset.rawValue)
                NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.timeS, timeS.bitPattern)
                NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.shaderFlags, NvShaderFlags.clipToBoundsBit)
            }
            d.frameId += 1
            controller.store.sync()

            let cg = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
            let samplePoints = [(4, 4), (32, 24), (58, 42), (16, 36)]
            for (x, y) in samplePoints {
                let got = nvPixelAt(cg, x: x, y: y)
                let u = (Float(x) + 0.5) / Float(width)
                let v = (Float(y) + 0.5) / Float(height)
                let exp = NvShaderCpuReference.evalPresetRgba(preset: preset, u: u, v: v, timeS: timeS)
                XCTAssertLessThanOrEqual(abs(Int(got.0) - Int(exp.0)), 3, "\(preset) R mismatch at (\(x),\(y)): got \(got) exp \(exp)")
                XCTAssertLessThanOrEqual(abs(Int(got.1) - Int(exp.1)), 3, "\(preset) G mismatch at (\(x),\(y)): got \(got) exp \(exp)")
                XCTAssertLessThanOrEqual(abs(Int(got.2) - Int(exp.2)), 3, "\(preset) B mismatch at (\(x),\(y)): got \(got) exp \(exp)")
                XCTAssertEqual(got.3, 255)
            }
        }

        // Warm redraw of last preset hits frame cache with ZERO re-renders!
        #if os(macOS)
        XCTAssertEqual(renderer.stats.gpuRenders, 5, "All 5 presets must render on live Metal GPU")
        XCTAssertEqual(renderer.stats.cpuFallbackRenders, 0)
        #endif
        let rendersBefore = painter.frameRenderCountForTesting
        let hitsBefore = painter.frameCacheHitCountForTesting
        _ = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        XCTAssertEqual(painter.frameRenderCountForTesting, rendersBefore)
        XCTAssertEqual(painter.frameCacheHitCountForTesting, hitsBefore + 1)
    }

    @MainActor
    func testCustomMslUniformsClipToBoundsAndMemoryPressure() throws {
        let d = NvSwiftUISceneDouble.shared
        let width: CGFloat = 64
        let height: CGFloat = 64
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: width, height: height))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
        d.setChildren(root, [node])

        let msl = """
        #include <metal_stdlib>
        using namespace metal;
        struct U {
            float4 uTint;
        };
        fragment half4 solid_tint(float4 pos [[position]], constant U& u [[buffer(0)]]) {
            return half4(half3(u.uTint.rgb), 1.0h);
        }
        """
        let srcBytes = try XCTUnwrap(NvShaderSourceView.encode(msl: msl))
        let magentaBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uTint", .color(Rgba(r: 240, g: 20, b: 200))),
        ]))
        let greenBytes = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uTint", .color(Rgba(r: 20, g: 230, b: 60))),
        ]))

        d.resources[10] = (NvShaderTables.Shader.sourceResourceKind.value, srcBytes)
        d.resources[11] = (NvShaderTables.Shader.uniformsResourceKind.value, magentaBytes)

        // Set a large borderRadius + continuous corner curve on Visual so corner (0, 0) is clipped when clipToBounds is enabled.
        d.edit(
            NvTables.Visual.key,
            words: NvTables.Visual.words,
            sparse: false,
            defaults: NvTables.Visual.defaults,
            node
        ) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(20).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.cornerCurve, NvCornerCurve.continuous.rawValue)
        }
        d.edit(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: true,
            defaults: NvShaderTables.Shader.defaults,
            node,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, NvShaderPreset.custom.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.source, 10)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.uniforms, 11)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.shaderFlags, NvShaderFlags.clipToBoundsBit)
        }

        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        let painter = NvShaderSwiftUIPaintComponent(renderer: renderer, maxCachedFrames: 16)
        let controller = try d.makeController(surfaceId: 702, components: NvSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        #if os(macOS)
        XCTAssertTrue(renderer.isMetalAvailable)
        #endif
        guard renderer.isMetalAvailable else { return }

        // Frame 1: clipped magenta custom MSL -> corner (0, 0) is transparent, center (32, 32) is magenta.
        let cg1 = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        let cornerClipped = nvPixelAt(cg1, x: 0, y: 0)
        XCTAssertEqual(cornerClipped.3, 0, "Corner pixel must be clipped when clipToBounds is enabled")
        let center1 = nvPixelAt(cg1, x: 32, y: 32)
        XCTAssertLessThanOrEqual(abs(Int(center1.0) - 240), 2)
        XCTAssertLessThanOrEqual(abs(Int(center1.1) - 20), 2)
        XCTAssertLessThanOrEqual(abs(Int(center1.2) - 200), 2)
        XCTAssertEqual(center1.3, 255)

        // Frame 2: dirty uniform resource -> green, and disable clipToBounds -> corner (0, 0) is now painted!
        d.resources[11] = (NvShaderTables.Shader.uniformsResourceKind.value, greenBytes)
        d.edit(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: true,
            defaults: NvShaderTables.Shader.defaults,
            node,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, NvShaderPreset.custom.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.source, 10)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.uniforms, 11)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.shaderFlags, 0)
        }
        d.frameId += 1
        d.dirtyResources = [11]
        controller.store.sync()

        let cg2 = try XCTUnwrap(nvRenderScene(controller.store, width: width, height: height))
        let cornerUnclipped = nvPixelAt(cg2, x: 0, y: 0)
        XCTAssertEqual(cornerUnclipped.3, 255, "Corner pixel must be painted when clipToBounds is disabled")
        XCTAssertLessThanOrEqual(abs(Int(cornerUnclipped.1) - 230), 2)

        // Memory pressure clears both paint component frame cache and Metal renderer cache!
        XCTAssertGreaterThan(painter.cachedFrameCount, 0)
        XCTAssertGreaterThan(renderer.stats.cachedPipelines, 0)
        _ = controller.notifyMemoryPressure(NV_MEMORY_PRESSURE_CRITICAL)
        XCTAssertEqual(painter.cachedFrameCount, 0)
        XCTAssertEqual(renderer.stats.cachedPipelines, 0)
        XCTAssertEqual(renderer.stats.pooledTextures, 0)
    }

    @MainActor
    func testTimeVaryingReflectsAnimateAndPausedFlags() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 32, height: 32))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 32, height: 32))
        d.setChildren(root, [node])

        let painter = NvShaderSwiftUIPaintComponent(renderer: NvShaderMetalRenderer(forceCpuFallback: true))
        let controller = try d.makeController(surfaceId: 703, components: NvSwiftUIComponentRegistry([painter]))

        func setFlags(_ flags: UInt32) -> Bool {
            d.edit(
                NvShaderTables.Shader.key,
                words: NvShaderTables.Shader.words,
                sparse: true,
                defaults: NvShaderTables.Shader.defaults,
                node,
                primary: true
            ) {
                NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.shaderFlags, flags)
            }
            d.frameId += 1
            controller.store.sync()
            return controller.store.withTables { tables in
                tables.boundComponents?.hasTimeVaryingNodes(in: tables) ?? false
            } ?? false
        }

        XCTAssertFalse(setFlags(NvShaderFlags.clipToBoundsBit), "Static shader must not be time-varying")
        XCTAssertTrue(setFlags(NvShaderFlags.clipToBoundsBit | NvShaderFlags.animateBit), "Animated shader must be time-varying")
        XCTAssertFalse(
            setFlags(NvShaderFlags.clipToBoundsBit | NvShaderFlags.animateBit | NvShaderFlags.pausedBit),
            "Paused animated shader must not be time-varying"
        )
    }
}
