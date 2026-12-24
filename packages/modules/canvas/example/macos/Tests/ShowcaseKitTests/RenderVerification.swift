import CNvAbi
import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasWatchOS
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS
@testable import ShowcaseKit
import SwiftUI
import XCTest

private func rgbaBuffer(of cgImage: CGImage) -> [UInt8] {
    let w = cgImage.width
    let h = cgImage.height
    var data = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(
        data: &data,
        width: w,
        height: h,
        bitsPerComponent: 8,
        bytesPerRow: w * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: w, height: h))
    return data
}

private func pixelAt(_ rgba: [UInt8], width: Int, x: Int, y: Int) -> (UInt8, UInt8, UInt8, UInt8) {
    let o = (y * width + x) * 4
    return (rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3])
}

private func diffPixels(_ a: [UInt8], _ b: [UInt8]) -> Int {
    precondition(a.count == b.count)
    var diff = 0
    for i in stride(from: 0, to: a.count, by: 4) {
        if abs(Int(a[i]) - Int(b[i])) > 3
            || abs(Int(a[i + 1]) - Int(b[i + 1])) > 3
            || abs(Int(a[i + 2]) - Int(b[i + 2])) > 3
        {
            diff += 1
        }
    }
    return diff
}

@MainActor
private func renderStage(_ bridge: CanvasShowcaseSceneBridge, size: CGSize) throws -> [UInt8] {
    let view = Canvas { ctx, _ in
        NvSceneRenderer.draw(store: bridge.controller.store, into: &ctx, displayScale: 1.0)
    }
    .frame(width: size.width, height: size.height)
    let renderer = ImageRenderer(content: view)
    renderer.scale = 1.0
    let cg = try XCTUnwrap(renderer.cgImage)
    XCTAssertEqual(cg.width, Int(size.width))
    XCTAssertEqual(cg.height, Int(size.height))
    return rgbaBuffer(of: cg)
}

final class RenderVerificationTests: XCTestCase {
    func testAllScenesEncodeValidDrawListsMatchingValidator() throws {
        for scene in ShowcaseScene.allCases {
            for palette in ShowcasePalette.allCases {
                let config = CanvasShowcaseConfig(
                    scene: scene,
                    palette: palette,
                    clipEnabled: true,
                    zoom: .enlarged,
                    washOpacity: 0.55,
                    phaseStep: 3
                )
                let (bytes, metrics) = CanvasSceneBuilder.encode(config: config)
                XCTAssertEqual(bytes.count, metrics.byteCount)
                XCTAssertEqual(bytes.count, metrics.wordCount * 4)
                let header = try NvDrawListRenderer.validate(Data(bytes))
                XCTAssertEqual(header.opCount, metrics.opCount)
                XCTAssertGreaterThan(metrics.opCount, 8)
            }
        }
    }

    @MainActor
    func testCanonical96x96ParitySceneMatchesExactPixelsThroughCanvasPaintComponent() throws {
        let (bytes, metrics) = CanvasSceneBuilder.encodeCanonicalParity96x96()
        XCTAssertEqual(metrics.opCount, 12)
        XCTAssertEqual(metrics.wordCount, 68)
        XCTAssertEqual(metrics.byteCount, 272)

        let header = try NvDrawListRenderer.validate(Data(bytes))
        XCTAssertEqual(header.opCount, 12)

        let size = CGSize(width: 96, height: 96)
        let bridge = try CanvasShowcaseSceneBridge(stageSize: size, cornerRadius: 0)
        bridge.publishRaw(bytes: bytes, metrics: metrics, stageSize: size, cornerRadius: 0)
        let rgba = try renderStage(bridge, size: size)

        func checkRgb(_ x: Int, _ y: Int, _ r: UInt8, _ g: UInt8, _ b: UInt8, tol: Int = 2) {
            let px = pixelAt(rgba, width: 96, x: x, y: y)
            XCTAssertLessThanOrEqual(abs(Int(px.0) - Int(r)), tol, "r at (\(x),\(y)) got \(px)")
            XCTAssertLessThanOrEqual(abs(Int(px.1) - Int(g)), tol, "g at (\(x),\(y)) got \(px)")
            XCTAssertLessThanOrEqual(abs(Int(px.2) - Int(b)), tol, "b at (\(x),\(y)) got \(px)")
            XCTAssertEqual(px.3, 255, "a at (\(x),\(y))")
        }

        checkRgb(2, 2, 10, 20, 30)
        checkRgb(16, 16, 220, 38, 38)
        checkRgb(46, 16, 16, 185, 129)
        checkRgb(34, 4, 10, 20, 30)
        checkRgb(76, 16, 37, 99, 235)
        checkRgb(16, 34, 133, 138, 143)
        checkRgb(48, 42, 245, 158, 11)
        let apex = pixelAt(rgba, width: 96, x: 48, y: 52)
        XCTAssertGreaterThan(apex.0, 200)
        XCTAssertGreaterThan(apex.2, 120)
        XCTAssertEqual(apex.3, 255)
        checkRgb(84, 80, 251, 146, 60)
        checkRgb(25, 80, 255, 255, 255)
        checkRgb(50, 80, 10, 20, 30)
        checkRgb(60, 80, 56, 189, 248)
    }

