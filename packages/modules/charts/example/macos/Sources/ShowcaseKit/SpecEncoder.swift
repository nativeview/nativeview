import Foundation
import NativeViewChartsApple
import NativeViewHost

/// Deterministic encoder building validated `nv.res.chart_spec` and `nv.res.chart_palette`
/// flat word payloads for all 7 `NvChartKind` visualizations.
public enum ChartSpecEncoder {
    private static func packWords(_ words: [UInt32]) -> [UInt8] {
        var bytes = [UInt8]()
        bytes.reserveCapacity(words.count * 4)
        for word in words {
            var le = word.littleEndian
            withUnsafeBytes(of: &le) { bytes.append(contentsOf: $0) }
        }
        return bytes
    }

    private static func appendString(_ words: inout [UInt32], _ text: String) {
        let utf8 = Array(text.utf8)
        words.append(UInt32(utf8.count))
        var i = 0
        while i < utf8.count {
            let b0 = UInt32(utf8[i])
            let b1 = i + 1 < utf8.count ? UInt32(utf8[i + 1]) << 8 : 0
            let b2 = i + 2 < utf8.count ? UInt32(utf8[i + 2]) << 16 : 0
            let b3 = i + 3 < utf8.count ? UInt32(utf8[i + 3]) << 24 : 0
            words.append(b0 | b1 | b2 | b3)
            i += 4
        }
    }

    /// Deterministic strictly-positive multiplier matching `charts/example/src/scenes.rs`.
    public static func perturb(_ base: Float, rev: UInt32, salt: Int) -> Float {
        if rev == 0 {
            return base
        }
        let phase = (Int(rev) &* 5 &+ salt &* 3) % 7
        let factor: Float = switch phase {
        case 0: 0.62
        case 1: 1.38
        case 2: 0.78
        case 3: 1.55
        case 4: 0.85
        case 5: 1.24
        default: 0.70
        }
        return max(4.0, (base * factor).rounded())
    }

    private static func perturbSeries(_ values: [Float], rev: UInt32, offset: Int) -> [Float] {
        values.enumerated().map { idx, val in
            perturb(val, rev: rev, salt: offset + idx)
        }
    }

    /// Encodes a 14-slot `NvChartPalette` into its 56-byte `nv.res.chart_palette` wire format.
    public static func encodePalette(_ palette: NvChartPalette) -> [UInt8] {
        packWords([
            palette.bg.packed,
            palette.surface.packed,
            palette.grid.packed,
            palette.axis.packed,
            palette.text.packed,
            palette.textMuted.packed,
            palette.focus.packed,
            palette.threshold.packed,
            palette.series[0].packed,
            palette.series[1].packed,
            palette.series[2].packed,
            palette.series[3].packed,
            palette.series[4].packed,
            palette.series[5].packed,
        ])
    }

    /// Builds a validated `nv.res.chart_spec` flat word stream for `params`.
    public static func encodeSpec(params: ChartSpecParams) -> (bytes: [UInt8], metrics: ChartSpecMetrics) {
        var opCount: UInt32 = 0
        var pointCount = 0
        var body: [UInt32] = []

        func emitAxisLabel(axis: UInt32, idx: UInt32, label: String) {
            body.append(contentsOf: [NvChartSpecOpcode.axisLabel.rawValue, axis, idx])
            appendString(&body, label)
            opCount += 1
        }

        func emitSeries(
            index: UInt32,
            name: String,
            slot: NvChartColorSlot,
            values: [Float],
            flags: UInt32 = 0
        ) {
            body.append(contentsOf: [NvChartSpecOpcode.seriesMeta.rawValue, index, UInt32(slot.rawValue), flags])
            appendString(&body, name)
            opCount += 1
            for (ptIdx, y) in values.enumerated() {
                body.append(contentsOf: [
                    NvChartSpecOpcode.dataPoint.rawValue,
                    index,
                    Float(ptIdx).bitPattern,
                    y.bitPattern,
                ])
                appendString(&body, "")
                opCount += 1
                pointCount += 1
            }
        }

        func emitYThreshold(_ value: Float, label: String) {
            body.append(contentsOf: [
                NvChartSpecOpcode.referenceLine.rawValue,
                NvChartSpecModel.axisY,
                value.bitPattern,
                UInt32(NvChartColorSlot.threshold.rawValue),
                NvChartSpecModel.refLineFlagDashed,
            ])
            appendString(&body, label)
            opCount += 1
        }

        let rev = params.revision
        let standardFlags = NvChartSpecModel.flagShowGrid | NvChartSpecModel.flagShowAxes | NvChartSpecModel.flagShowLegend

        let flags: UInt32
        let yFormat: NvAxisFormat
        switch params.kind {
        case .line:
            flags = standardFlags
            yFormat = .number
        case .area:
            flags = standardFlags
            yFormat = .auto
        case .bar, .stackedBar, .composed:
            flags = standardFlags
            yFormat = .number
        case .sparkline, .treemap, .heatmap, .pie, .donut:
            flags = 0
            yFormat = .auto
        }

        body = [
            UInt32(params.kind.rawValue),
            flags,
            UInt32(params.yScale.rawValue),
            UInt32(yFormat.rawValue),
            UInt32(NvTreemapWeighting.sqrt.rawValue),
            Float(0).bitPattern,
            Float(0).bitPattern,
        ]

        switch params.kind {
        case .line:
            emitAxisLabel(axis: NvChartSpecModel.axisXTitle, idx: 0, label: "Load Tier")
            emitAxisLabel(axis: NvChartSpecModel.axisYTitle, idx: 0, label: "Req/s")
            for (i, lbl) in ["T1", "T2", "T3", "T4", "T5", "T6"].enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(i), label: lbl)
            }
            emitSeries(
                index: 0,
                name: "Edge",
                slot: .series0,
                values: perturbSeries([12, 48, 155, 460, 1020, 1880], rev: rev, offset: 0)
            )
            emitSeries(
                index: 1,
                name: "Origin",
                slot: .series1,
                values: perturbSeries([8, 26, 88, 240, 620, 1240], rev: rev, offset: 11),
                flags: NvChartSpecModel.seriesFlagDashed
            )
            emitYThreshold(500, label: "SLA")

