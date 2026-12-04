import Foundation

/// Normalized `[0..1]×[0..1]` rectangle matching `nve_charts::NormRect`.
public struct NveNormRect: Hashable, Sendable {
    public let x: Double
    public let y: Double
    public let w: Double
    public let h: Double

    public static let unit = NveNormRect(x: 0, y: 0, w: 1, h: 1)
    public static let zero = NveNormRect(x: 0, y: 0, w: 0, h: 0)

    public init(x: Double, y: Double, w: Double, h: Double) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }

    public func inset(dx: Double, dy: Double) -> NveNormRect {
        NveNormRect(
            x: x + dx,
            y: y + dy,
            w: Swift.max(0, w - dx * 2),
            h: Swift.max(0, h - dy * 2)
        )
    }
}

/// Computed normalized `[0..1]×[0..1]` layout for one treemap group.
public struct NveTreemapGroupLayout: Hashable, Sendable, Identifiable {
    public var id: Int { groupIdx }
    public let groupIdx: Int
    public let label: String
    public let colorSlot: NveChartColorSlot
    public let rect: NveNormRect
    public let headerRect: NveNormRect
    public let contentRect: NveNormRect
    public let showHeader: Bool
}

/// Computed normalized `[0..1]×[0..1]` layout for one treemap leaf tile.
public struct NveTreemapTileLayout: Hashable, Sendable, Identifiable {
    public var id: String { "\(groupIdx):\(itemIdx)" }
    public let groupIdx: Int
    public let itemIdx: Int
    public let label: String
    public let detail: String
    public let weight: Float
    public let colorSlot: NveChartColorSlot
    public let hatched: Bool
    public let rect: NveNormRect
    public let showLabel: Bool
    public let showDetail: Bool
}

/// Complete 2-level nested Bruls–Huizing–van Wijk squarified treemap layout.
public struct NveTreemapLayout: Hashable, Sendable {
    public let groups: [NveTreemapGroupLayout]
    public let tiles: [NveTreemapTileLayout]

    public static let empty = NveTreemapLayout(groups: [], tiles: [])
}

/// Plot rectangle in chart-local pixel coordinates matching `nve_charts::PlotRect`.
public struct NveChartPlotRect: Hashable, Sendable {
    public let x: Double
    public let y: Double
    public let w: Double
    public let h: Double

    public var right: Double { x + w }
    public var bottom: Double { y + h }

    public init(x: Double, y: Double, w: Double, h: Double) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }
}

/// Computed chart outer dimensions, plot rectangle, and optional legend baseline matching `nve_charts::geometry::ChartFrame`.
public struct NveChartFrame: Hashable, Sendable {
    public let width: Double
    public let height: Double
    public let plot: NveChartPlotRect
    public let legendY: Double?

    public init(width: Double, height: Double, plot: NveChartPlotRect, legendY: Double?) {
        self.width = width
        self.height = height
        self.plot = plot
        self.legendY = legendY
    }
}

/// Positioned cell inside a 2D heatmap matching `nve_charts::geometry::HeatmapCellRect`.
public struct NveHeatmapCellRect: Hashable, Sendable {
    public let cellIdx: Int
    public let row: Int
    public let col: Int
    public let x: Double
    public let y: Double
    public let w: Double
    public let h: Double
    public let colorSlot: NveChartColorSlot
}

/// Computed 2D heatmap grid layout matching `nve_charts::geometry::HeatmapLayout`.
public struct NveHeatmapLayout: Hashable, Sendable {
    public let rows: Int
    public let cols: Int
    public let cellW: Double
    public let cellH: Double
    public let gap: Double
    public let cells: [NveHeatmapCellRect]

    public static let empty = NveHeatmapLayout(rows: 0, cols: 0, cellW: 0, cellH: 0, gap: 0, cells: [])
}

extension NveTreemapWeighting {
    public func effectiveWeight(_ raw: Float) -> Double {
        guard raw.isFinite, raw > 0 else { return 0 }
        switch self {
        case .raw: return Double(raw)
        case .sqrt: return Double(raw).squareRoot()
        case .equal: return 1.0
        }
    }
}

