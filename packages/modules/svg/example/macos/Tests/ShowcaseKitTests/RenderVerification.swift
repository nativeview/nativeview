import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSvgApple
import NativeViewSvgWatchOS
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

private func diffPixels(_ a: [UInt8], _ b: [UInt8]) -> Int {
    precondition(a.count == b.count)
    var diff = 0
    for i in stride(from: 0, to: a.count, by: 4) {
        if abs(Int(a[i]) - Int(b[i])) > 4
            || abs(Int(a[i + 1]) - Int(b[i + 1])) > 4
            || abs(Int(a[i + 2]) - Int(b[i + 2])) > 4
        {
            diff += 1
        }
    }
    return diff
}

private func countCyanDominant(_ rgba: [UInt8], width: Int, height: Int, xRange: Range<Int>) -> Int {
    var count = 0
    for y in 0 ..< height {
        for x in xRange {
            let o = (y * width + x) * 4
            let r = Int(rgba[o])
            let g = Int(rgba[o + 1])
            let b = Int(rgba[o + 2])
            if b > 170 && g > 120 && r < 110 {
                count += 1
            }
        }
    }
    return count
}

@MainActor
private func renderStage(_ bridge: SvgShowcaseSceneBridge, size: CGSize) throws -> [UInt8] {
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
    func testAllScenesEncodeValidSvgPicturesPassingValidator() {
        for scene in ShowcaseScene.allCases {
            for zoom in ShowcaseZoom.allCases {
                let cfg = SvgShowcaseConfig(scene: scene, zoom: zoom)
                let (bytes, metrics) = SvgSceneBuilder.encode(config: cfg)
                var seenFlags: UInt32 = 0
                XCTAssertNil(NvSvgPicture.validate(bytes, seenFlags: &seenFlags), "invalid picture for \(scene)")
                XCTAssertEqual(bytes.count, metrics.byteCount)
                XCTAssertGreaterThan(metrics.shapeCount, 3)
                XCTAssertGreaterThan(metrics.opCount, 10)
                XCTAssertTrue(metrics.hasCurrentColor)
                XCTAssertNotEqual(
                    seenFlags & (NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStrokeCurrentColor),
                    0
                )
            }
        }
    }

    @MainActor
    func testAllFourScenesProduceNonEmptyDistinctPixelsAndTintOverridesWork() throws {
        let size = CGSize(width: 320, height: 160)
        let bridge = try SvgShowcaseSceneBridge(stageSize: size, cornerRadius: 0)
        var frames: [ShowcaseScene: [UInt8]] = [:]

        for scene in ShowcaseScene.allCases {
            bridge.update(
                config: SvgShowcaseConfig(scene: scene, tint: .ocean, zoom: .normal),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            frames[scene] = rgba
        }

        let ordered = ShowcaseScene.allCases
        for i in 0 ..< ordered.count {
            for j in (i + 1) ..< ordered.count {
                let d = diffPixels(frames[ordered[i]]!, frames[ordered[j]]!)
                XCTAssertGreaterThan(d, 1_500, "\(ordered[i]) and \(ordered[j]) must render distinct pixels")
            }
        }

        // Verify explicit tints (Ocean, Sunset, Forest) and Inherited (`tint == nil`) produce distinct outputs.
        var tintFrames: [ShowcaseTint: [UInt8]] = [:]
        for tint in ShowcaseTint.allCases {
            bridge.update(
                config: SvgShowcaseConfig(scene: .iconsTint, tint: tint),
                stageSize: size,
                cornerRadius: 0
            )
            tintFrames[tint] = try renderStage(bridge, size: size)
        }
        let tints = ShowcaseTint.allCases
        for i in 0 ..< tints.count {
            for j in (i + 1) ..< tints.count {
                let d = diffPixels(tintFrames[tints[i]]!, tintFrames[tints[j]]!)
                XCTAssertGreaterThan(d, 800, "\(tints[i]) and \(tints[j]) tints must visibly recolor currentColor")
            }
        }

        // Verify zoom and fit modes visibly update the rendered vector layout.
        bridge.update(config: SvgShowcaseConfig(scene: .transformsClip, zoom: .compact), stageSize: size, cornerRadius: 0)
        let zoom75 = try renderStage(bridge, size: size)
        bridge.update(config: SvgShowcaseConfig(scene: .transformsClip, zoom: .enlarged), stageSize: size, cornerRadius: 0)
        let zoom125 = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(zoom75, zoom125), 1_000)

        bridge.update(config: SvgShowcaseConfig(scene: .iconsTint, fitMode: .square), stageSize: size, cornerRadius: 0)
        let square = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(frames[.iconsTint]!, square), 1_000)
    }

    @MainActor
    func testRtlMirrorDirectionalFlipsChevronHorizontally() throws {
        let size = CGSize(width: 320, height: 160)
        let bridge = try SvgShowcaseSceneBridge(stageSize: size, cornerRadius: 0)

        // LTR + mirrorDirectional=true -> cyan arrow sits on the left half.
        bridge.update(
            config: SvgShowcaseConfig(scene: .rtlMirroring, tint: .ocean, isRtl: false, mirrorDirectional: true),
            stageSize: size,
            cornerRadius: 0
        )
        let ltr = try renderStage(bridge, size: size)
        let ltrLeft = countCyanDominant(ltr, width: 320, height: 160, xRange: 16 ..< 160)
        let ltrRight = countCyanDominant(ltr, width: 320, height: 160, xRange: 160 ..< 304)
        XCTAssertGreaterThan(ltrLeft, 1_000, "LTR chevron must occupy left half")
        XCTAssertLessThan(ltrRight, 100, "LTR right half must not hold chevron body")

        // RTL + mirrorDirectional=true -> cyan arrow mirrors to the right half.
        bridge.update(
            config: SvgShowcaseConfig(scene: .rtlMirroring, tint: .ocean, isRtl: true, mirrorDirectional: true),
            stageSize: size,
            cornerRadius: 0
        )
        let rtlMirrored = try renderStage(bridge, size: size)
        let rtlLeft = countCyanDominant(rtlMirrored, width: 320, height: 160, xRange: 16 ..< 160)
        let rtlRight = countCyanDominant(rtlMirrored, width: 320, height: 160, xRange: 160 ..< 304)
        XCTAssertGreaterThan(rtlRight, 1_000, "RTL mirrored chevron must flip to right half")
        XCTAssertLessThan(rtlLeft, 100, "RTL mirrored left half must clear")

        // RTL + mirrorDirectional=false -> remains unmirrored on the left half.
        bridge.update(
            config: SvgShowcaseConfig(scene: .rtlMirroring, tint: .ocean, isRtl: true, mirrorDirectional: false),
            stageSize: size,
            cornerRadius: 0
        )
        let rtlUnmirrored = try renderStage(bridge, size: size)
        let unmirroredLeft = countCyanDominant(rtlUnmirrored, width: 320, height: 160, xRange: 16 ..< 160)
        let unmirroredRight = countCyanDominant(rtlUnmirrored, width: 320, height: 160, xRange: 160 ..< 304)
        XCTAssertGreaterThan(unmirroredLeft, 1_000)
        XCTAssertLessThan(unmirroredRight, 100)
    }

    @MainActor
    func testShowcaseViewRendersNonEmptySnapshot() throws {
        var cfg = SvgShowcaseConfig()
        cfg.selectScene(.rtlMirroring)
        XCTAssertTrue(cfg.mirrorDirectional)
        cfg.selectScene(.iconsTint)
        XCTAssertFalse(cfg.mirrorDirectional)

        let renderer = ImageRenderer(
            content: SvgShowcaseView(initialConfig: cfg).frame(width: 740, height: 600)
        )
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertGreaterThan(cg.width, 0)
        XCTAssertGreaterThan(cg.height, 0)
    }

    @MainActor
    func testOverlappingSceneAcquireAndUpdateKeepsBorrowedSceneAndResourcesValidUntilRelease() throws {
        let initialSize = CGSize(width: 64, height: 48)
        let initialConfig = SvgShowcaseConfig(scene: .iconsTint, tint: .ocean, isRtl: true, mirrorDirectional: true)
        let expectedBytes = SvgSceneBuilder.encode(config: initialConfig).bytes
        let bridge = try SvgShowcaseSceneBridge(initialConfig: initialConfig, stageSize: initialSize, cornerRadius: 0)
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: SvgSceneState.pictureResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue),
            "resource_payload must reject calls when activeBorrows == 0"
        )

        try bridge.controller.session.withScene { borrowedScene in
            XCTAssertEqual(bridge.state.activeBorrowCount, 1)
            let initialFrameId = borrowedScene.frameId
            let initialRootRect = try XCTUnwrap(borrowedScene.rect(1))
            XCTAssertEqual(initialRootRect.width, 64, accuracy: 0.01)
            XCTAssertEqual(initialRootRect.height, 48, accuracy: 0.01)

            guard case let .found(_, rawSlice) = bridge.state.resource(SvgSceneState.pictureResourceId) else {
                XCTFail("Expected borrowed svg_picture resource payload")
                return
            }
            let rawLen = Int(rawSlice.len)
            let payloadPtr = try XCTUnwrap(rawSlice.ptr)

            for scene in ShowcaseScene.allCases {
                bridge.update(
                    config: SvgShowcaseConfig(scene: scene, tint: .sunset, isRtl: false),
                    stageSize: CGSize(width: 320, height: 160),
                    cornerRadius: 10
                )
            }

            XCTAssertEqual(bridge.state.activeBorrowCount, 1)
            XCTAssertGreaterThanOrEqual(bridge.state.retiredSceneCount, 1)

            XCTAssertEqual(borrowedScene.frameId, initialFrameId)
            let postUpdateRootRect = try XCTUnwrap(borrowedScene.rect(1))
            XCTAssertEqual(postUpdateRootRect.width, 64, accuracy: 0.01)
            XCTAssertEqual(postUpdateRootRect.height, 48, accuracy: 0.01)
            XCTAssertEqual(borrowedScene.facts.layoutDirection[1], UInt8(nvLayoutDirRtl))
            XCTAssertEqual(Array(UnsafeBufferPointer(start: payloadPtr, count: rawLen)), expectedBytes)

            let (kindAfterUpdates, bytesAfterUpdates) = try bridge.controller.session.resource(
                SvgSceneState.pictureResourceId,
                in: borrowedScene
            )
            XCTAssertEqual(kindAfterUpdates, NvSvgPicture.kind)
            XCTAssertEqual(
                bytesAfterUpdates,
                expectedBytes,
                "session.resource must return the borrowed frame's bytes even after overlapping updates"
            )
        }

        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: SvgSceneState.pictureResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )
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

        let cfg1 = SvgShowcaseConfig(scene: .iconsTint, tint: .ocean)
        let cfg2 = SvgShowcaseConfig(scene: .rtlMirroring, tint: .sunset, isRtl: true, mirrorDirectional: true)
        let bytes1 = SvgSceneBuilder.encode(config: cfg1).bytes
        let bytes2 = SvgSceneBuilder.encode(config: cfg2).bytes
        XCTAssertNotEqual(bytes1, bytes2)

        let bridge = try SvgShowcaseSceneBridge(initialConfig: cfg1, stageSize: CGSize(width: 120, height: 80), cornerRadius: 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: SvgSceneState.pictureResourceId, withOut: false),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )

        let api = SceneRuntime.api.pointee
        let handleBits = UInt(max(1, Int(bridge.controller.surfaceId)))
        let resId = SvgSceneState.pictureResourceId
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

        bridge.state.rebuild(pictureBytes: bytes2, config: cfg2, stageSize: CGSize(width: 320, height: 160))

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
        XCTAssertEqual(resA.bytes, bytes1, "Thread A must read its own S1 picture while Thread B holds S2")
        XCTAssertEqual(resA.releaseStatus, 0)
        XCTAssertEqual(resA.postReleaseStatus, Int32(NV_RUNTIME_INVALID_ARG.rawValue))
        XCTAssertEqual(resB.acquireStatus, 0)
        XCTAssertEqual(resB.payloadStatus, 0)
        XCTAssertEqual(resB.bytes, bytes2, "Thread B must read its own S2 picture after Thread A releases first")
        XCTAssertEqual(resB.releaseStatus, 0)
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(bridge.state.retiredSceneCount, 0)
    }

    @MainActor
    func testZeroAndNegativeStageSizeFallBackToDefaultStageSize() throws {
        let bridge = try SvgShowcaseSceneBridge(stageSize: .zero, cornerRadius: 0)
        try bridge.controller.session.withScene { scene in
            let rootRect = try XCTUnwrap(scene.rect(1))
            XCTAssertEqual(rootRect.width, Float(SvgShowcaseConfig.defaultStageSize.width), accuracy: 0.01)
            XCTAssertEqual(rootRect.height, Float(SvgShowcaseConfig.defaultStageSize.height), accuracy: 0.01)
        }

        let cfg = SvgShowcaseConfig()
        let encoded = SvgSceneBuilder.encode(config: cfg)
        bridge.state.rebuild(pictureBytes: encoded.bytes, config: cfg, stageSize: CGSize(width: -12, height: 0))
        try bridge.controller.session.withScene { scene in
            let rootRect = try XCTUnwrap(scene.rect(1))
            XCTAssertEqual(rootRect.width, Float(SvgShowcaseConfig.defaultStageSize.width), accuracy: 0.01)
            XCTAssertEqual(rootRect.height, Float(SvgShowcaseConfig.defaultStageSize.height), accuracy: 0.01)
        }
    }
}
