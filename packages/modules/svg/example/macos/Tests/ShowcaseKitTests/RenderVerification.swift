import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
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
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)
        XCTAssertEqual(
            bridge.rawResourcePayloadStatusForTesting(id: SvgSceneState.pictureResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue),
            "resource_payload must reject calls when activeBorrows == 0"
        )

        try bridge.controller.session.withScene { borrowedScene in
            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            let initialFrameId = borrowedScene.frameId
            let initialRootRect = try XCTUnwrap(borrowedScene.rect(1))
            XCTAssertEqual(initialRootRect.width, 64, accuracy: 0.01)
            XCTAssertEqual(initialRootRect.height, 48, accuracy: 0.01)

            guard case .found(_, let rawPtr, let rawLen) = bridge.state.resourcePayload(id: SvgSceneState.pictureResourceId) else {
                XCTFail("Expected borrowed svg_picture resource payload")
                return
            }
            let payloadPtr = try XCTUnwrap(rawPtr)

            for scene in ShowcaseScene.allCases {
                bridge.update(
                    config: SvgShowcaseConfig(scene: scene, tint: .sunset, isRtl: false),
                    stageSize: CGSize(width: 320, height: 160),
                    cornerRadius: 10
                )
            }

            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            XCTAssertGreaterThanOrEqual(bridge.state.retiredSnapshotCountForTesting, 1)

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

        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)
        XCTAssertEqual(
            bridge.rawResourcePayloadStatusForTesting(id: SvgSceneState.pictureResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )
    }
}