extension NveAxisFormat {
    private static let posixLocale = Locale(identifier: "en_US_POSIX")

    /// Formats `value` identically to `nve_charts::format_axis_value` (locale-independent, overflow-safe).
    public func format(_ value: Double) -> String {
        guard value.isFinite else { return "0" }
        let v = abs(value) < 1e-15 ? 0.0 : value
        switch self {
        case .percent:
            return Self.compactDecimal(v, maxDecimals: 1) + "%"
        case .durationNs:
            let av = abs(v)
            if av < 1_000 { return Self.compactDecimal(v, maxDecimals: 0) + "ns" }
            if av < 1_000_000 { return Self.compactDecimal(v / 1_000, maxDecimals: 1) + "µs" }
            if av < 1_000_000_000 { return Self.compactDecimal(v / 1_000_000, maxDecimals: 1) + "ms" }
            return Self.compactDecimal(v / 1_000_000_000, maxDecimals: 2) + "s"
        case .bytes:
            let av = abs(v)
            if av < 1_024 { return Self.compactDecimal(v, maxDecimals: 0) + "B" }
            if av < 1_048_576 { return Self.compactDecimal(v / 1_024, maxDecimals: 1) + "KB" }
            if av < 1_073_741_824 { return Self.compactDecimal(v / 1_048_576, maxDecimals: 1) + "MB" }
            return Self.compactDecimal(v / 1_073_741_824, maxDecimals: 2) + "GB"
        case .number, .auto:
            let av = abs(v)
            if av >= 1.0e15 { return String(format: "%.2e", locale: Self.posixLocale, v).lowercased() }
            if av >= 1_000_000 { return Self.compactDecimal(v / 1_000_000, maxDecimals: 1) + "M" }
            if av >= 10_000 { return Self.compactDecimal(v / 1_000, maxDecimals: 1) + "k" }
            if av > 0 && av < 1.0e-3 { return String(format: "%.0e", locale: Self.posixLocale, v).lowercased() }
            if av > 0 && av < 1.0e-2 { return Self.compactDecimal(v, maxDecimals: 3) }
            return Self.compactDecimal(v, maxDecimals: 2)
        }
    }

    private static func compactDecimal(_ value: Double, maxDecimals: Int) -> String {
        let v = abs(value) < 1e-15 ? 0.0 : value
        if abs(v) >= 9.0e18 {
            return String(format: "%.2e", locale: Self.posixLocale, v).lowercased()
        }
        if maxDecimals == 0 || abs(v - v.rounded()) < 1e-6 {
            return String(Int64(v.rounded()))
        }
        var out = String(format: "%.\(maxDecimals)f", locale: Self.posixLocale, v)
        while out.hasSuffix("0") { out.removeLast() }
        if out.hasSuffix(".") { out.removeLast() }
        return out
    }
}

public enum NveChartLayout {
    /// Computes plot margins and inner rectangle matching `nve_charts::geometry::compute_chart_frame`.
    public static func computeChartFrame(
        spec: NveChartSpecModel,
        width: Double,
        height: Double
    ) -> NveChartFrame {
        let w = (width.isFinite && width > 1.0) ? width : 640.0
        let h = (height.isFinite && height > 1.0) ? height : 320.0

        if spec.kind == .sparkline {
            let pad = Swift.min(2.0, Swift.min(w * 0.1, h * 0.1))
            return NveChartFrame(
                width: w,
                height: h,
                plot: NveChartPlotRect(
                    x: pad,
                    y: pad,
                    w: Swift.max(1.0, w - pad * 2.0),
                    h: Swift.max(1.0, h - pad * 2.0)
                ),
                legendY: nil
            )
        }

        let isCartesian = spec.kind == .bar || spec.kind == .stackedBar || spec.kind == .line || spec.kind == .area
        let hasLegend = spec.showLegend && !spec.series.isEmpty && isCartesian
        let top: Double = hasLegend ? 28.0 : 12.0
        let legendY: Double? = hasLegend ? 14.0 : nil

        let left: Double
        let right: Double
        let bottom: Double
        switch spec.kind {
        case .treemap:
            left = 4.0; right = 4.0; bottom = 4.0
        case .heatmap:
            left = (spec.yLabels.isEmpty ? 12.0 : 72.0) + (spec.yTitle.isEmpty ? 0.0 : 14.0)
            right = 12.0
            bottom = (spec.xLabels.isEmpty ? 12.0 : 26.0) + (spec.xTitle.isEmpty ? 0.0 : 14.0)
        case .bar where spec.horizontal, .stackedBar where spec.horizontal:
            let baseL: Double = spec.showAxes ? (spec.xLabels.isEmpty ? 44.0 : 84.0) : 12.0
            left = baseL + (spec.showAxes && !spec.yTitle.isEmpty ? 14.0 : 0.0)
            right = 20.0
            bottom = spec.showAxes ? (spec.xTitle.isEmpty ? 26.0 : 40.0) : 10.0
        default:
            left = spec.showAxes ? (spec.yTitle.isEmpty ? 54.0 : 68.0) : 10.0
            right = 16.0
            bottom = spec.showAxes ? (spec.xTitle.isEmpty ? 28.0 : 40.0) : 10.0
        }

        let pw = Swift.max(1.0, w - left - right)
        let ph = Swift.max(1.0, h - top - bottom)
        return NveChartFrame(
            width: w,
            height: h,
            plot: NveChartPlotRect(x: left, y: top, w: pw, h: ph),
            legendY: legendY
        )
    }