        case .area:
            emitAxisLabel(axis: NvChartSpecModel.axisXTitle, idx: 0, label: "Window")
            emitAxisLabel(axis: NvChartSpecModel.axisYTitle, idx: 0, label: "Ops")
            for (i, lbl) in ["00h", "04h", "08h", "12h", "16h", "20h"].enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(i), label: lbl)
            }
            emitSeries(
                index: 0,
                name: "Total",
                slot: .series0,
                values: perturbSeries([18, 64, 190, 520, 940, 1480], rev: rev, offset: 3),
                flags: NvChartSpecModel.seriesFlagAreaFill
            )
            emitSeries(
                index: 1,
                name: "Cached",
                slot: .series3,
                values: perturbSeries([10, 36, 110, 290, 540, 880], rev: rev, offset: 17),
                flags: NvChartSpecModel.seriesFlagAreaFill
            )
            emitYThreshold(600, label: "Target")

        case .bar:
            emitAxisLabel(axis: NvChartSpecModel.axisXTitle, idx: 0, label: "Region")
            emitAxisLabel(axis: NvChartSpecModel.axisYTitle, idx: 0, label: "Sessions")
            for (i, lbl) in ["US-E", "US-W", "EU-C", "AP-N", "SA-E"].enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(i), label: lbl)
            }
            emitSeries(
                index: 0,
                name: "Skia",
                slot: .series0,
                values: perturbSeries([24, 120, 380, 890, 1340], rev: rev, offset: 5)
            )
            emitSeries(
                index: 1,
                name: "Web",
                slot: .series2,
                values: perturbSeries([16, 84, 260, 640, 1020], rev: rev, offset: 19)
            )
            emitYThreshold(700, label: "Cap")

        case .stackedBar:
            emitAxisLabel(axis: NvChartSpecModel.axisXTitle, idx: 0, label: "Batch")
            emitAxisLabel(axis: NvChartSpecModel.axisYTitle, idx: 0, label: "Units")
            for (i, lbl) in ["B1", "B2", "B3", "B4", "B5"].enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(i), label: lbl)
            }
            emitSeries(
                index: 0,
                name: "Layout",
                slot: .series0,
                values: perturbSeries([18, 42, 95, 210, 440], rev: rev, offset: 7)
            )
            emitSeries(
                index: 1,
                name: "Paint",
                slot: .series1,
                values: perturbSeries([28, 68, 140, 320, 520], rev: rev, offset: 23)
            )
            emitSeries(
                index: 2,
                name: "Commit",
                slot: .series4,
                values: perturbSeries([14, 32, 74, 150, 260], rev: rev, offset: 31)
            )
            emitYThreshold(500, label: "Budget")

        case .sparkline:
            emitSeries(
                index: 0,
                name: "FPS",
                slot: .series1,
                values: perturbSeries(
                    [42, 48, 45, 56, 61, 58, 72, 69, 84, 79, 92, 88, 96, 91, 108, 114],
                    rev: rev,
                    offset: 9
                ),
                flags: NvChartSpecModel.seriesFlagAreaFill
            )

        case .treemap:
            func emitGroup(_ idx: UInt32, label: String, slot: NvChartColorSlot) {
                body.append(contentsOf: [NvChartSpecOpcode.treemapGroup.rawValue, idx, UInt32(slot.rawValue), 0])
                appendString(&body, label)
                opCount += 1
            }
            func emitTile(_ groupIdx: UInt32, label: String, base: Float, salt: Int, slot: NvChartColorSlot, hatched: Bool = false) {
                let w = perturb(base, rev: rev, salt: salt)
                let tileFlags: UInt32 = hatched ? NvChartSpecModel.tileFlagHatched : 0
                body.append(contentsOf: [
                    NvChartSpecOpcode.treemapTile.rawValue,
                    groupIdx,
                    w.bitPattern,
                    UInt32(slot.rawValue),
                    tileFlags,
                ])
                appendString(&body, label)
                appendString(&body, "\(Int(w.rounded())) KB")
                opCount += 1
                pointCount += 1
            }
            emitGroup(0, label: "Core", slot: .series0)
            emitTile(0, label: "store", base: 120, salt: 1, slot: .series0)
            emitTile(0, label: "layout", base: 92, salt: 2, slot: .series1)
            emitTile(0, label: "abi", base: 58, salt: 3, slot: .series5, hatched: true)

            emitGroup(1, label: "Backends", slot: .series2)
            emitTile(1, label: "skia", base: 145, salt: 4, slot: .series2)
            emitTile(1, label: "web", base: 84, salt: 5, slot: .series3)

            emitGroup(2, label: "Modules", slot: .series4)
            emitTile(2, label: "charts", base: 76, salt: 6, slot: .series4)
            emitTile(2, label: "gauge", base: 38, salt: 7, slot: .series1)

        case .heatmap:
            let rows = ["Line", "Bar", "Tree", "Heat"]
            let cols = ["Skia", "Web", "Apple", "Qt", "GTK"]
            let baseVals: [[Float]] = [
                [12, 18, 14, 22, 26],
                [16, 15, 19, 28, 31],
                [34, 29, 38, 44, 48],
                [21, 24, 27, 36, 41],
            ]
            emitAxisLabel(axis: NvChartSpecModel.axisXTitle, idx: 0, label: "Host")
            emitAxisLabel(axis: NvChartSpecModel.axisYTitle, idx: 0, label: "Kind")
            for (c, lbl) in cols.enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(c), label: lbl)
            }
            for (r, lbl) in rows.enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisY, idx: UInt32(r), label: lbl)
            }
            for (r, rowVals) in baseVals.enumerated() {
                for (c, base) in rowVals.enumerated() {
                    let val = perturb(base, rev: rev, salt: r * 5 + c)
                    let slot: NvChartColorSlot = if val < 20 {
                        .series1
                    } else if val < 32 {
                        .series0
                    } else if val < 44 {
                        .series2
                    } else {
                        .series4
                    }
                    body.append(contentsOf: [
                        NvChartSpecOpcode.heatmapCell.rawValue,
                        UInt32(r),
                        UInt32(c),
                        val.bitPattern,
                        UInt32(slot.rawValue),
                        0,
                    ])
                    appendString(&body, "\(Int(val.rounded()))ms")
                    opCount += 1
                    pointCount += 1
                }
            }

        case .pie, .donut:
            emitSeries(
                index: 0,
                name: "Split",
                slot: .series0,
                values: perturbSeries([58, 27, 15], rev: rev, offset: 13)
            )

        case .composed:
            for (i, lbl) in ["Q1", "Q2", "Q3", "Q4"].enumerated() {
                emitAxisLabel(axis: NvChartSpecModel.axisX, idx: UInt32(i), label: lbl)
            }
            emitSeries(
                index: 0,
                name: "Orders",
                slot: .series0,
                values: perturbSeries([120, 185, 210, 260], rev: rev, offset: 17),
                flags: 1 << 4
            )
            emitSeries(
                index: 1,
                name: "Conv",
                slot: .series1,
                values: perturbSeries([14, 22, 27, 35], rev: rev, offset: 21),
                flags: (3 << 4) | NvChartSpecModel.seriesFlagSecondaryAxis
            )
        }

        let bodyBytes = packWords(body)
        var hasher = Xxh64Hasher(seed: 0)
        hasher.update(bodyBytes)
        let digest = hasher.digest()

        var words: [UInt32] = [
            opCount,
            UInt32(truncatingIfNeeded: digest),
            UInt32(truncatingIfNeeded: digest >> 32),
        ]
        words.append(contentsOf: body)
        let bytes = packWords(words)
        return (bytes, ChartSpecMetrics(opCount: opCount, pointCount: pointCount, byteCount: bytes.count))
    }
}
