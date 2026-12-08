import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import NativeViewShaderSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import ShowcaseKit
import SwiftUI
import XCTest

final class ShowcaseRenderingTests: XCTestCase {
    @MainActor
    func testAllFivePresetsAndCustomPlasmaRenderNonTransparentPixelsThroughMetal() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        XCTAssertTrue(renderer.isMetalAvailable, "Expected live Metal GPU device on macOS")

        let bridge = try ShaderShowcaseSceneBridge(renderer: renderer)
        let stageSize = CGSize(width: 128, height: 96)

        for mode in ShaderShowcaseMode.allCases {
            let config = ShaderShowcaseConfig(
                mode: mode,
                palette: .oceanic,
                timeS: 0.75,
                clipToBounds: false
            )
            bridge.update(config: config, stageSize: stageSize)
            let cg = try XCTUnwrap(
                nvRenderScene(bridge.controller.store, width: stageSize.width, height: stageSize.height),
                "Expected rendered CGImage for \(mode)"
            )
            XCTAssertEqual(cg.width, 128)
            XCTAssertEqual(cg.height, 96)

            let samples = [
                nvPixelAt(cg, x: 16, y: 16),
                nvPixelAt(cg, x: 64, y: 48),
                nvPixelAt(cg, x: 112, y: 80),
                nvPixelAt(cg, x: 32, y: 72),
            ]
            for px in samples {
                XCTAssertEqual(px.3, 255, "Expected opaque rendered pixel for \(mode), got \(px)")
            }
            let uniqueColors = Set(samples.map { "\($0.0),\($0.1),\($0.2)" })
            XCTAssertGreaterThanOrEqual(
                uniqueColors.count,
                2,
                "Expected spatially varying shader output for \(mode), got \(samples)"
            )
        }