    /// Computes pixel cell rectangles for a 2D heatmap matching `nve_charts::geometry::compute_heatmap_layout`.
    public static func computeHeatmapLayout(
        spec: NveChartSpecModel,
        plot: NveChartPlotRect
    ) -> NveHeatmapLayout {
        let maxRow = Swift.max(
            spec.heatmapCells.map { Int($0.row) + 1 }.max() ?? 0,
            spec.yLabels.count
        )
        let maxCol = Swift.max(
            spec.heatmapCells.map { Int($0.col) + 1 }.max() ?? 0,
            spec.xLabels.count
        )
        guard maxRow > 0, maxCol > 0 else { return .empty }
        let gap = 2.0
        let cellW = Swift.max(2.0, (plot.w - gap * Double(maxCol - 1)) / Double(maxCol))
        let cellH = Swift.max(2.0, (plot.h - gap * Double(maxRow - 1)) / Double(maxRow))
        let cells = spec.heatmapCells.enumerated().map { idx, c in
            let r = Int(c.row)
            let col = Int(c.col)
            return NveHeatmapCellRect(
                cellIdx: idx,
                row: r,
                col: col,
                x: plot.x + Double(col) * (cellW + gap),
                y: plot.y + Double(r) * (cellH + gap),
                w: cellW,
                h: cellH,
                colorSlot: c.colorSlot
            )
        }
        return NveHeatmapLayout(rows: maxRow, cols: maxCol, cellW: cellW, cellH: cellH, gap: gap, cells: cells)
    }

    /// Hit-tests a treemap or heatmap chart at chart-local pixel coordinates `(x, y)` inside
    /// `(width, height)`, matching `nve_charts::geometry::hit_test_chart`.
    public static func hitTestChart(
        spec: NveChartSpecModel,
        width: Double,
        height: Double,
        x: Double,
        y: Double
    ) -> NveChartSelection? {
        guard width.isFinite, height.isFinite, width > 1.0, height > 1.0, x.isFinite, y.isFinite else {
            return nil
        }
        let frame = computeChartFrame(spec: spec, width: width, height: height)
        let plot = frame.plot
        switch spec.kind {
        case .treemap:
            let layout = computeTreemap(spec: spec, refWidth: plot.w, refHeight: plot.h)
            for tile in layout.tiles {
                let tx = plot.x + tile.rect.x * plot.w
                let ty = plot.y + tile.rect.y * plot.h
                let tw = tile.rect.w * plot.w
                let th = tile.rect.h * plot.h
                if tw >= 1.0,
                   th >= 1.0,
                   x >= tx,
                   x <= tx + tw,
                   y >= ty,
                   y <= ty + th,
                   let g = UInt16(exactly: tile.groupIdx),
                   let i = UInt16(exactly: tile.itemIdx)
                {
                    return NveChartSelection(groupIdx: g, itemIdx: i)
                }
            }
            return nil
        case .heatmap:
            let layout = computeHeatmapLayout(spec: spec, plot: plot)
            for cell in layout.cells {
                if x >= cell.x,
                   x <= cell.x + cell.w,
                   y >= cell.y,
                   y <= cell.y + cell.h,
                   let r = UInt16(exactly: cell.row),
                   let c = UInt16(exactly: cell.col)
                {
                    return NveChartSelection(groupIdx: r, itemIdx: c)
                }
            }
            return nil
        case .bar, .stackedBar, .line, .area, .sparkline:
            return nil
        }
    }

