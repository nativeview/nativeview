import Foundation
import NativeViewHost
import XCTest
@testable import NativeViewChartsApple
#if canImport(SwiftUI) && canImport(Charts)
import SwiftUI
#endif
#if canImport(Accessibility)
import Accessibility
#endif

private func appendStrWordsH(_ text: String, to out: inout [UInt32]) {
    let utf8 = Array(text.utf8)
    out.append(UInt32(utf8.count))
    let paddedLen = ((utf8.count + 3) >> 2) * 4
    var i = 0
    while i < paddedLen {
        let b0 = i < utf8.count ? UInt32(utf8[i]) : 0
        let b1 = (i + 1) < utf8.count ? UInt32(utf8[i + 1]) : 0
        let b2 = (i + 2) < utf8.count ? UInt32(utf8[i + 2]) : 0
        let b3 = (i + 3) < utf8.count ? UInt32(utf8[i + 3]) : 0
        out.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
        i += 4
    }
}

private func wordsToBytesH(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        let le = w.littleEndian
        withUnsafeBytes(of: le) { out.append(contentsOf: $0) }
    }
    return out
}

private func encodeSpecH(
    kind: NvChartKind = .line,
    flags: UInt32 = 0,
    yScale: NvAxisScale = .linear,
    yFormat: NvAxisFormat = .auto,
    weighting: NvTreemapWeighting = .sqrt,
    yMin: Float = 0,
    yMax: Float = 0,
    opCount: UInt32,
    opWords: [UInt32]
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(yScale.rawValue),
        UInt32(yFormat.rawValue),
        UInt32(weighting.rawValue),
        yMin.bitPattern,
        yMax.bitPattern,
    ]
    body.append(contentsOf: opWords)
    var hasher = Xxh64Hasher(seed: 0)
    for w in body { hasher.update(u32: w) }
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return wordsToBytesH(words)
}

