import CNvAbi
import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewChartsWatchOS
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
private func renderStage(_ bridge: ChartsShowcaseSceneBridge, size: CGSize) throws -> [UInt8] {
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
    func testAllSevenKindsEncodeValidSpecsAndPalettesDecodeCleanly() throws {
        for preset in ChartPalettePreset.allCases {
            let bytes = ChartSpecEncoder.encodePalette(preset.palette)
            XCTAssertEqual(bytes.count, NvChartPalette.byteCount)
            let decoded = try XCTUnwrap(NvChartPalette.decode(bytes: bytes))
            XCTAssertEqual(decoded, preset.palette)
        }

        for kind in orderedChartKinds {
            for scale in NvAxisScale.allCases {
                for rev: UInt32 in [0, 1, 2] {
                    let params = ChartSpecParams(kind: kind, yScale: scale, revision: rev)
                    let (bytes, metrics) = ChartSpecEncoder.encodeSpec(params: params)
                    XCTAssertEqual(bytes.count, metrics.byteCount)
                    XCTAssertGreaterThan(metrics.opCount, 0)
                    XCTAssertGreaterThan(metrics.pointCount, 0)
                    let spec = try XCTUnwrap(
                        NvChartSpecModel.decode(bytes: bytes),
                        "kind=\(kind) scale=\(scale) rev=\(rev) must decode"
                    )
                    XCTAssertEqual(spec.kind, kind)
                    XCTAssertEqual(spec.yScale, scale)
                }
            }
        }
    }

    @MainActor
    func testAllSevenKindsProduceNonBlankPairwiseDistinctPixelsThroughPaintComponent() throws {
        let size = CGSize(width: 480, height: 220)
        let bridge = try ChartsShowcaseSceneBridge(stageSize: size, cornerRadius: 0)
        var frames: [NvChartKind: [UInt8]] = [:]

        for kind in orderedChartKinds {
            bridge.update(
                config: ChartsShowcaseConfig(kind: kind, yScale: .linear, palette: .dark, revision: 0),
                stageSize: size,
                cornerRadius: 0
            )
            let rgba = try renderStage(bridge, size: size)
            let nonBg = countPixelsMatching(rgba) { r, g, b, a in
                a > 200 && (abs(Int(r) - 9) > 14 || abs(Int(g) - 9) > 14 || abs(Int(b) - 11) > 14)
            }
            XCTAssertGreaterThan(nonBg, 400, "kind \(kind) must paint non-background data pixels")
            frames[kind] = rgba
        }

        for i in 0 ..< orderedChartKinds.count {
            for j in (i + 1) ..< orderedChartKinds.count {
                let a = orderedChartKinds[i]
                let b = orderedChartKinds[j]
                let d = diffPixels(frames[a]!, frames[b]!)
                XCTAssertGreaterThan(d, 400, "\(a) and \(b) must produce visually distinct renders")
            }
        }
    }

    @MainActor
    func testPaletteScaleAndLiveDataUpdateMutateRenderedPixels() throws {
        let size = CGSize(width: 480, height: 220)
        let bridge = try ChartsShowcaseSceneBridge(
            initialConfig: ChartsShowcaseConfig(kind: .line, yScale: .linear, palette: .dark, revision: 0),
            stageSize: size,
            cornerRadius: 0
        )
        let darkLine = try renderStage(bridge, size: size)

        // Palette switch -> Light (bright white background)
        bridge.update(
            config: ChartsShowcaseConfig(kind: .line, yScale: .linear, palette: .light, revision: 0),
            stageSize: size,
            cornerRadius: 0
        )
        let lightLine = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(darkLine, lightLine), 50_000)
        let brightWhite = countPixelsMatching(lightLine) { r, g, b, a in a > 220 && r > 240 && g > 240 && b > 240 }
        XCTAssertGreaterThan(brightWhite, 40_000, "Light palette must paint bright white background")

        // Palette switch -> Ocean (deep navy background)
        bridge.update(
            config: ChartsShowcaseConfig(kind: .line, yScale: .linear, palette: .ocean, revision: 0),
            stageSize: size,
            cornerRadius: 0
        )
        let oceanLine = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(darkLine, oceanLine), 40_000)
        XCTAssertGreaterThan(diffPixels(lightLine, oceanLine), 50_000)

        // Scale switch -> Log10 on Line chart
        bridge.update(
            config: ChartsShowcaseConfig(kind: .line, yScale: .log10, palette: .dark, revision: 0),
            stageSize: size,
            cornerRadius: 0
        )
        let log10Line = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(darkLine, log10Line), 400, "Log10 scale must visibly alter Line chart geometry")

        // Live data update -> revision 1
        bridge.update(
            config: ChartsShowcaseConfig(kind: .line, yScale: .linear, palette: .dark, revision: 1),
            stageSize: size,
            cornerRadius: 0
        )
        let updatedLine = try renderStage(bridge, size: size)
        XCTAssertGreaterThan(diffPixels(darkLine, updatedLine), 300, "Live data revision bump must visibly alter Line chart")
    }

    @MainActor
    func testSwiftChartsNativeViewRendersAcrossAllSevenKinds() throws {
        let size = CGSize(width: 440, height: 220)
        var frames: [NvChartKind: [UInt8]] = [:]
        for kind in orderedChartKinds {
            let (specBytes, _) = ChartSpecEncoder.encodeSpec(params: ChartSpecParams(kind: kind))
            let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: specBytes))
            let model = NvChartModel(
                spec: spec,
                palette: ChartPalettePreset.ocean.palette,
                title: kind.showcaseTitle,
                ariaLabel: kind.showcaseTitle
            )
            let view = NvChartView(model: model)
                .padding(8)
                .background(Color.black)
                .frame(width: size.width, height: size.height)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1.0
            let cg = try XCTUnwrap(renderer.cgImage, "NvChartView must render for \(kind)")
            let rgba = rgbaBuffer(of: cg)
            let colored = countPixelsMatching(rgba) { r, g, b, a in a > 200 && (r > 20 || g > 20 || b > 20) }
            XCTAssertGreaterThan(colored, 200, "NvChartView for \(kind) must paint visible pixels")
            frames[kind] = rgba
        }

        for i in 0 ..< orderedChartKinds.count {
            for j in (i + 1) ..< orderedChartKinds.count {
                let a = orderedChartKinds[i]
                let b = orderedChartKinds[j]
                let d = diffPixels(frames[a]!, frames[b]!)
                XCTAssertGreaterThan(d, 200, "NvChartView \(a) and \(b) must produce visually distinct renders")
            }
        }
    }

    @MainActor
    func testStateTransitionsOverlappingBorrowsAndShowcaseViewSnapshot() throws {
        var config = ChartsShowcaseConfig()
        XCTAssertEqual(config.kind, .line)
        XCTAssertEqual(config.yScale, .linear)
        XCTAssertEqual(config.revision, 0)

        for expected in orderedChartKinds.dropFirst() {
            config.cycleKind()
            XCTAssertEqual(config.kind, expected)
        }
        config.cycleKind()
        XCTAssertEqual(config.kind, .line)

        config.selected = NvChartSelection(groupIdx: 1, itemIdx: 2)
        config.selectKind(.bar)
        XCTAssertEqual(config.kind, .bar)
        XCTAssertNil(config.selected, "Switching chart kind must clear stale selection")
        config.selectKind(.line)

        config.toggleScale()
        XCTAssertEqual(config.yScale, .log10)
        config.toggleScale()
        XCTAssertEqual(config.yScale, .linear)

        config.stepData()
        XCTAssertEqual(config.revision, 1)
        config.resetData()
        XCTAssertEqual(config.revision, 0)

        // Verify overlapping acquire/update keeps borrowed scene & resources pinned until release
        // while immediately releasing intermediate superseded snapshots.
        let bridge = try ChartsShowcaseSceneBridge(stageSize: CGSize(width: 320, height: 180), cornerRadius: 0)
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
        XCTAssertEqual(
            SceneRuntime.resourcePayloadStatus(surfaceId: bridge.controller.surfaceId, id: ChartsSceneState.specResourceId),
            Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        )

        let (initialSpecBytes, _) = ChartSpecEncoder.encodeSpec(params: ChartSpecParams(kind: .line, revision: 0))
        try bridge.controller.session.withScene { borrowed in
            XCTAssertEqual(bridge.state.activeBorrowCount, 1)
            let frame0 = borrowed.frameId
            weak var intermediateSnapshot: AnyObject?
            for (idx, kind) in orderedChartKinds.enumerated() {
                bridge.update(
                    config: ChartsShowcaseConfig(kind: kind, palette: .ocean, revision: 2),
                    stageSize: CGSize(width: 480, height: 220)
                )
                if idx == 0 {
                    intermediateSnapshot = bridge.state.publishedScene
                    XCTAssertNotNil(intermediateSnapshot)
                }
            }
            XCTAssertNil(
                intermediateSnapshot,
                "Superseded intermediate snapshots must be reclaimed immediately rather than retained unboundedly"
            )
            XCTAssertEqual(borrowed.frameId, frame0)
            let (resKind, resBytes) = try bridge.controller.session.resource(
                ChartsSceneState.specResourceId,
                in: borrowed
            )
            XCTAssertEqual(resKind, NvChartsTables.Chart.specResourceKind)
            XCTAssertEqual(resBytes, initialSpecBytes)
        }
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)

        let viewRenderer = ImageRenderer(
            content: ChartsShowcaseView(initialConfig: ChartsShowcaseConfig(kind: .bar, palette: .ocean))
                .frame(width: 780, height: 600)
        )
        viewRenderer.scale = 1.0
        let cg = try XCTUnwrap(viewRenderer.cgImage)
        XCTAssertGreaterThan(cg.width, 0)
        XCTAssertGreaterThan(cg.height, 0)
    }
}