    /// Computes deterministic 2-level nested squarified treemap rects in `[0..1]×[0..1]`.
    public static func computeTreemap(
        spec: NveChartSpecModel,
        refWidth: Double = 640,
        refHeight: Double = 360
    ) -> NveTreemapLayout {
        let wPx = (refWidth.isFinite && refWidth > 1) ? refWidth : 640
        let hPx = (refHeight.isFinite && refHeight > 1) ? refHeight : 360

        var entries: [(groupIdx: Int, total: Double, items: [(itemIdx: Int, item: NveChartTreemapItem, eff: Double)])] = []
        for (gi, group) in spec.treemapGroups.enumerated() {
            var validItems: [(Int, NveChartTreemapItem, Double)] = []
            var total = 0.0
            for (ii, item) in group.items.enumerated() {
                let eff = spec.weighting.effectiveWeight(item.weight)
                if eff > 0 {
                    total += eff
                    validItems.append((ii, item, eff))
                }
            }
            if total > 0 {
                entries.append((gi, total, validItems))
            }
        }
        guard !entries.isEmpty else { return .empty }

        entries.sort { lhs, rhs in
            if lhs.total != rhs.total { return lhs.total > rhs.total }
            return lhs.groupIdx < rhs.groupIdx
        }

        let groupRects = squarify(weights: entries.map(\.total), bounds: .unit, wPx: wPx, hPx: hPx)
        let groupGapX = Swift.min(3.0 / wPx, 0.02)
        let groupGapY = Swift.min(3.0 / hPx, 0.02)
        let tileGapX = Swift.min(1.5 / wPx, 0.01)
        let tileGapY = Swift.min(1.5 / hPx, 0.01)
        let headerHNorm = Swift.min(22.0 / hPx, 0.18)

        var outGroups: [NveTreemapGroupLayout] = []
        var outTiles: [NveTreemapTileLayout] = []
        outGroups.reserveCapacity(entries.count)

        for (entry, rawRect) in zip(entries, groupRects) {
            let group = spec.treemapGroups[entry.groupIdx]
            let rect = entries.count > 1 ? rawRect.inset(dx: groupGapX, dy: groupGapY) : rawRect
            let showHeader = !group.label.isEmpty && (rect.w * wPx) >= 54 && (rect.h * hPx) >= 44
            let headerRect: NveNormRect
            let contentRect: NveNormRect
            if showHeader {
                let hh = Swift.min(headerHNorm, rect.h * 0.35)
                headerRect = NveNormRect(x: rect.x, y: rect.y, w: rect.w, h: hh)
                contentRect = NveNormRect(x: rect.x, y: rect.y + hh, w: rect.w, h: Swift.max(0, rect.h - hh))
                    .inset(dx: tileGapX, dy: tileGapY)
            } else {
                headerRect = .zero
                contentRect = rect.inset(dx: tileGapX, dy: tileGapY)
            }

            let sortedItems = entry.items.sorted { lhs, rhs in
                if lhs.eff != rhs.eff { return lhs.eff > rhs.eff }
                return lhs.itemIdx < rhs.itemIdx
            }
            let tileRects = squarify(weights: sortedItems.map(\.eff), bounds: contentRect, wPx: wPx, hPx: hPx)

            for (itemEntry, tr) in zip(sortedItems, tileRects) {
                let inset = tr.inset(dx: tileGapX, dy: tileGapY)
                let pxW = inset.w * wPx
                let pxH = inset.h * hPx
                let showLabel = pxW >= 46 && pxH >= 22
                let showDetail = showLabel && !itemEntry.item.detail.isEmpty && pxW >= 68 && pxH >= 40
                outTiles.append(NveTreemapTileLayout(
                    groupIdx: entry.groupIdx,
                    itemIdx: itemEntry.itemIdx,
                    label: itemEntry.item.label,
                    detail: itemEntry.item.detail,
                    weight: itemEntry.item.weight,
                    colorSlot: itemEntry.item.colorSlot,
                    hatched: itemEntry.item.hatched,
                    rect: inset,
                    showLabel: showLabel,
                    showDetail: showDetail
                ))
            }

            outGroups.append(NveTreemapGroupLayout(
                groupIdx: entry.groupIdx,
                label: group.label,
                colorSlot: group.colorSlot,
                rect: rect,
                headerRect: headerRect,
                contentRect: contentRect,
                showHeader: showHeader
            ))
        }
        return NveTreemapLayout(groups: outGroups, tiles: outTiles)
    }

