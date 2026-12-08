import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import NativeViewShaderSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
@testable import ShowcaseKit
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

    @MainActor
    func testOverlappingSceneAcquireAndUpdateKeepsBorrowedSceneAndResourcesValidUntilRelease() throws {
        let bridge = try ShaderShowcaseSceneBridge()
        let initialConfig = ShaderShowcaseConfig(mode: .customPlasma, palette: .oceanic, timeS: 0.25)
        let initialSize = CGSize(width: 96, height: 64)
        bridge.update(config: initialConfig, stageSize: initialSize)
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)
        XCTAssertEqual(
            bridge.rawResourcePayloadStatusForTesting(id: SceneState.uniformsResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue),
            "resource_payload must reject calls when activeBorrows == 0"
        )

        let expectedUniforms = initialConfig.encodedUniformBytes()
        let expectedSource = CustomShaderSources.encodedPlasmaSource()

        try bridge.controller.session.withScene { borrowedScene in
            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            let initialFrameId = borrowedScene.frameId
            let initialRect = try XCTUnwrap(borrowedScene.rect(2))
            XCTAssertEqual(initialRect.width, 96, accuracy: 0.01)
            XCTAssertEqual(initialRect.height, 64, accuracy: 0.01)

            // Borrow raw resource pointers before concurrent rebuild/sync cycles run.
            guard case .found(_, let borrowedUniformSlice) = bridge.state.resourcePayload(id: SceneState.uniformsResourceId),
                  case .found(_, let borrowedSourceSlice) = bridge.state.resourcePayload(id: SceneState.sourceResourceId)
            else {
                XCTFail("Expected borrowed shader resource payloads")
                return
            }
            let uniformPtr = try XCTUnwrap(borrowedUniformSlice.ptr)
            let sourcePtr = try XCTUnwrap(borrowedSourceSlice.ptr)

            // Rebuild & publish several frames with different sizes/palettes/sources while borrowed.
            for step in 0 ..< 6 {
                let nextConfig = ShaderShowcaseConfig(
                    mode: step % 2 == 0 ? .meshGradient : .customPlasma,
                    palette: step % 2 == 0 ? .sunset : .emerald,
                    timeS: Float(step) * 0.5
                )
                bridge.update(
                    config: nextConfig,
                    stageSize: CGSize(width: 140 + step * 10, height: 80 + step * 5),
                    customSourceBytes: Array("step-\(step)".utf8)
                )
            }

            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            XCTAssertGreaterThanOrEqual(bridge.state.retiredSnapshotCountForTesting, 1)

            // Previously borrowed scene view, rects, facts, and raw resource slices must remain intact.
            XCTAssertEqual(borrowedScene.frameId, initialFrameId)
            XCTAssertEqual(borrowedScene.nodeCapacity, 3)
            let postUpdateRect = try XCTUnwrap(borrowedScene.rect(2))
            XCTAssertEqual(postUpdateRect.width, 96, accuracy: 0.01)
            XCTAssertEqual(postUpdateRect.height, 64, accuracy: 0.01)
            XCTAssertEqual(Array(UnsafeBufferPointer(start: uniformPtr, count: borrowedUniformSlice.len)), expectedUniforms)
            XCTAssertEqual(Array(UnsafeBufferPointer(start: sourcePtr, count: borrowedSourceSlice.len)), expectedSource)

            // Subsequent session.resource lookups in the outer borrow must still return the borrowed frame's bytes.
            let (uniformKind, uniformBytes) = try bridge.controller.session.resource(
                SceneState.uniformsResourceId,
                in: borrowedScene
            )
            let (sourceKind, sourceBytes) = try bridge.controller.session.resource(
                SceneState.sourceResourceId,
                in: borrowedScene
            )
            XCTAssertEqual(uniformKind, NvShaderTables.Shader.uniformsResourceKind)
            XCTAssertEqual(sourceKind, NvShaderTables.Shader.sourceResourceKind)
            XCTAssertEqual(uniformBytes, expectedUniforms)
            XCTAssertEqual(sourceBytes, expectedSource)
        }

        // Releasing the final borrow drains every retired snapshot.
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)
        XCTAssertEqual(
            bridge.rawResourcePayloadStatusForTesting(id: SceneState.uniformsResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )
    }

    @MainActor
    func testPublishedDiagnosticsUpdateLiveAfterRenderingAndSmallViewportIsNotClamped() throws {
        let renderer = NvShaderMetalRenderer(maxCachedPipelines: 16, maxPooledTextures: 4)
        let bridge = try ShaderShowcaseSceneBridge(renderer: renderer)
        XCTAssertEqual(bridge.diagnostics.gpuRenders, 0)
        XCTAssertEqual(bridge.diagnostics.cpuFallbackRenders, 0)
        XCTAssertEqual(bridge.diagnostics.cachedPipelines, 0)
        XCTAssertEqual(bridge.diagnostics.cachedFrameCount, 0)

        let smallSize = CGSize(width: 64, height: 48)
        bridge.update(config: ShaderShowcaseConfig(mode: .meshGradient, palette: .oceanic), stageSize: smallSize)
        try bridge.controller.session.withScene { scene in
            let rect = try XCTUnwrap(scene.rect(2))
            XCTAssertEqual(rect.width, 64, accuracy: 0.01)
            XCTAssertEqual(rect.height, 48, accuracy: 0.01)
        }

        _ = try XCTUnwrap(nvRenderScene(bridge.controller.store, width: smallSize.width, height: smallSize.height))
        let diagnosticsSynced = expectation(description: "diagnostics refresh dispatched on main queue")
        DispatchQueue.main.async {
            diagnosticsSynced.fulfill()
        }
        wait(for: [diagnosticsSynced], timeout: 2.0)

        if bridge.isMetalAvailable {
            XCTAssertEqual(bridge.diagnostics.gpuRenders, 1)
            XCTAssertEqual(bridge.diagnostics.cpuFallbackRenders, 0)
            XCTAssertEqual(bridge.diagnostics.cachedPipelines, 1)
        } else {
            XCTAssertEqual(bridge.diagnostics.gpuRenders, 0)
            XCTAssertEqual(bridge.diagnostics.cpuFallbackRenders, 1)
            XCTAssertEqual(bridge.diagnostics.cachedPipelines, 0)
        }
        XCTAssertEqual(bridge.diagnostics.cachedFrameCount, 1)
    }

    @MainActor
    func testCrossThreadOverlappingBorrowsIsolatePerThreadSnapshotsAndValidateNullOut() throws {
        final class ThreadAResult: @unchecked Sendable {
            var acquireStatus: Int32 = -1
            var nullOutStatus: Int32 = -1
            var payloadStatus: Int32 = -1
            var releaseStatus: Int32 = -1
            var postReleaseStatus: Int32 = -1
            var bytes: [UInt8] = []
        }
        final class ThreadBResult: @unchecked Sendable {
            var acquireStatus: Int32 = -1
            var payloadStatus: Int32 = -1
            var releaseStatus: Int32 = -1
            var bytes: [UInt8] = []
        }

        let cfg1 = ShaderShowcaseConfig(mode: .customPlasma, palette: .oceanic, timeS: 0.25)
        let cfg2 = ShaderShowcaseConfig(mode: .customPlasma, palette: .sunset, timeS: 1.5)
        let bytes1 = cfg1.encodedUniformBytes()
        let bytes2 = cfg2.encodedUniformBytes()
        XCTAssertNotEqual(bytes1, bytes2)

        let bridge = try ShaderShowcaseSceneBridge(initialConfig: cfg1)
        XCTAssertEqual(
            bridge.rawResourcePayloadNullOutStatusForTesting(id: SceneState.uniformsResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )

        let api = ShaderShowcaseSceneBridge.runtimeApiForTesting
        let handleBits = UInt(max(1, Int(bridge.surfaceId)))
        let resId = SceneState.uniformsResourceId
        let aAcquired = DispatchSemaphore(value: 0)
        let bAcquired = DispatchSemaphore(value: 0)
        let aReleased = DispatchSemaphore(value: 0)
        let bDone = DispatchSemaphore(value: 0)
        let resA = ThreadAResult()
        let resB = ThreadBResult()

        let threadA = Thread {
            let handle = UnsafeMutableRawPointer(bitPattern: handleBits)
            var view = NvSceneView()
            resA.acquireStatus = api.scene_acquire(handle, &view)
            aAcquired.signal()
            bAcquired.wait()

            var kind: UInt64 = 0
            resA.nullOutStatus = api.resource_payload(handle, resId, &kind, nil)

            var slice = NvBufferSlice(ptr: nil, len: 0)
            resA.payloadStatus = api.resource_payload(handle, resId, &kind, &slice)
            if let ptr = slice.ptr {
                resA.bytes = Array(UnsafeBufferPointer(start: ptr, count: slice.len))
            }
            resA.releaseStatus = api.scene_release(handle)
            resA.postReleaseStatus = api.resource_payload(handle, resId, &kind, &slice)
            aReleased.signal()
        }
        threadA.start()

        aAcquired.wait()
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)

        bridge.state.rebuild(config: cfg2, stageSize: CGSize(width: 240, height: 140))

        let threadB = Thread {
            let handle = UnsafeMutableRawPointer(bitPattern: handleBits)
            var view = NvSceneView()
            resB.acquireStatus = api.scene_acquire(handle, &view)
            bAcquired.signal()
            aReleased.wait()

            var kind: UInt64 = 0
            var slice = NvBufferSlice(ptr: nil, len: 0)
            resB.payloadStatus = api.resource_payload(handle, resId, &kind, &slice)
            if let ptr = slice.ptr {
                resB.bytes = Array(UnsafeBufferPointer(start: ptr, count: slice.len))
            }
            resB.releaseStatus = api.scene_release(handle)
            bDone.signal()
        }
        threadB.start()
        bDone.wait()

        XCTAssertEqual(resA.acquireStatus, 0)
        XCTAssertEqual(resA.nullOutStatus, Int32(NV_RUNTIME_INVALID_ARG.rawValue))
        XCTAssertEqual(resA.payloadStatus, 0)
        XCTAssertEqual(resA.bytes, bytes1, "Thread A must read its own S1 uniforms while Thread B holds S2")
        XCTAssertEqual(resA.releaseStatus, 0)
        XCTAssertEqual(resA.postReleaseStatus, Int32(NV_RUNTIME_INVALID_ARG.rawValue))
        XCTAssertEqual(resB.acquireStatus, 0)
        XCTAssertEqual(resB.payloadStatus, 0)
        XCTAssertEqual(resB.bytes, bytes2, "Thread B must read its own S2 uniforms after Thread A releases first")
        XCTAssertEqual(resB.releaseStatus, 0)
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)
    }

    @MainActor
    func testZeroAndNegativeStageSizeFallBackToDefaultStageSize() throws {
        let bridge = try ShaderShowcaseSceneBridge()
        bridge.state.rebuild(config: ShaderShowcaseConfig(), stageSize: .zero)
        try bridge.controller.session.withScene { scene in
            let rect = try XCTUnwrap(scene.rect(2))
            XCTAssertEqual(rect.width, Float(ShaderShowcaseConfig.stageSize.width), accuracy: 0.01)
            XCTAssertEqual(rect.height, Float(ShaderShowcaseConfig.stageSize.height), accuracy: 0.01)
        }

        bridge.state.rebuild(config: ShaderShowcaseConfig(), stageSize: CGSize(width: -8, height: 0))
        try bridge.controller.session.withScene { scene in
            let rect = try XCTUnwrap(scene.rect(2))
            XCTAssertEqual(rect.width, Float(ShaderShowcaseConfig.stageSize.width), accuracy: 0.01)
            XCTAssertEqual(rect.height, Float(ShaderShowcaseConfig.stageSize.height), accuracy: 0.01)
        }
    }
}