    @MainActor
    func testAllFourScenesAndControlsProduceNonEmptyDistinctRenderedPixels() throws {
        let size = CanvasShowcaseConfig.defaultStageSize
        let bridge = try CanvasShowcaseSceneBridge(stageSize: size, cornerRadius: 0)
        var sceneFrames: [ShowcaseScene: [UInt8]] = [:]

        for scene in ShowcaseScene.allCases {
            bridge.update(
                config: CanvasShowcaseConfig(scene: scene, palette: .ocean),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            let nonZeroAlpha = stride(from: 3, to: rgba.count, by: 4).filter { rgba[$0] > 0 }.count
            XCTAssertGreaterThan(nonZeroAlpha, 10_000, "scene \(scene) must paint non-empty pixels")
            sceneFrames[scene] = rgba
        }

        let ordered = ShowcaseScene.allCases
        for i in 0 ..< ordered.count {
            for j in (i + 1) ..< ordered.count {
                let d = diffPixels(sceneFrames[ordered[i]]!, sceneFrames[ordered[j]]!)
                XCTAssertGreaterThan(d, 1_500, "\(ordered[i]) and \(ordered[j]) must be visually distinct")
            }
        }

        // Verify palette, clip mask, zoom, wash opacity, and phase stepping mutate rendered output + generation.
        var cfg = CanvasShowcaseConfig(scene: .primitives, palette: .ocean)
        bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
        let baseRgba = try renderStage(bridge, size: size)
        let baseGen = bridge.generation

        cfg.palette = .sunset
        bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
        XCTAssertGreaterThan(bridge.generation, baseGen)
        XCTAssertGreaterThan(diffPixels(baseRgba, try renderStage(bridge, size: size)), 5_000)

        cfg.palette = .ocean
        cfg.clipEnabled = true
        bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
        XCTAssertGreaterThan(diffPixels(baseRgba, try renderStage(bridge, size: size)), 1_000)

        cfg.clipEnabled = false
        cfg.washOpacity = 0.90
        bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
        XCTAssertGreaterThan(diffPixels(baseRgba, try renderStage(bridge, size: size)), 300)

        cfg.washOpacity = 0.35
        cfg.stepFrame()
        bridge.update(config: cfg, stageSize: size, cornerRadius: 0)
        XCTAssertGreaterThan(diffPixels(baseRgba, try renderStage(bridge, size: size)), 200)
    }

    @MainActor
    func testControlStateTransitionsAndShowcaseViewSnapshot() throws {
        var config = CanvasShowcaseConfig()
        XCTAssertEqual(config.scene, .primitives)
        config.cycleScene()
        XCTAssertEqual(config.scene, .telemetry)
        config.cycleScene()
        XCTAssertEqual(config.scene, .clipStack)
        config.cycleScene()
        XCTAssertEqual(config.scene, .parity96)
        config.cycleScene()
        XCTAssertEqual(config.scene, .primitives)

        XCTAssertEqual(config.zoom, .normal)
        config.cycleZoom()
        XCTAssertEqual(config.zoom, .enlarged)
        config.cycleZoom()
        XCTAssertEqual(config.zoom, .compact)
        config.cycleZoom()
        XCTAssertEqual(config.zoom, .normal)

        config.washOpacity = .nan
        XCTAssertEqual(config.clampedWashOpacity, 0.35, accuracy: 1e-6)
        config.washOpacity = 5.0
        XCTAssertEqual(config.clampedWashOpacity, 0.95, accuracy: 1e-6)
        config.washOpacity = -2.0
        XCTAssertEqual(config.clampedWashOpacity, 0.05, accuracy: 1e-6)

        let renderer = ImageRenderer(
            content: CanvasShowcaseView(initialConfig: CanvasShowcaseConfig(scene: .primitives, palette: .forest))
                .frame(width: 740, height: 600)
        )
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertGreaterThan(cg.width, 0)
        XCTAssertGreaterThan(cg.height, 0)
    }

    @MainActor
    func testOverlappingSceneAcquireAndUpdateKeepsBorrowedSceneAndResourcesValidUntilRelease() throws {
        let initialSize = CGSize(width: 64, height: 48)
        let (initialBytes, initialMetrics) = CanvasSceneBuilder.encodeCanonicalParity96x96()
        let bridge = try CanvasShowcaseSceneBridge(stageSize: initialSize, cornerRadius: 0)
        bridge.publishRaw(bytes: initialBytes, metrics: initialMetrics, stageSize: initialSize, cornerRadius: 0)
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: CanvasSceneState.drawListResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue),
            "resource_payload must reject calls when activeBorrows == 0"
        )