final class NvChartsAppleHardeningTests: XCTestCase {
    func testPinnedRustParityVectorAndPalette() throws {
        // Exact canonical words emitted by Rust `ChartSpec::write_words` + `ChartPalette::write_words`
        // (`packages/modules/charts/src/tests.rs::parity_vector_rust_emitted_bytes_and_hash_are_pinned`).
        let expectedHash: UInt64 = 0xfbfa_aff0_5e19_f1f4
        let rustSpecWords: [UInt32] = [
            0x0000_000c, 0x5e19_f1f4, 0xfbfa_aff0, 0x0000_0002, 0x0000_003e, 0x0000_0000, 0x0000_0002,
            0x0000_0001, 0x0000_0000, 0x42c8_0000, 0x0000_0001, 0x0000_0002, 0x0000_0000, 0x0000_0003,
            0x006e_6f4d, 0x0000_0001, 0x0000_0003, 0x0000_0000, 0x0000_0003, 0x0074_6350, 0x0000_0001,
            0x0000_0000, 0x0000_0000, 0x0000_0002, 0x0000_3151, 0x0000_0001, 0x0000_0000, 0x0000_0001,
            0x0000_0002, 0x0000_3251, 0x0000_0001, 0x0000_0001, 0x0000_0000, 0x0000_0002, 0x0000_3052,
            0x0000_0002, 0x0000_0000, 0x0000_0000, 0x0000_0003, 0x0000_0003, 0x002b_324c, 0x0000_0003,
            0x0000_0000, 0x0000_0000, 0x41cc_0000, 0x0000_0001, 0x0000_0041, 0x0000_0003, 0x0000_0000,
            0x3f80_0000, 0x42a4_0000, 0x0000_0004, 0x6b61_6550, 0x0000_0004, 0x0000_0001, 0x42a0_0000,
            0x0000_000d, 0x0000_0001, 0x0000_0003, 0x004f_4c53, 0x0000_0005, 0x0000_0000, 0x0000_0001,
            0x0000_0000, 0x0000_0004, 0x6572_6f43, 0x0000_0006, 0x0000_0000, 0x4244_0000, 0x0000_0002,
            0x0000_0001, 0x0000_0006, 0x7261_6863, 0x0000_7374, 0x0000_0002, 0x0000_324c, 0x0000_0007,
            0x0000_0000, 0x0000_0001, 0x4040_0000, 0x0000_0003, 0x0000_0000, 0x0000_0002, 0x0000_4b4f,
        ]
        let rustPalWords: [UInt32] = [
            0xffff_ffff, 0xfff5_f4f4, 0x1e1b_1818, 0xff7a_7171, 0xff1b_1818, 0xff5b_5252, 0xffc7_8402,
            0xff09_53b4, 0xffc7_8402, 0xff69_9605, 0xff09_53b4, 0xffed_3a7c, 0xff48_1de1, 0xff69_5547,
        ]

        let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: wordsToBytesH(rustSpecWords)))
        XCTAssertEqual(spec.contentHash, expectedHash)
        XCTAssertEqual(spec.kind, .line)
        XCTAssertFalse(spec.horizontal)
        XCTAssertTrue(spec.showGrid && spec.showAxes && spec.showLegend)
        XCTAssertEqual(spec.yScale, .linear)
        XCTAssertEqual(spec.yFormat, .percent)
        XCTAssertEqual(spec.weighting, .sqrt)
        XCTAssertEqual(spec.yMin, 0)
        XCTAssertEqual(spec.yMax, 100)
        XCTAssertEqual(spec.xTitle, "Mon")
        XCTAssertEqual(spec.yTitle, "Pct")
        XCTAssertEqual(spec.xLabels, ["Q1", "Q2"])
        XCTAssertEqual(spec.yLabels, ["R0"])
        XCTAssertEqual(spec.series.count, 1)
        XCTAssertEqual(spec.series[0].name, "L2+")
        XCTAssertEqual(spec.series[0].colorSlot, .series0)
        XCTAssertTrue(spec.series[0].areaFill && spec.series[0].dashed)
        XCTAssertEqual(spec.series[0].points.count, 2)
        XCTAssertEqual(spec.series[0].points[0], NvChartPoint(x: 0, y: 25.5, label: "A"))
        XCTAssertEqual(spec.series[0].points[1], NvChartPoint(x: 1, y: 82, label: "Peak"))
        XCTAssertEqual(spec.referenceLines, [
            NvChartReferenceLine(axis: NvChartSpecModel.axisY, value: 80, colorSlot: .threshold, dashed: true, label: "SLO"),
        ])
        XCTAssertEqual(spec.treemapGroups.count, 1)
        XCTAssertEqual(spec.treemapGroups[0].label, "Core")
        XCTAssertEqual(spec.treemapGroups[0].colorSlot, .series1)
        XCTAssertEqual(spec.treemapGroups[0].items, [
            NvChartTreemapItem(label: "charts", detail: "L2", weight: 49, colorSlot: .series2, hatched: true),
        ])
        XCTAssertEqual(spec.heatmapCells, [
            NvChartHeatmapCell(row: 0, col: 1, value: 3, colorSlot: .series3, label: "OK"),
        ])

        let pal = try XCTUnwrap(NvChartPalette.decode(bytes: wordsToBytesH(rustPalWords)))
        XCTAssertEqual(pal, .defaultLight)
    }

    func testRejectsAllSeventeenOpViolationsAndMalformedWireCases() {
        let one = Float(1).bitPattern
        let badOps: [[UInt32]] = [
            [1, 4, 0, 0],                                                   // AxisLabel: axis > 3
            [1, NvChartSpecModel.axisX, NvChartSpecModel.maxAxisLabels, 0], // AxisLabel: idx >= 4096
            [2, NvChartSpecModel.maxChartSeries, 0, 0, 0],                 // SeriesMeta: series_idx >= 256
            [2, 0, NvChartSpecModel.colorSlotCount, 0, 0],                 // SeriesMeta: color_slot >= 14
            [2, 0, 0, 1 << 4, 0],                                           // SeriesMeta: flags & ~0b11 != 0
            [3, NvChartSpecModel.maxChartSeries, 0, one, 0],               // DataPoint: series_idx >= 256
            [4, 2, one, 0, 0, 0],                                           // ReferenceLine: axis > 1
            [4, NvChartSpecModel.axisY, one, NvChartSpecModel.colorSlotCount, 0, 0], // ReferenceLine: slot >= 14
            [4, NvChartSpecModel.axisY, one, 0, 1 << 3, 0],                // ReferenceLine: flags & ~0b1 != 0
            [5, NvChartSpecModel.maxTreemapGroups, 0, 0, 0],               // TreemapGroup: group_idx >= 256
            [5, 0, 0, 1, 0],                                                // TreemapGroup: flags != 0
            [6, NvChartSpecModel.maxTreemapGroups, one, 0, 0, 0, 0],       // TreemapTile: group_idx >= 256
            [6, 0, one, 0, 1 << 2, 0, 0],                                   // TreemapTile: flags & ~0b1 != 0
            [7, NvChartSpecModel.maxHeatmapDim, 0, one, 0, 0, 0],          // HeatmapCell: row >= 1024
            [7, 0, UInt32.max, one, 0, 0, 0],                               // HeatmapCell: col >= 1024 (OOM/overflow)
            [7, 0, 0, one, 99, 0, 0],                                       // HeatmapCell: color_slot >= 14
            [7, 0, 0, one, 0, 1, 0],                                        // HeatmapCell: flags != 0
        ]
        for (idx, op) in badOps.enumerated() {
            let bytes = encodeSpecH(kind: .line, opCount: 1, opWords: op)
            XCTAssertNil(NvChartSpecModel.decode(bytes: bytes), "bad op #\(idx) must be rejected")
        }

        // Invalid UTF-8 StrSlice & non-zero padding (signed with valid hash)
        let badUtf8: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0, 2, 0x0000_FEFF]
        XCTAssertNil(NvChartSpecModel.decode(bytes: encodeSpecH(opCount: 1, opWords: badUtf8)))
        let badPad: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0, 2, 0x0001_6B6F]
        XCTAssertNil(NvChartSpecModel.decode(bytes: encodeSpecH(opCount: 1, opWords: badPad)))

        // Every unaligned byte truncation & 1..4 trailing bytes
        var validOps: [UInt32] = [NvChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0]
        appendStrWordsH("ok", to: &validOps)
        let valid = encodeSpecH(opCount: 1, opWords: validOps)
        XCTAssertNotNil(NvChartSpecModel.decode(bytes: valid))
        for cut in 0..<valid.count {
            XCTAssertNil(NvChartSpecModel.decode(bytes: Array(valid.prefix(cut))), "cut \(cut)")
        }
        for extra in 1...4 {
            XCTAssertNil(NvChartSpecModel.decode(bytes: valid + Array(repeating: 0, count: extra)))
        }
    }

    func testEdgeCaseDomainsFormattingAndLog10() throws {
        // Constant negative series: lo < hi, includes -25
        var negOps: [UInt32] = [
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(-25).bitPattern, 0,
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(-25).bitPattern, 0,
        ]
        let negSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecH(kind: .line, opCount: 2, opWords: negOps)))
        let negDom = NvChartLayout.valueDomain(for: negSpec)
        XCTAssertLessThan(negDom.lowerBound, -25)
        XCTAssertGreaterThan(negDom.upperBound, -25)
        negOps.removeAll()

        // Sub-unit log10 (0.001..0.5) ignores <= 0 points
        let logOps: [UInt32] = [
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(-5).bitPattern, 0,
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(0).bitPattern, 0,
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(2).bitPattern, Float(0.001).bitPattern, 0,
            NvChartSpecOpcode.dataPoint.rawValue, 0, Float(3).bitPattern, Float(0.5).bitPattern, 0,
        ]
        let logSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecH(kind: .line, yScale: .log10, opCount: 4, opWords: logOps)))
        let logDom = NvChartLayout.valueDomain(for: logSpec)
        XCTAssertEqual(logDom.lowerBound, 0.001, accuracy: 1e-6)
        XCTAssertEqual(logDom.upperBound, 0.5, accuracy: 1e-6)

        // Inverted forced bounds (yMin > yMax) are swapped cleanly
        let invFlags = NvChartSpecModel.flagHasYMin | NvChartSpecModel.flagHasYMax
        let invSpec = try XCTUnwrap(NvChartSpecModel.decode(bytes: encodeSpecH(
            kind: .line, flags: invFlags, yMin: 100, yMax: 10, opCount: 0, opWords: []
        )))
        let invDom = NvChartLayout.valueDomain(for: invSpec)
        XCTAssertEqual(invDom.lowerBound, 10, accuracy: 1e-6)
        XCTAssertEqual(invDom.upperBound, 100, accuracy: 1e-6)

        // Extreme values >= 9e18 & Float.greatestFiniteMagnitude never crash Int64 rounding
        let bigNum = NvAxisFormat.number.format(1.0e20)
        XCTAssertTrue(bigNum.contains("e+") || bigNum.contains("e"), "got \(bigNum)")
        let bigMax = NvAxisFormat.durationNs.format(Double(Float.greatestFiniteMagnitude))
        XCTAssertFalse(bigMax.isEmpty)
        let smallNum = NvAxisFormat.number.format(0.001)
        XCTAssertEqual(smallNum, "0.001")
    }

    #if canImport(SwiftUI) && canImport(Charts)
    @MainActor
    func testSwiftUIViewsEvaluateAllSevenKindsAndAXDescriptorRanges() throws {
        // Build models for all 7 kinds (including duplicate series names, horizontal=true on line,
        // axisX reference line on vertical bar, and log10 stacked bar with <= 0 values).
        let kinds = NvChartKind.allCases
        for kind in kinds {
            var ops: [UInt32] = []
            var count: UInt32 = 0
            switch kind {
            case .treemap:
                ops.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, 0, 0, 0])
                appendStrWordsH("Core", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(16).bitPattern, 1, NvChartSpecModel.tileFlagHatched])
                appendStrWordsH("legacy", to: &ops); appendStrWordsH("L1", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 2, 0])
                appendStrWordsH("store", to: &ops); appendStrWordsH("L2", to: &ops); count += 1
            case .heatmap:
                ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, 0])
                appendStrWordsH("Web", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisY, 0])
                appendStrWordsH("Charts", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(12).bitPattern, 1, 0])
                appendStrWordsH("12", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.heatmapCell.rawValue, 0, 1, Float(48).bitPattern, 2, 0])
                appendStrWordsH("48", to: &ops); count += 1
            default:
                for (i, lbl) in ["Jan", "Feb"].enumerated() {
                    ops.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, NvChartSpecModel.axisX, UInt32(i)])
                    appendStrWordsH(lbl, to: &ops); count += 1
                }
                // Two series with duplicate name "CPU"
                for s in 0..<2 {
                    ops.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, UInt32(s), UInt32(s), 0])
                    appendStrWordsH("CPU", to: &ops); count += 1
                    ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, UInt32(s), Float(0).bitPattern, Float(s == 0 ? 0 : 10).bitPattern])
                    appendStrWordsH("", to: &ops); count += 1
                    ops.append(contentsOf: [NvChartSpecOpcode.dataPoint.rawValue, UInt32(s), Float(1).bitPattern, Float(25 + s * 15).bitPattern])
                    appendStrWordsH("", to: &ops); count += 1
                }
                // Include BOTH axisX and axisY reference lines
                ops.append(contentsOf: [NvChartSpecOpcode.referenceLine.rawValue, NvChartSpecModel.axisX, Float(1).bitPattern, 13, 1])
                appendStrWordsH("Launch", to: &ops); count += 1
                ops.append(contentsOf: [NvChartSpecOpcode.referenceLine.rawValue, NvChartSpecModel.axisY, Float(30).bitPattern, 13, 1])
                appendStrWordsH("SLO", to: &ops); count += 1
            }

            let flags: UInt32 = NvChartSpecModel.flagShowGrid
                | NvChartSpecModel.flagShowAxes
                | NvChartSpecModel.flagShowLegend
                | (kind == .line ? NvChartSpecModel.flagHorizontal : 0)
            let scale: NvAxisScale = kind == .stackedBar ? .log10 : .linear
            let bytes = encodeSpecH(kind: kind, flags: flags, yScale: scale, yFormat: .percent, opCount: count, opWords: ops)
            let spec = try XCTUnwrap(NvChartSpecModel.decode(bytes: bytes))
            let model = NvChartModel(spec: spec, title: "T-\(kind)")
            let view = NvChartView(model: model)
            // Verify Equatable conformance & body evaluation across all 7 kinds.
            XCTAssertEqual(view, NvChartView(model: model))
            _ = view.body

            #if canImport(Accessibility)
            let ax = NvChartAXDescriptor(model: model).makeChartDescriptor()
            let yAxis = try XCTUnwrap(ax.yAxis)
            if kind == .treemap {
                XCTAssertEqual(yAxis.range.lowerBound, 16, accuracy: 1e-4)
                XCTAssertEqual(yAxis.range.upperBound, 100, accuracy: 1e-4)
            } else if kind == .heatmap {
                XCTAssertEqual(yAxis.range.lowerBound, 12, accuracy: 1e-4)
                XCTAssertEqual(yAxis.range.upperBound, 48, accuracy: 1e-4)
            }
            #endif
        }
    }
    #endif
}
