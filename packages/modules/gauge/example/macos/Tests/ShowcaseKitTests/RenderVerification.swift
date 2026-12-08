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
    let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    data.withUnsafeMutableBytes { buf in
        let ctx = CGContext(
            data: buf.baseAddress,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        )!
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: w, height: h))
    }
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
    width: Int,
    _ pred: (Int, Int, UInt8, UInt8, UInt8, UInt8) -> Bool
) -> Int {
    var count = 0
    for i in stride(from: 0, to: rgba.count, by: 4) {
        let px = i / 4
        if pred(px % width, px / width, rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]) {
            count += 1
        }
    }
    return count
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

        // 2. Stepping 0% -> 25% -> 50% -> 75% -> 100% strictly increases filled pixel count on Linear & Circular,
        //    with exact 0 fill at p0 (-20°C) and ~25% linear fill ratio at p25 (15°C) proving signed lower bound.
        let isEmerald: (UInt8, UInt8, UInt8, UInt8) -> Bool = { r, g, b, a in
            a > 200 && g > 150 && b > 90 && r < 60
        }
        var linearFillByStep: [GaugeStep: Int] = [:]
        var thermalCircularP50: [UInt8] = []
        var thermalCircularP50Fill = 0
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
                let emeraldFill = countPixelsMatching(rgba, isEmerald)
                if step == .p0 {
                    XCTAssertEqual(emeraldFill, 0, "p0 (-20°C) must paint zero emerald fill pixels for \(style)")
                }
                XCTAssertGreaterThan(emeraldFill, previousFill, "step \(step) must strictly increase fill for \(style)")
                if let prev = prevFrame {
                    XCTAssertGreaterThan(diffPixels(prev, rgba), 100, "step \(step) must mutate \(style) output")
                }
                if style == .linear {
                    linearFillByStep[step] = emeraldFill
                } else if step == .p50 {
                    thermalCircularP50 = rgba
                    thermalCircularP50Fill = emeraldFill
                }
                previousFill = emeraldFill
                prevFrame = rgba
            }
        }
        let p25LinearRatio = Double(try XCTUnwrap(linearFillByStep[.p25])) / Double(try XCTUnwrap(linearFillByStep[.p100]))
        XCTAssertEqual(
            p25LinearRatio,
            0.25,
            accuracy: 0.05,
            "p25 (15°C in -20..120) linear fill ratio must match ~25% rather than 0-clamped 12.5%"
        )

        // 2b. At p50, .percent ("50%") vs .thermal ("50°C") circular gauges share identical arc fill
        //     while rendering distinct centered valueText pixels.
        bridge.update(
            config: GaugeShowcaseConfig(style: .circular, step: .p50, range: .percent, tint: .emerald),
            stageSize: size,
            cornerRadius: 0
        )
        let percentCircularP50 = try renderStage(bridge, size: size)
        let percentCircularP50Fill = countPixelsMatching(percentCircularP50, isEmerald)
        XCTAssertEqual(
            percentCircularP50Fill,
            thermalCircularP50Fill,
            "p50 .percent and .thermal circular gauges must paint identical 50% emerald arc fill"
        )
        XCTAssertGreaterThan(
            diffPixels(percentCircularP50, thermalCircularP50),
            20,
            "p50 .percent (\"50%\") and .thermal (\"50°C\") must render distinct circular valueText pixels"
        )

        // 3. Explicit tints (Ocean, Emerald, Amber) vs Inherited (warm gold ancestor Typography.color) differ cleanly
        //    on both Linear and Circular gauges (circular arc fill + centered valueText both inherit warm gold).
        let isWarmGold: (UInt8, UInt8, UInt8, UInt8) -> Bool = { r, g, b, a in
            a > 200 && r > 220 && g > 180 && b < 60
        }
        var tintFrames: [GaugeTintPreset: [UInt8]] = [:]
        for tint in GaugeTintPreset.allCases {
            bridge.update(
                config: GaugeShowcaseConfig(style: .linear, step: .p75, range: .percent, tint: tint),
                stageSize: size,
                cornerRadius: 0
            )
            tintFrames[tint] = try renderStage(bridge, size: size)
        }
        let inheritedGold = countPixelsMatching(tintFrames[.inherited]!, isWarmGold)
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

        // Circular Inherited vs Ocean: both inherit warm gold valueText in center, and Inherited also paints gold arc.
        bridge.update(
            config: GaugeShowcaseConfig(style: .circular, step: .p75, range: .percent, tint: .inherited),
            stageSize: size,
            cornerRadius: 0
        )
        let circularInherited = try renderStage(bridge, size: size)
        let cx = Double(size.width) * 0.5
        let cy = Double(size.height) * 0.5
        let width = Int(size.width)
        let circularInheritedRingGold = countPixelsMatching(circularInherited, width: width) { x, y, r, g, b, a in
            hypot(Double(x) - cx, Double(y) - cy) >= 46.0 && isWarmGold(r, g, b, a)
        }
        let circularInheritedTextGold = countPixelsMatching(circularInherited, width: width) { x, y, r, g, b, a in
            hypot(Double(x) - cx, Double(y) - cy) < 44.0 && isWarmGold(r, g, b, a)
        }
        XCTAssertGreaterThan(
            circularInheritedRingGold,
            400,
            "Circular Inherited gauge arc fill must inherit warm gold from ancestor Typography.color"
        )
        XCTAssertGreaterThan(
            circularInheritedTextGold,
            30,
            "Circular Inherited gauge centered valueText must inherit warm gold from ancestor Typography.color"
        )

        let circularOcean = styleFrames[.circular]!
        let circularOceanRingGold = countPixelsMatching(circularOcean, width: width) { x, y, r, g, b, a in
            hypot(Double(x) - cx, Double(y) - cy) >= 46.0 && isWarmGold(r, g, b, a)
        }
        let circularOceanTextGold = countPixelsMatching(circularOcean, width: width) { x, y, r, g, b, a in
            hypot(Double(x) - cx, Double(y) - cy) < 44.0 && isWarmGold(r, g, b, a)
        }
        XCTAssertEqual(circularOceanRingGold, 0, "Circular Ocean gauge arc must use explicit Ocean tint, not gold")
        XCTAssertGreaterThan(circularOceanTextGold, 30, "Circular Ocean gauge centered valueText must inherit warm gold")
        XCTAssertGreaterThan(diffPixels(circularOcean, circularInherited), 400)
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
            weak var intermediateSnapshot: AnyObject?
            for (idx, style) in orderedGaugeStyles.enumerated() {
                bridge.update(
                    config: GaugeShowcaseConfig(style: style, step: .p100, range: .thermal, tint: .inherited),
                    stageSize: CGSize(width: 400, height: 200)
                )
                if idx == 0 {
                    intermediateSnapshot = bridge.state.publishedSnapshotForTesting
                    XCTAssertNotNil(intermediateSnapshot)
                }
            }
            XCTAssertNil(
                intermediateSnapshot,
                "Superseded intermediate snapshots must be reclaimed immediately rather than retained unboundedly"
            )
            XCTAssertEqual(borrowed.frameId, initialFrame)
            let decoded = try XCTUnwrap(NvGaugeModel.decode(reader: borrowed, node: 2))
            XCTAssertEqual(decoded.style, .circular)
            XCTAssertEqual(decoded.value, 50.0, accuracy: 1e-4)
        }
        XCTAssertEqual(bridge.state.activeBorrowCountForTesting, 0)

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
