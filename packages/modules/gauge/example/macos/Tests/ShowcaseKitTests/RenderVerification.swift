import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewHost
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
        if abs(Int(a[i]) - Int(b[i])) > 3
            || abs(Int(a[i + 1]) - Int(b[i + 1])) > 3
            || abs(Int(a[i + 2]) - Int(b[i + 2])) > 3
        {
            diff += 1
        }
    }
    return diff
}

private func countPixelsMatching(
    _ rgba: [UInt8],
    _ pred: (UInt8, UInt8, UInt8, UInt8) -> Bool
) -> Int {
    var count = 0
    for i in stride(from: 0, to: rgba.count, by: 4) {
        if pred(rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]) {
            count += 1
        }
    }
    return count
}

@MainActor
private func renderStage(_ bridge: GaugeShowcaseSceneBridge, size: CGSize) throws -> [UInt8] {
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
    func testDomainNormalizationAndStateTransitions() {
        var config = GaugeShowcaseConfig()
        XCTAssertEqual(config.style, .circular)
        XCTAssertEqual(config.step, .p50)
        XCTAssertEqual(config.range, .percent)
        XCTAssertEqual(config.tint, .ocean)
        XCTAssertEqual(config.normalizedFraction, 0.5, accuracy: 1e-6)
        XCTAssertEqual(config.model.valueText, "50%")

        // Custom thermal domain -20..120 °C
        config.toggleRange()
        XCTAssertEqual(config.range, .thermal)
        XCTAssertEqual(config.model.min, -20.0)
        XCTAssertEqual(config.model.max, 120.0)
        XCTAssertEqual(config.model.value, 50.0, accuracy: 1e-4)
        XCTAssertEqual(config.model.valueText, "50°C")
        XCTAssertEqual(config.normalizedFraction, 0.5, accuracy: 1e-6)

        config.step = .p0
        XCTAssertEqual(config.model.value, -20.0, accuracy: 1e-4)
        XCTAssertEqual(config.model.valueText, "-20°C")
        XCTAssertEqual(config.normalizedFraction, 0.0, accuracy: 1e-6)

        config.step = .p100
        XCTAssertEqual(config.model.value, 120.0, accuracy: 1e-4)
        XCTAssertEqual(config.model.valueText, "120°C")
        XCTAssertEqual(config.normalizedFraction, 1.0, accuracy: 1e-6)

        // Cycle all 4 styles
        for expected in orderedGaugeStyles.dropFirst() {
            config.cycleStyle()
            XCTAssertEqual(config.style, expected)
        }
        config.cycleStyle()
        XCTAssertEqual(config.style, .circular)
    }

    @MainActor
    func testAllFourStylesValueStepsRangeAndTintsRenderDistinctPixels() throws {
        let size = CGSize(width: 320, height: 160)
        let bridge = try GaugeShowcaseSceneBridge(stageSize: size, cornerRadius: 0)

        // 1. All 4 styles render non-blank gauge pixels; Circular vs Linear are visually distinct.
        var styleFrames: [NvGaugeTables.Values.GaugeStyle: [UInt8]] = [:]
        for style in orderedGaugeStyles {
            bridge.update(
                config: GaugeShowcaseConfig(style: style, step: .p75, range: .percent, tint: .ocean),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            let cyanFill = countPixelsMatching(rgba) { r, g, b, a in
                a > 200 && b > 180 && g > 140 && r < 100
            }
            XCTAssertGreaterThan(cyanFill, 200, "style \(style) must paint Ocean cyan fill pixels")
            styleFrames[style] = rgba
        }
        XCTAssertGreaterThan(diffPixels(styleFrames[.circular]!, styleFrames[.linear]!), 1_000)
        XCTAssertGreaterThan(diffPixels(styleFrames[.circularCapacity]!, styleFrames[.linearCapacity]!), 1_000)

        // 2. Stepping 0% -> 25% -> 50% -> 75% -> 100% strictly increases filled pixel count on Linear & Circular.
        for style in [NvGaugeTables.Values.GaugeStyle.linear, .circular] {
            var previousFill = -1
            var prevFrame: [UInt8]?
            for step in GaugeStep.allCases {
                bridge.update(
                    config: GaugeShowcaseConfig(style: style, step: step, range: .thermal, tint: .emerald),
                    stageSize: size,
                    cornerRadius: 0
                )
                let rgba = try renderStage(bridge, size: size)
                let emeraldFill = countPixelsMatching(rgba) { r, g, b, a in
                    a > 200 && g > 150 && b > 90 && r < 60
                }
                XCTAssertGreaterThan(emeraldFill, previousFill, "step \(step) must strictly increase fill for \(style)")
                if let prev = prevFrame {
                    XCTAssertGreaterThan(diffPixels(prev, rgba), 100, "step \(step) must mutate \(style) output")
                }
                previousFill = emeraldFill
                prevFrame = rgba
            }
        }

        // 3. Explicit tints (Ocean, Emerald, Amber) vs Inherited (warm gold ancestor Typography.color) differ cleanly.
        var tintFrames: [GaugeTintPreset: [UInt8]] = [:]
        for tint in GaugeTintPreset.allCases {
            bridge.update(
                config: GaugeShowcaseConfig(style: .linear, step: .p75, range: .percent, tint: tint),
                stageSize: size,
                cornerRadius: 0
            )
            tintFrames[tint] = try renderStage(bridge, size: size)
        }
        let inheritedGold = countPixelsMatching(tintFrames[.inherited]!) { r, g, b, a in
            a > 200 && r > 220 && g > 180 && b < 60
        }
        XCTAssertGreaterThan(inheritedGold, 500, "Inherited tint must render warm gold from ancestor Typography.color")
        let amberOrange = countPixelsMatching(tintFrames[.amber]!) { r, g, b, a in
            a > 200 && r > 220 && g > 90 && g < 150 && b < 60
        }
        XCTAssertGreaterThan(amberOrange, 500, "Amber tint must render explicit orange fill")

        let allTints = GaugeTintPreset.allCases
        for i in 0 ..< allTints.count {
            for j in (i + 1) ..< allTints.count {
                XCTAssertGreaterThan(
                    diffPixels(tintFrames[allTints[i]]!, tintFrames[allTints[j]]!),
                    400,
                    "\(allTints[i]) and \(allTints[j]) must produce distinct pixels"
                )
            }
        }
    }

    @MainActor
    func testNativeSwiftUIGaugeViewRendersDistinctOutputsAcrossAllFourStyles() throws {
        let size = CGSize(width: 240, height: 100)
        var frames: [NvGaugeTables.Values.GaugeStyle: [UInt8]] = [:]

        for style in orderedGaugeStyles {
            let cfg = GaugeShowcaseConfig(style: style, step: .p75, range: .thermal, tint: .amber)
            let view = ZStack {
                Color.black
                NvGaugeView(
                    model: cfg.model,
                    density: style == .linearCapacity ? .standard : .accessory
                )
                .frame(width: style.isCircular ? 72 : 180)
            }
            .frame(width: size.width, height: size.height)

            let renderer = ImageRenderer(content: view)
            renderer.scale = 1.0
            let cg = try XCTUnwrap(renderer.cgImage, "NvGaugeView must render for \(style)")
            let rgba = rgbaBuffer(of: cg)
            let lit = countPixelsMatching(rgba) { r, g, b, a in a > 200 && (r > 25 || g > 25 || b > 25) }
            XCTAssertGreaterThan(lit, 100, "NvGaugeView \(style) must paint non-blank pixels")
            frames[style] = rgba
        }

        XCTAssertGreaterThan(diffPixels(frames[.circular]!, frames[.circularCapacity]!), 30)
        XCTAssertGreaterThan(diffPixels(frames[.linear]!, frames[.linearCapacity]!), 50)
        XCTAssertGreaterThan(diffPixels(frames[.circular]!, frames[.linear]!), 200)
    }

    @MainActor
    func testOverlappingBorrowsRetainSnapshotSafelyAndShowcaseViewRenders() throws {
        let bridge = try GaugeShowcaseSceneBridge(stageSize: CGSize(width: 320, height: 160), cornerRadius: 0)
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)

        try bridge.controller.session.withScene { borrowed in
            XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 1)
            let initialFrame = borrowed.frameId
            for style in orderedGaugeStyles {
                bridge.update(
                    config: GaugeShowcaseConfig(style: style, step: .p100, range: .thermal, tint: .inherited),
                    stageSize: CGSize(width: 400, height: 200)
                )
            }
            XCTAssertGreaterThanOrEqual(bridge.state.retiredSnapshotCountForTesting, 1)
            XCTAssertEqual(borrowed.frameId, initialFrame)
            let decoded = try XCTUnwrap(NvGaugeModel.decode(reader: borrowed, node: 2))
            XCTAssertEqual(decoded.style, .circular)
            XCTAssertEqual(decoded.value, 50.0, accuracy: 1e-4)
        }
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)
        XCTAssertEqual(bridge.state.retiredSnapshotCountForTesting, 0)

        let viewRenderer = ImageRenderer(
            content: GaugeShowcaseView(initialConfig: GaugeShowcaseConfig(style: .circular, step: .p75, range: .thermal, tint: .emerald))
                .frame(width: 740, height: 560)
        )
        viewRenderer.scale = 1.0
        let cg = try XCTUnwrap(viewRenderer.cgImage)
        XCTAssertGreaterThan(cg.width, 0)
        XCTAssertGreaterThan(cg.height, 0)
    }
}