        try bridge.controller.session.withScene { borrowedScene in
            XCTAssertEqual(bridge.state.activeBorrowCount, 1)
            let initialFrameId = borrowedScene.frameId
            let initialRect = try XCTUnwrap(borrowedScene.rect(2))
            XCTAssertEqual(initialRect.width, 64, accuracy: 0.01)
            XCTAssertEqual(initialRect.height, 48, accuracy: 0.01)

            guard case let .found(_, rawSlice) = bridge.state.resource(CanvasSceneState.drawListResourceId) else {
                XCTFail("Expected borrowed draw_list resource payload")
                return
            }
            let rawLen = Int(rawSlice.len)
            let payloadPtr = try XCTUnwrap(rawSlice.ptr)

            for scene in ShowcaseScene.allCases {
                bridge.update(
                    config: CanvasShowcaseConfig(scene: scene, palette: .sunset),
                    stageSize: CGSize(width: 240, height: 140),
                    cornerRadius: 8
                )
            }

            XCTAssertEqual(bridge.state.activeBorrowCount, 1)
            XCTAssertGreaterThanOrEqual(bridge.state.retiredSceneCount, 1)

            XCTAssertEqual(borrowedScene.frameId, initialFrameId)
            let postUpdateRect = try XCTUnwrap(borrowedScene.rect(2))
            XCTAssertEqual(postUpdateRect.width, 64, accuracy: 0.01)
            XCTAssertEqual(postUpdateRect.height, 48, accuracy: 0.01)
            XCTAssertEqual(Array(UnsafeBufferPointer(start: payloadPtr, count: rawLen)), initialBytes)

            let (kindAfterUpdates, bytesAfterUpdates) = try bridge.controller.session.resource(
                CanvasSceneState.drawListResourceId,
                in: borrowedScene
            )
            XCTAssertEqual(kindAfterUpdates, NvDrawList.kind)
            XCTAssertEqual(
                bytesAfterUpdates,
                initialBytes,
                "session.resource must return the borrowed frame's bytes even after overlapping updates"
            )
        }

        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: CanvasSceneState.drawListResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )
    }

    @MainActor
    func testSmall64x48ViewportUpdatesAndRendersValidDrawListsAcrossAllScenes() throws {
        let smallSize = CGSize(width: 64, height: 48)
        let bridge = try CanvasShowcaseSceneBridge(stageSize: smallSize, cornerRadius: 0)

        for scene in ShowcaseScene.allCases {
            let cfg = CanvasShowcaseConfig(
                scene: scene,
                palette: .ocean,
                clipEnabled: true,
                zoom: .compact
            )
            let (bytes, _) = CanvasSceneBuilder.encode(config: cfg, size: smallSize)
            _ = try NvDrawListRenderer.validate(Data(bytes))

            bridge.update(config: cfg, stageSize: smallSize, cornerRadius: 0)
            try bridge.controller.session.withScene { sceneView in
                let rect = try XCTUnwrap(sceneView.rect(2))
                XCTAssertEqual(rect.width, 64, accuracy: 0.01)
                XCTAssertEqual(rect.height, 48, accuracy: 0.01)
            }
            let rgba = try renderStage(bridge, size: smallSize)
            let nonZeroAlpha = stride(from: 3, to: rgba.count, by: 4).filter { rgba[$0] > 0 }.count
            XCTAssertGreaterThan(nonZeroAlpha, 500, "scene \(scene) must render pixels at 64x48")
        }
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

        let (bytes1, metrics1) = CanvasSceneBuilder.encodeCanonicalParity96x96()
        let (bytes2, _) = CanvasSceneBuilder.encode(
            config: CanvasShowcaseConfig(scene: .telemetry, palette: .sunset),
            size: CGSize(width: 240, height: 140)
        )
        XCTAssertNotEqual(bytes1, bytes2)

        let bridge = try CanvasShowcaseSceneBridge(stageSize: CGSize(width: 96, height: 96), cornerRadius: 0)
        bridge.publishRaw(bytes: bytes1, metrics: metrics1, stageSize: CGSize(width: 96, height: 96), cornerRadius: 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: CanvasSceneState.drawListResourceId, withOut: false),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )

        let api = SceneRuntime.api.pointee
        let handleBits = UInt(max(1, Int(bridge.controller.surfaceId)))
        let resId = CanvasSceneState.drawListResourceId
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
        XCTAssertEqual(bridge.state.activeBorrowCount, 1)

        _ = bridge.state.rebuild(drawListBytes: bytes2, stageSize: CGSize(width: 240, height: 140), cornerRadius: 4)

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
        XCTAssertEqual(resA.bytes, bytes1, "Thread A must read its own S1 bytes while Thread B holds S2")
        XCTAssertEqual(resA.releaseStatus, 0)
        XCTAssertEqual(resA.postReleaseStatus, Int32(NV_RUNTIME_INVALID_ARG.rawValue))
        XCTAssertEqual(resB.acquireStatus, 0)
        XCTAssertEqual(resB.payloadStatus, 0)
        XCTAssertEqual(resB.bytes, bytes2, "Thread B must read its own S2 bytes after Thread A releases first")
        XCTAssertEqual(resB.releaseStatus, 0)
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
    }

    @MainActor
    func testZeroAndNegativeStageSizeFallBackToDefaultStageSize() throws {
        let bridge = try CanvasShowcaseSceneBridge(stageSize: .zero, cornerRadius: 0)
        try bridge.controller.session.withScene { scene in
            let rect = try XCTUnwrap(scene.rect(2))
            XCTAssertEqual(rect.width, Float(CanvasShowcaseConfig.defaultStageSize.width), accuracy: 0.01)
            XCTAssertEqual(rect.height, Float(CanvasShowcaseConfig.defaultStageSize.height), accuracy: 0.01)
        }

        let (bytes, _) = CanvasSceneBuilder.encode(config: CanvasShowcaseConfig(), size: CGSize(width: -10, height: 0))
        _ = bridge.state.rebuild(drawListBytes: bytes, stageSize: CGSize(width: -10, height: 0))
        try bridge.controller.session.withScene { scene in
            let rect = try XCTUnwrap(scene.rect(2))
            XCTAssertEqual(rect.width, Float(CanvasShowcaseConfig.defaultStageSize.width), accuracy: 0.01)
            XCTAssertEqual(rect.height, Float(CanvasShowcaseConfig.defaultStageSize.height), accuracy: 0.01)
        }
    }
}