    /// Computes a clean numeric Y-axis domain `(min, max)` covering data, stacked sums, and reference lines.
    public static func valueDomain(for spec: NveChartSpecModel) -> ClosedRange<Double> {
        let isLog = spec.yScale == .log10
        var lo = Double.infinity
        var hi = -Double.infinity
        if spec.kind == .stackedBar {
            let count = Swift.max(spec.xLabels.count, spec.series.map(\.points.count).max() ?? 0)
            for i in 0..<count {
                var pos = 0.0
                var neg = 0.0
                for s in spec.series where i < s.points.count {
                    let y = Double(s.points[i].y)
                    if y.isFinite {
                        if y >= 0 { pos += y } else { neg += y }
                    }
                }
                if isLog {
                    if pos > 0 {
                        lo = Swift.min(lo, pos)
                        hi = Swift.max(hi, pos)
                    }
                } else {
                    lo = Swift.min(lo, neg)
                    hi = Swift.max(hi, pos)
                }
            }
        } else {
            for s in spec.series {
                for pt in s.points where pt.y.isFinite && (!isLog || pt.y > 0) {
                    lo = Swift.min(lo, Double(pt.y))
                    hi = Swift.max(hi, Double(pt.y))
                }
            }
        }
        for ref in spec.referenceLines where ref.axis == NveChartSpecModel.axisY && ref.value.isFinite && (!isLog || ref.value > 0) {
            lo = Swift.min(lo, Double(ref.value))
            hi = Swift.max(hi, Double(ref.value))
        }
        if !lo.isFinite || !hi.isFinite {
            lo = isLog ? 1.0 : 0.0
            hi = isLog ? 10.0 : (spec.yFormat == .percent ? 100.0 : 1.0)
        }
        if let forcedMin = spec.yMin, forcedMin.isFinite {
            lo = Double(forcedMin)
        } else if !isLog && lo > 0 {
            lo = 0
        }
        if let forcedMax = spec.yMax, forcedMax.isFinite {
            hi = Double(forcedMax)
        }
        if hi < lo {
            swap(&lo, &hi)
        }
        if isLog {
            let minLog = 1e-12
            let minPos: Double
            if lo > 0 {
                minPos = Swift.max(lo, minLog)
            } else if hi > 0 {
                minPos = Swift.max(Swift.max(hi, minLog) / 10.0, minLog)
            } else {
                minPos = 1.0
            }
            let maxPos = Swift.max(hi, minPos * 10.0)
            return minPos...maxPos
        }
        if abs(hi - lo) < 1e-9 {
            if hi == 0 {
                hi = spec.yFormat == .percent ? 100.0 : 1.0
            } else {
                let pad = Swift.max(abs(hi) * 0.2, 1e-6)
                lo -= pad
                hi += pad
            }
        }
        if hi <= lo {
            hi = lo + (spec.yFormat == .percent ? 100.0 : 1.0)
        }
        return lo...hi
    }