        let stats = bridge.stats
        XCTAssertEqual(stats.gpuRenders, UInt64(ShaderShowcaseMode.allCases.count))
        XCTAssertEqual(stats.cpuFallbackRenders, 0)
        XCTAssertEqual(stats.cachedPipelines, ShaderShowcaseMode.allCases.count)
    }

    @MainActor
    func testPresetPaletteAndTimeStateTransitionsChangeRenderedOutput() throws {
        var config = ShaderShowcaseConfig()
        XCTAssertEqual(config.mode, .meshGradient)
        XCTAssertEqual(config.palette, .oceanic)
        XCTAssertEqual(config.sanitizedTimeS, 0.75, accuracy: 1e-5)
        XCTAssertFalse(config.isRunning)

        config.stepTime(by: 0.25)
        XCTAssertEqual(config.sanitizedTimeS, 1.0, accuracy: 1e-5)
        config.resetTime()
        XCTAssertEqual(config.sanitizedTimeS, 0.0, accuracy: 1e-5)

        config.toggleAnimate()
        XCTAssertTrue(config.animate)
        XCTAssertTrue(config.isRunning)
        XCTAssertTrue(config.shaderFlags.isRunning)

        config.togglePause()
        XCTAssertTrue(config.paused)
        XCTAssertFalse(config.isRunning)
        XCTAssertFalse(config.shaderFlags.isRunning)

        config.toggleAnimate()
        XCTAssertFalse(config.animate)
        XCTAssertFalse(config.paused)
        XCTAssertFalse(config.isRunning)

        // Verify palette and time transitions update actual rendered pixels through Metal.
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        let bridge = try ShaderShowcaseSceneBridge(renderer: renderer)
        let size = CGSize(width: 96, height: 64)

        let oceanicConfig = ShaderShowcaseConfig(
            mode: .customPlasma,
            palette: .oceanic,
            timeS: 0.25,
            clipToBounds: false
        )
        bridge.update(config: oceanicConfig, stageSize: size)
        let cgOceanic = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        let pxOceanic = nvPixelAt(cgOceanic, x: 48, y: 32)

        let sunsetConfig = ShaderShowcaseConfig(
            mode: .customPlasma,
            palette: .sunset,
            timeS: 0.25,
            clipToBounds: false
        )
        bridge.update(config: sunsetConfig, stageSize: size)
        let cgSunset = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        let pxSunset = nvPixelAt(cgSunset, x: 48, y: 32)
        XCTAssertNotEqual(
            [pxOceanic.0, pxOceanic.1, pxOceanic.2],
            [pxSunset.0, pxSunset.1, pxSunset.2],
            "Switching palette must change CustomPlasma rendered pixels"
        )

        var steppedConfig = sunsetConfig
        steppedConfig.stepTime(by: 0.5)
        bridge.update(config: steppedConfig, stageSize: size)
        let cgStepped = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        let pxStepped = nvPixelAt(cgStepped, x: 48, y: 32)
        XCTAssertNotEqual(
            [pxSunset.0, pxSunset.1, pxSunset.2],
            [pxStepped.0, pxStepped.1, pxStepped.2],
            "Advancing iTime must change rendered CustomPlasma pixels"
        )

        // Verify uniform readout contains expected keys for CustomPlasma.
        let names = Set(sunsetConfig.uniformReadout.map(\.name))
        XCTAssertTrue(names.contains("uColorA"))
        XCTAssertTrue(names.contains("uColorB"))
        XCTAssertTrue(names.contains("uIntensity"))
    }

    func testInvalidMslGracefulFallbackAndCpuReferenceSafety() throws {
        let gpuRenderer = NvShaderMetalRenderer(maxCachedPipelines: 8, maxPooledTextures: 2)
        XCTAssertTrue(gpuRenderer.isMetalAvailable)

        // Broken MSL compiles cleanly to `nil` (no crash) and populates the negative cache.
        XCTAssertNil(gpuRenderer.renderRgbaBytes(
            preset: .custom,
            customMsl: CustomShaderSources.invalidMsl,
            width: 32,
            height: 32,
            timeS: 0.5
        ))
        let s1 = gpuRenderer.stats
        XCTAssertEqual(s1.compileAttempts, 1)
        XCTAssertEqual(s1.negativeHits, 0)

        XCTAssertNil(gpuRenderer.renderRgbaBytes(
            preset: .custom,
            customMsl: CustomShaderSources.invalidMsl,
            width: 32,
            height: 32,
            timeS: 0.5
        ))
        let s2 = gpuRenderer.stats
        XCTAssertEqual(s2.compileAttempts, 1)
        XCTAssertEqual(s2.negativeHits, 1)

        // CPU fallback renders every built-in preset and deterministic dark slate for `.custom`.
        let cpuRenderer = NvShaderMetalRenderer(forceCpuFallback: true)
        XCTAssertFalse(cpuRenderer.isMetalAvailable)
        for preset in NvShaderPreset.builtins {
            let bytes = try XCTUnwrap(
                cpuRenderer.renderRgbaBytes(preset: preset, width: 24, height: 16, timeS: 0.75)
            )
            XCTAssertEqual(bytes.count, 24 * 16 * 4)
            XCTAssertEqual(bytes[3], 255)
        }
        let fallbackBytes = try XCTUnwrap(
            cpuRenderer.renderRgbaBytes(preset: .custom, customMsl: CustomShaderSources.invalidMsl, width: 8, height: 8, timeS: 0.0)
        )
        XCTAssertEqual(fallbackBytes[0], 15)
        XCTAssertEqual(fallbackBytes[1], 23)
        XCTAssertEqual(fallbackBytes[2], 42)
        XCTAssertEqual(fallbackBytes[3], 255)
    }

    @MainActor
    func testRoundedClipToBoundsAndOffscreenShowcaseSnapshot() throws {
        let bridge = try ShaderShowcaseSceneBridge()
        let size = CGSize(width: 96, height: 96)

        // With rounded clipToBounds, corner (0, 0) shows root backdrop (15, 23, 42) rather than shader fill.
        let clipped = ShaderShowcaseConfig(
            mode: .meshGradient,
            palette: .sunset,
            timeS: 0.0,
            clipToBounds: true,
            cornerCurve: .continuous,
            cornerRadius: 32
        )
        bridge.update(config: clipped, stageSize: size)
        let cgClipped = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        let cornerClipped = nvPixelAt(cgClipped, x: 0, y: 0)
        XCTAssertEqual(cornerClipped.0, 15)
        XCTAssertEqual(cornerClipped.1, 23)
        XCTAssertEqual(cornerClipped.2, 42)

        let unclipped = ShaderShowcaseConfig(
            mode: .meshGradient,
            palette: .sunset,
            timeS: 0.0,
            clipToBounds: false
        )
        bridge.update(config: unclipped, stageSize: size)
        let cgUnclipped = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        let cornerUnclipped = nvPixelAt(cgUnclipped, x: 0, y: 0)
        XCTAssertNotEqual([cornerUnclipped.0, cornerUnclipped.1, cornerUnclipped.2], [15, 23, 42])

        // Full SwiftUI view renders cleanly offscreen.
        let viewRenderer = ImageRenderer(
            content: ShaderShowcaseView(initialConfig: clipped)
                .frame(width: 720, height: 680)
        )
        viewRenderer.scale = 1.0
        let snapshot = try XCTUnwrap(viewRenderer.cgImage)
        XCTAssertGreaterThan(snapshot.width, 0)
        XCTAssertGreaterThan(snapshot.height, 0)
    }
}
