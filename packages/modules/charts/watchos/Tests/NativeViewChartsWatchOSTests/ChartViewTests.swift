import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewChartsWatchOS
import NativeViewHost
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest

private func encodeSpecBytes(
    kind: NvChartKind,
    flags: UInt32 = 0,
    opCount: UInt32,
    bodyBuilder: (inout [UInt32]) -> Void
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(NvAxisScale.linear.rawValue),
        UInt32(NvAxisFormat.number.rawValue),
        UInt32(NvTreemapWeighting.sqrt.rawValue),
        Float(0).bitPattern,
        Float(100).bitPattern,
    ]
    bodyBuilder(&body)
    let bodyBytes = nvPackU32Words(body)
    var hasher = Xxh64Hasher(seed: 0)
    hasher.update(bodyBytes)
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return nvPackU32Words(words)
}

final class NvChartStandaloneTests: XCTestCase {
    @MainActor
    func testStandaloneNvChartRendersFromSpecAndFlatBytes() throws {
        let barBytes = encodeSpecBytes(kind: .bar, flags: NvChartSpecModel.flagShowAxes, opCount: 3) { b in
            b.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]); nvEncodeStrWords(&b, "CPU")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(80).bitPattern]); nvEncodeStrWords(&b, "A")
            b.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(40).bitPattern]); nvEncodeStrWords(&b, "B")
        }
        let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: barBytes))

        let rendererFromSpec = ImageRenderer(
            content: NvChart(spec: spec, palette: .defaultDark, title: "CPU").frame(width: 160, height: 100)
        )
        rendererFromSpec.scale = 1
        let cgFromSpec = try XCTUnwrap(rendererFromSpec.cgImage)
        XCTAssertGreaterThan(
            nvCountPixels(cgFromSpec) { r, g, b, a in a > 200 && b > 180 && g > 120 },
            200,
            "Standalone NvChart(spec:) must paint series0 cyan bars"
        )

        let rendererFromBytes = ImageRenderer(
            content: NvChart(specBytes: barBytes, palette: .defaultLight, cornerRadius: 12).frame(width: 160, height: 100)
        )
        rendererFromBytes.scale = 1
        let cgFromBytes = try XCTUnwrap(rendererFromBytes.cgImage)
        XCTAssertGreaterThan(
            nvCountPixels(cgFromBytes) { r, g, b, a in a > 200 && r > 240 && g > 240 && b > 240 },
            1000,
            "Standalone NvChart(specBytes:) must apply light palette background"
        )
        XCTAssertEqual(
            nvCountPixels(cgFromBytes, in: CGRect(x: 0, y: 0, width: 2, height: 2)) { _, _, _, a in a > 0 },
            0,
            "cornerRadius clips outer corners"
        )

        var badBytes = barBytes
        badBytes[4] ^= 0xFF
        let badView = NvChart(specBytes: badBytes)
        XCTAssertNil(badView.model)
        let badRenderer = ImageRenderer(content: badView.frame(width: 80, height: 40))
        badRenderer.scale = 1
        let badCg = try XCTUnwrap(badRenderer.cgImage)
        XCTAssertEqual(nvCountPixels(badCg) { _, _, _, a in a > 0 }, 0)
    }

    func testStandaloneNvChartHitTestsTreemapAndHeatmapSelection() throws {
        let hmBytes = encodeSpecBytes(kind: .heatmap, opCount: 4) { b in
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 0, 0]); nvEncodeStrWords(&b, "1")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 1, Float(2).bitPattern, 1, 0]); nvEncodeStrWords(&b, "2")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 1, 0, Float(3).bitPattern, 2, 0]); nvEncodeStrWords(&b, "3")
            b.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 1, 1, Float(4).bitPattern, 4, 0]); nvEncodeStrWords(&b, "4")
        }
        let hmSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: hmBytes))
        let frame = NvChartLayout.computeChartFrame(spec: hmSpec, width: 200, height: 120)
        let layout = NvChartLayout.computeHeatmapLayout(spec: hmSpec, plot: frame.plot)
        let cell01 = try XCTUnwrap(layout.cells.first { $0.row == 0 && $0.col == 1 })

        final class Box: @unchecked Sendable { var selected: NvChartSelection? }
        let box = Box()
        let view = NvChart(spec: hmSpec, ariaLabel: "Latency matrix") { sel in
            box.selected = sel
        }
        XCTAssertEqual(view.resolvedAccessibilityLabel, "Latency matrix")

        let hit = view.handleTap(
            at: CGPoint(x: cell01.x + cell01.w * 0.5, y: cell01.y + cell01.h * 0.5),
            in: CGSize(width: 200, height: 120)
        )
        XCTAssertEqual(hit, NvChartSelection(groupIdx: 0, itemIdx: 1))
        XCTAssertEqual(box.selected, NvChartSelection(groupIdx: 0, itemIdx: 1))

        let miss = view.handleTap(at: CGPoint(x: -5, y: -5), in: CGSize(width: 200, height: 120))
        XCTAssertNil(miss)
    }
}
