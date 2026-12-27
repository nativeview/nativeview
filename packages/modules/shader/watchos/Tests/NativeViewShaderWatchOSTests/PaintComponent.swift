import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
@testable import NativeViewShaderWatchOS
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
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

    func testHugeFiniteRectAndQuantizeTimeClampSafely() {
        // P0 #5: Huge finite rects (e.g. 1e20, 1e308) must never trap `Int(Double)` and must preserve aspect ratio.
        let (w1, h1) = NvShaderSwiftUIPaintComponent.resolveRasterDimensions(width: 1e20, height: 5e19, scale: 2.0)
        XCTAssertEqual(w1, NvShaderMetalRenderer.maxRenderDimension)
        XCTAssertEqual(h1, NvShaderMetalRenderer.maxRenderDimension / 2)

        let (w2, h2) = NvShaderSwiftUIPaintComponent.resolveRasterDimensions(width: 1e308, height: 2.5e307, scale: 3.0)
        XCTAssertEqual(w2, NvShaderMetalRenderer.maxRenderDimension)
        XCTAssertEqual(h2, NvShaderMetalRenderer.maxRenderDimension / 4)

        let (wZero, hZero) = NvShaderSwiftUIPaintComponent.resolveRasterDimensions(width: .infinity, height: 100, scale: 1)
        XCTAssertEqual(wZero, 0)
        XCTAssertEqual(hZero, 0)

        // P1 #14: 60 Hz quantization clamps huge values safely without trap.
        XCTAssertEqual(NvShaderSwiftUIPaintComponent.quantizeTimeS(1.25), 75)
        XCTAssertEqual(NvShaderSwiftUIPaintComponent.dequantizeTimeS(75), 1.25)
        XCTAssertEqual(NvShaderSwiftUIPaintComponent.quantizeTimeS(1e30), Int64(1e15))
        XCTAssertEqual(NvShaderSwiftUIPaintComponent.quantizeTimeS(.nan), 0)
    }

    @MainActor
    func testDisplayScaleCacheKeyDistinctionAndMemoryPressureRetainsClocks() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 64, height: 64))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 64, height: 64))
        d.setChildren(root, [node])

        // Custom MSL outputs `iScale * 0.4` into R channel: @1x -> 102, @2x -> 204.
        let scaleMsl = """
        #include <metal_stdlib>
        using namespace metal;
        struct U { float iScale; };
        fragment half4 scale_frag(float4 pos [[position]], constant U& u [[buffer(0)]]) {
            return half4(half(clamp(u.iScale * 0.4, 0.0, 1.0)), 0.0h, 0.0h, 1.0h);
        }
        """
        let srcBytes = try XCTUnwrap(NvShaderSourceView.encode(msl: scaleMsl))
        d.resources[20] = (NvShaderTables.Shader.sourceResourceKind.value, srcBytes)
        d.edit(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: true,
            defaults: NvShaderTables.Shader.defaults,
            node,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, NvShaderPreset.custom.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.source, 20)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.shaderFlags, NvShaderFlags.clipToBoundsBit)
        }

        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        let painter = NvShaderSwiftUIPaintComponent(renderer: renderer, maxCachedFrames: 16)
        let controller = try d.makeController(surfaceId: 704, components: NvSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        if renderer.isMetalAvailable {
            // Render 64x64@1x (pixelW=64, pixelH=64, iScale=1)
            let cg1x = try XCTUnwrap(nvRenderScene(controller.store, width: 64, height: 64, scale: 1))
            let px1x = nvPixelAt(cg1x, x: 32, y: 32)
            XCTAssertLessThanOrEqual(abs(Int(px1x.0) - 102), 2)

            // Resize node to 32x32@2x -> SAME pixelW=64, pixelH=64, DIFFERENT iScale=2!
            d.rects[Int(root.index)] = NvLayoutRect(x: 0, y: 0, width: 32, height: 32)
            d.rects[Int(node.index)] = NvLayoutRect(x: 0, y: 0, width: 32, height: 32)
            d.frameId += 1
            controller.store.sync()

            let cg2x = try XCTUnwrap(nvRenderScene(controller.store, width: 32, height: 32, scale: 2))
            let px2x = nvPixelAt(cg2x, x: 32, y: 32)
            XCTAssertLessThanOrEqual(abs(Int(px2x.0) - 204), 2, "64x64@1x and 32x32@2x must not collide in FrameCacheKey")
            XCTAssertEqual(painter.cachedFrameCount, 2)
        }

        // P1 #14: `onMemoryPressure` clears frameCache but PRESERVES live/paused `nodeClocks`.
        let nid = node
        let animFlags = NvShaderFlags(rawValue: NvShaderFlags.animateBit)
        let pausedFlags = NvShaderFlags(rawValue: NvShaderFlags.animateBit | NvShaderFlags.pausedBit)
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1.0, flags: animFlags, now: 100.0), 1.0, accuracy: 1e-4)
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1.0, flags: pausedFlags, now: 102.5), 3.5, accuracy: 1e-4)
        painter.setReducedMotion(true, now: 103)
        painter.setReducedMotion(false, now: 190)
        painter.onMemoryPressure(NV_MEMORY_PRESSURE_CRITICAL)
        XCTAssertEqual(painter.cachedFrameCount, 0)
        XCTAssertEqual(painter.trackedClockCountForTesting, 1, "Paused/live node clock must survive memory pressure")
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1.0, flags: pausedFlags, now: 200.0), 3.5, accuracy: 1e-4)
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1, flags: animFlags, now: 201), 3.5)
        painter.setReducedMotion(true, now: 201.25)
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1, flags: animFlags, now: 301), 3.75)
        painter.setReducedMotion(false, now: 302)
        XCTAssertEqual(painter.resolveTimeS(nodeId: nid, rowTimeS: 1, flags: animFlags, now: 302.25), 4)
    }

    @MainActor
    func testDirtyUniformResourceWithoutTableEditAndCustomCpuFallback() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 32, height: 32))
        let node = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 32, height: 32))
        d.setChildren(root, [node])

        let redUniforms = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uColorA", .color(Rgba(r: 255, g: 0, b: 0))),
            ("uColorB", .color(Rgba(r: 255, g: 0, b: 0))),
            ("uColorC", .color(Rgba(r: 255, g: 0, b: 0))),
            ("uColorD", .color(Rgba(r: 255, g: 0, b: 0))),
        ]))
        let blueUniforms = try XCTUnwrap(NvShaderUniformsView.encode([
            ("uColorA", .color(Rgba(r: 0, g: 0, b: 255))),
            ("uColorB", .color(Rgba(r: 0, g: 0, b: 255))),
            ("uColorC", .color(Rgba(r: 0, g: 0, b: 255))),
            ("uColorD", .color(Rgba(r: 0, g: 0, b: 255))),
        ]))
        d.resources[30] = (NvShaderTables.Shader.uniformsResourceKind.value, redUniforms)
        d.edit(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: true,
            defaults: NvShaderTables.Shader.defaults,
            node,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, NvShaderPreset.meshGradient.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.uniforms, 30)
        }

        let cpuRenderer = NvShaderMetalRenderer(forceCpuFallback: true)
        let painter = NvShaderSwiftUIPaintComponent(renderer: cpuRenderer, maxCachedFrames: 16)
        let controller = try d.makeController(surfaceId: 705, components: NvSwiftUIComponentRegistry([painter]))
        controller.store.sync()

        let cgRed = try XCTUnwrap(nvRenderScene(controller.store, width: 32, height: 32))
        let pxRed = nvPixelAt(cgRed, x: 16, y: 16)
        XCTAssertEqual(pxRed.0, 255)
        XCTAssertEqual(pxRed.2, 0)

        // Mutate resource 30 via `dirtyResources` WITHOUT editing `nv.shader` table at all!
        d.resources[30] = (NvShaderTables.Shader.uniformsResourceKind.value, blueUniforms)
        d.frameId += 1
        d.dirtyResources = [30]
        controller.store.sync()

        let cgBlue = try XCTUnwrap(nvRenderScene(controller.store, width: 32, height: 32))
        let pxBlue = nvPixelAt(cgBlue, x: 16, y: 16)
        XCTAssertEqual(pxBlue.0, 0)
        XCTAssertEqual(pxBlue.2, 255)

        // P1 #21: `.custom` without MSL (on CPU fallback or missing MSL) renders deterministic dark slate (15, 23, 42, 255).
        d.edit(
            NvShaderTables.Shader.key,
            words: NvShaderTables.Shader.words,
            sparse: true,
            defaults: NvShaderTables.Shader.defaults,
            node,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.preset, NvShaderPreset.custom.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvShaderTables.Shader.source, 0)
        }
        d.frameId += 1
        d.dirtyResources = []
        controller.store.sync()

        let cgCustom = try XCTUnwrap(nvRenderScene(controller.store, width: 32, height: 32))
        let pxCustom = nvPixelAt(cgCustom, x: 16, y: 16)
        XCTAssertEqual(pxCustom.0, 15)
        XCTAssertEqual(pxCustom.1, 23)
        XCTAssertEqual(pxCustom.2, 42)
        XCTAssertEqual(pxCustom.3, 255)
    }
}