    /// Computes numeric Audio Graph Y-axis range for all 7 chart kinds (including treemap tile
    /// weights and heatmap cell values instead of falling back to `0...1`).
    public static func accessibilityValueDomain(for spec: NveChartSpecModel) -> ClosedRange<Double> {
        switch spec.kind {
        case .treemap:
            var lo = Double.infinity
            var hi = -Double.infinity
            for group in spec.treemapGroups {
                for item in group.items where item.weight.isFinite {
                    let w = Double(item.weight)
                    lo = Swift.min(lo, w)
                    hi = Swift.max(hi, w)
                }
            }
            guard lo.isFinite && hi.isFinite else { return 0.0...1.0 }
            if hi <= lo {
                return hi > 0 ? 0.0...hi : 0.0...1.0
            }
            return lo...hi
        case .heatmap:
            var lo = Double.infinity
            var hi = -Double.infinity
            for cell in spec.heatmapCells where cell.value.isFinite {
                let v = Double(cell.value)
                lo = Swift.min(lo, v)
                hi = Swift.max(hi, v)
            }
            guard lo.isFinite && hi.isFinite else { return 0.0...1.0 }
            if hi <= lo {
                if hi == 0 { return 0.0...1.0 }
                let pad = Swift.max(abs(hi) * 0.2, 1e-6)
                return (lo - pad)...(hi + pad)
            }
            return lo...hi
        default:
            return valueDomain(for: spec)
        }
    }

    private static func squarify(weights: [Double], bounds: NveNormRect, wPx: Double, hPx: Double) -> [NveNormRect] {
        let n = weights.count
        var out = [NveNormRect](repeating: .zero, count: n)
        guard n > 0, bounds.w > 0, bounds.h > 0 else { return out }
        let totalWeight = weights.reduce(0.0) { $0 + Swift.max(0, $1) }
        guard totalWeight > 0 else { return out }

        var rx = bounds.x * wPx
        var ry = bounds.y * hPx
        var rw = bounds.w * wPx
        var rh = bounds.h * hPx
        let totalArea = rw * rh
        let areas = weights.map { (Swift.max(0, $0) / totalWeight) * totalArea }

        var i = 0
        while i < n && rw > 1e-6 && rh > 1e-6 {
            let shortSide = Swift.min(rw, rh)
            var rowEnd = i + 1
            var rowSum = areas[i]
            var bestWorst = worstAspect(areas[i..<rowEnd], sum: rowSum, shortSide: shortSide)

            while rowEnd < n {
                let candidateSum = rowSum + areas[rowEnd]
                let candidateWorst = worstAspect(areas[i...rowEnd], sum: candidateSum, shortSide: shortSide)
                if candidateWorst <= bestWorst {
                    rowSum = candidateSum
                    bestWorst = candidateWorst
                    rowEnd += 1
                } else {
                    break
                }
            }

            if rw >= rh {
                let colW = Swift.min(rowSum / rh, rw)
                var cy = ry
                for k in i..<rowEnd {
                    let ch = colW > 1e-9 ? Swift.min(areas[k] / colW, ry + rh - cy) : 0
                    out[k] = NveNormRect(x: rx / wPx, y: cy / hPx, w: colW / wPx, h: ch / hPx)
                    cy += ch
                }
                rx += colW
                rw = Swift.max(0, rw - colW)
            } else {
                let rowH = Swift.min(rowSum / rw, rh)
                var cx = rx
                for k in i..<rowEnd {
                    let cw = rowH > 1e-9 ? Swift.min(areas[k] / rowH, rx + rw - cx) : 0
                    out[k] = NveNormRect(x: cx / wPx, y: ry / hPx, w: cw / wPx, h: rowH / hPx)
                    cx += cw
                }
                ry += rowH
                rh = Swift.max(0, rh - rowH)
            }
            i = rowEnd
        }
        return out
    }

    private static func worstAspect(_ slice: ArraySlice<Double>, sum: Double, shortSide: Double) -> Double {
        guard !slice.isEmpty, sum > 0, shortSide > 0 else { return .infinity }
        let s2 = sum * sum
        let w2 = shortSide * shortSide
        var minA = Double.infinity
        var maxA = 0.0
        for a in slice where a > 0 {
            minA = Swift.min(minA, a)
            maxA = Swift.max(maxA, a)
        }
        guard minA.isFinite, minA > 0 else { return .infinity }
        return Swift.max((w2 * maxA) / s2, s2 / (w2 * minA))
    }
}
