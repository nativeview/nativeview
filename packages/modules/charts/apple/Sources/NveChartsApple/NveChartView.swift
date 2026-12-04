#if canImport(SwiftUI) && canImport(Charts)
import Charts
import NveHost
import SwiftUI
#if canImport(Accessibility)
import Accessibility
#endif

/// Concrete SwiftUI view lowering `NveChartModel` directly to native Swift Charts (`zero AnyView`).
public struct NveChartView: View, Equatable {
    public nonisolated let model: NveChartModel
    public nonisolated let onSelect: (@Sendable (NveChartSelection) -> Void)?

    public nonisolated init(
        model: NveChartModel,
        onSelect: (@Sendable (NveChartSelection) -> Void)? = nil
    ) {
        self.model = model
        self.onSelect = onSelect
    }

    public nonisolated static func == (lhs: NveChartView, rhs: NveChartView) -> Bool {
        lhs.model == rhs.model && (lhs.onSelect != nil) == (rhs.onSelect != nil)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if model.spec.showLegend && !model.spec.series.isEmpty && isCartesian {
                legendRow
            }
            chartContent
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(resolvedAccessibilityLabel)
        #if canImport(Accessibility)
        .accessibilityChartDescriptor(NveChartAXDescriptor(model: model))
        #endif
    }

    private var isCartesian: Bool {
        switch model.spec.kind {
        case .bar, .stackedBar, .line, .area: return true
        case .sparkline, .treemap, .heatmap: return false
        }
    }

    private var resolvedAccessibilityLabel: String {
        if !model.ariaLabel.isEmpty { return model.ariaLabel }
        if !model.title.isEmpty { return model.title }
        return "\(model.spec.kind) chart"
    }

    private var isHorizontalBar: Bool {
        model.spec.horizontal && (model.spec.kind == .bar || model.spec.kind == .stackedBar)
    }

    private func isValidPlotValue(_ value: Double) -> Bool {
        value.isFinite && (model.spec.yScale != .log10 || value > 0)
    }

    private struct ResolvedSeries: Identifiable {
        let id: String
        let index: Int
        let displayName: String
        let seriesKey: String
        let series: NveChartSeries
    }

    private struct SeriesPointItem: Identifiable {
        let id: String
        let category: String
        let value: Double
    }

    private struct RefLineItem: Identifiable {
        let id: String
        let ref: NveChartReferenceLine
    }

    private struct HeatmapCellItem: Identifiable {
        let id: String
        let cell: NveChartHeatmapCell
    }

    private func resolvedSeries() -> [ResolvedSeries] {
        var nameCounts: [String: Int] = [:]
        for (idx, s) in model.spec.series.enumerated() {
            let display = s.name.isEmpty ? "Series \(idx + 1)" : s.name
            nameCounts[display, default: 0] += 1
        }
        var usedKeys = Set<String>()
        return model.spec.series.enumerated().map { idx, s in
            let display = s.name.isEmpty ? "Series \(idx + 1)" : s.name
            var key = nameCounts[display, default: 0] > 1 ? "\(display) (\(idx + 1))" : display
            var suffix = idx + 1
            while usedKeys.contains(key) {
                suffix += 1
                key = "\(display) #\(suffix)"
            }
            usedKeys.insert(key)
            return ResolvedSeries(id: "\(idx):\(key)", index: idx, displayName: display, seriesKey: key, series: s)
        }
    }

    private func orderedCategories() -> [String] {
        let count = Swift.max(model.spec.xLabels.count, model.spec.series.map(\.points.count).max() ?? 0)
        guard count > 0 else { return [] }
        return (0..<count).map { idx in
            for s in model.spec.series where idx < s.points.count && !s.points[idx].label.isEmpty {
                return s.points[idx].label
            }
            if idx < model.spec.xLabels.count && !model.spec.xLabels[idx].isEmpty {
                return model.spec.xLabels[idx]
            }
            return String(idx)
        }
    }

    private func validPoints(for entry: ResolvedSeries) -> [SeriesPointItem] {
        entry.series.points.enumerated().compactMap { pIdx, pt in
            let val = Double(pt.y)
            guard isValidPlotValue(val) else { return nil }
            let cat = categoryLabel(index: pIdx, point: pt)
            return SeriesPointItem(id: "\(entry.index):\(pIdx):\(cat)", category: cat, value: val)
        }
    }

    private var legendRow: some View {
        let entries = resolvedSeries()
        return HStack(spacing: 12) {
            ForEach(entries) { entry in
                HStack(spacing: 4) {
                    Circle()
                        .fill(paletteColor(entry.series.colorSlot))
                        .frame(width: 8, height: 8)
                    Text(entry.displayName)
                        .font(.caption)
                        .foregroundStyle(paletteColor(.textMuted))
                }
            }
        }
    }

    @ViewBuilder
    private var chartContent: some View {
        switch model.spec.kind {
        case .bar:
            barChart
        case .stackedBar:
            stackedBarChart
        case .line, .area:
            lineAreaChart(isSparkline: false)
        case .sparkline:
            lineAreaChart(isSparkline: true)
        case .treemap:
            treemapChart
        case .heatmap:
            heatmapChart
        }
    }

    // MARK: - Bar & StackedBar

    @ViewBuilder
    private var barChart: some View {
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let entries = resolvedSeries()
        let categories = orderedCategories()
        let multiSeries = entries.count > 1
        Chart {
            ForEach(entries) { entry in
                let color = paletteColor(entry.series.colorSlot)
                let pts = validPoints(for: entry)
                ForEach(pts) { item in
                    if isHorizontalBar {
                        BarMark(
                            x: .value("Value", item.value),
                            y: .value("Category", item.category)
                        )
                        .foregroundStyle(color)
                        .position(by: .value("Series", multiSeries ? entry.seriesKey : "single"))
                        .accessibilityLabel("\(entry.displayName) \(item.category)")
                        .accessibilityValue(model.spec.yFormat.format(item.value))
                    } else {
                        BarMark(
                            x: .value("Category", item.category),
                            y: .value("Value", item.value)
                        )
                        .foregroundStyle(color)
                        .position(by: .value("Series", multiSeries ? entry.seriesKey : "single"))
                        .accessibilityLabel("\(entry.displayName) \(item.category)")
                        .accessibilityValue(model.spec.yFormat.format(item.value))
                    }
                }
            }
            referenceLineMarks(horizontalValueAxis: isHorizontalBar, categories: categories)
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: false))
    }

    @ViewBuilder
    private var stackedBarChart: some View {
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let categories = orderedCategories()
        let segments = stackedSegments(domain: domain)
        Chart {
            ForEach(segments) { seg in
                let color = paletteColor(seg.colorSlot)
                if isHorizontalBar {
                    BarMark(
                        xStart: .value("Start", seg.start),
                        xEnd: .value("End", seg.end),
                        y: .value("Category", seg.category)
                    )
                    .foregroundStyle(color)
                    .accessibilityLabel("\(seg.seriesName) \(seg.category)")
                    .accessibilityValue(model.spec.yFormat.format(seg.value))
                } else {
                    BarMark(
                        x: .value("Category", seg.category),
                        yStart: .value("Start", seg.start),
                        yEnd: .value("End", seg.end)
                    )
                    .foregroundStyle(color)
                    .accessibilityLabel("\(seg.seriesName) \(seg.category)")
                    .accessibilityValue(model.spec.yFormat.format(seg.value))
                }
            }
            referenceLineMarks(horizontalValueAxis: isHorizontalBar, categories: categories)
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: false))
    }

    // MARK: - Line, Area & Sparkline

    @ViewBuilder
    private func lineAreaChart(isSparkline: Bool) -> some View {
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let entries = resolvedSeries()
        let categories = orderedCategories()
        let forceArea = model.spec.kind == .area
        Chart {
            ForEach(entries) { entry in
                let color = paletteColor(entry.series.colorSlot)
                let pts = validPoints(for: entry)
                let stroke = StrokeStyle(
                    lineWidth: isSparkline ? 1.75 : 2.0,
                    lineCap: .round,
                    lineJoin: .round,
                    dash: entry.series.dashed ? [5, 3] : []
                )
                ForEach(pts) { item in
                    if (forceArea || entry.series.areaFill) && pts.count >= 2 {
                        AreaMark(
                            x: .value("X", item.category),
                            y: .value("Y", item.value),
                            series: .value("Series", entry.seriesKey)
                        )
                        .foregroundStyle(color.opacity(0.22))
                    }
                    if pts.count == 1 {
                        PointMark(
                            x: .value("X", item.category),
                            y: .value("Y", item.value)
                        )
                        .foregroundStyle(color)
                        .accessibilityLabel("\(entry.displayName) \(item.category)")
                        .accessibilityValue(model.spec.yFormat.format(item.value))
                    } else {
                        LineMark(
                            x: .value("X", item.category),
                            y: .value("Y", item.value),
                            series: .value("Series", entry.seriesKey)
                        )
                        .foregroundStyle(color)
                        .lineStyle(stroke)
                        .accessibilityLabel("\(entry.displayName) \(item.category)")
                        .accessibilityValue(model.spec.yFormat.format(item.value))
                    }
                }
            }
            if !isSparkline {
                referenceLineMarks(horizontalValueAxis: false, categories: categories)
            }
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: isSparkline))
    }

    // MARK: - Treemap

    @ViewBuilder
    private var treemapChart: some View {
        GeometryReader { proxy in
            let refW = proxy.size.width > 0 ? Double(proxy.size.width) : 640
            let refH = proxy.size.height > 0 ? Double(proxy.size.height) : 360
            let layout = NveChartLayout.computeTreemap(spec: model.spec, refWidth: refW, refHeight: refH)
            Chart {
                ForEach(layout.groups) { group in
                    let r = group.rect
                    let groupColor = paletteColor(group.colorSlot)
                    RectangleMark(
                        xStart: .value("X0", r.x),
                        xEnd: .value("X1", r.x + r.w),
                        yStart: .value("Y0", 1.0 - (r.y + r.h)),
                        yEnd: .value("Y1", 1.0 - r.y)
                    )
                    .foregroundStyle(paletteColor(.surface))
                    .cornerRadius(4)
                    .annotation(position: .overlay, alignment: .topLeading, spacing: 0) {
                        if group.showHeader {
                            Text(group.label)
                                .font(.caption2.weight(.semibold))
                                .lineLimit(1)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(groupColor.opacity(0.22), in: Capsule())
                                .foregroundStyle(paletteColor(.text))
                                .padding(3)
                        }
                    }
                }
                ForEach(layout.tiles) { tile in
                    let r = tile.rect
                    let baseColor = paletteColor(tile.colorSlot)
                    let selection = makeSelection(group: tile.groupIdx, item: tile.itemIdx)
                    let selected = selection != nil && model.selected == selection
                    let axValue = tile.detail.isEmpty ? "\(tile.weight)" : tile.detail
                    RectangleMark(
                        xStart: .value("X0", r.x),
                        xEnd: .value("X1", r.x + r.w),
                        yStart: .value("Y0", 1.0 - (r.y + r.h)),
                        yEnd: .value("Y1", 1.0 - r.y)
                    )
                    .foregroundStyle(selected ? baseColor.opacity(0.38) : (tile.hatched ? baseColor.opacity(0.45) : baseColor.opacity(0.85)))
                    .cornerRadius(3)
                    .annotation(position: .overlay, alignment: .center, spacing: 0) {
                        NveChartSelectableOverlay(
                            alignment: .topLeading,
                            isSelected: selected,
                            focusColor: paletteColor(.focus),
                            selection: selection,
                            onSelect: onSelect,
                            accessibilityLabel: tile.label,
                            accessibilityValue: axValue
                        ) {
                            if tile.hatched {
                                NveDiagonalHatchShape()
                                    .stroke(baseColor.opacity(0.65), lineWidth: 1)
                                    .clipped()
                            }
                            if tile.showLabel {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(tile.label)
                                        .font(.caption2.weight(.medium))
                                        .lineLimit(1)
                                    if tile.showDetail {
                                        Text(tile.detail)
                                            .font(.system(size: 9))
                                            .lineLimit(1)
                                            .foregroundStyle(paletteColor(.textMuted))
                                    }
                                }
                                .padding(3)
                                .foregroundStyle(paletteColor(.text))
                            }
                        }
                    }
                    .accessibilityLabel(tile.label)
                    .accessibilityValue(axValue)
                    .accessibilityHidden(onSelect != nil && selection != nil)
                }
            }
            .chartXScale(domain: 0.0...1.0)
            .chartYScale(domain: 0.0...1.0)
            .chartXAxis(.hidden)
            .chartYAxis(.hidden)
            .chartLegend(.hidden)
        }
    }

    // MARK: - Heatmap

    @ViewBuilder
    private var heatmapChart: some View {
        let rows = Swift.max(
            model.spec.yLabels.count,
            model.spec.heatmapCells.map { Int($0.row) + 1 }.max() ?? 1
        )
        let cols = Swift.max(
            model.spec.xLabels.count,
            model.spec.heatmapCells.map { Int($0.col) + 1 }.max() ?? 1
        )
        let cellItems = model.spec.heatmapCells.enumerated().map { idx, cell in
            HeatmapCellItem(id: "\(cell.row):\(cell.col):\(idx)", cell: cell)
        }
        Chart {
            ForEach(cellItems) { item in
                let cell = item.cell
                let c = Double(cell.col)
                let flippedRow = Double(rows - 1 - Int(cell.row))
                let color = paletteColor(cell.colorSlot)
                let rowName = Int(cell.row) < model.spec.yLabels.count ? model.spec.yLabels[Int(cell.row)] : "Row \(cell.row)"
                let colName = Int(cell.col) < model.spec.xLabels.count ? model.spec.xLabels[Int(cell.col)] : "Col \(cell.col)"
                let selection = makeSelection(group: Int(cell.row), item: Int(cell.col))
                let selected = selection != nil && model.selected == selection
                let axLabel = "\(rowName), \(colName)"
                let axValue = cell.label.isEmpty ? "\(cell.value)" : cell.label
                RectangleMark(
                    xStart: .value("Col0", c + 0.04),
                    xEnd: .value("Col1", c + 0.96),
                    yStart: .value("Row0", flippedRow + 0.04),
                    yEnd: .value("Row1", flippedRow + 0.96)
                )
                .foregroundStyle(selected ? color.opacity(0.42) : color)
                .cornerRadius(3)
                .annotation(position: .overlay, alignment: .center, spacing: 0) {
                    NveChartSelectableOverlay(
                        alignment: .center,
                        isSelected: selected,
                        focusColor: paletteColor(.focus),
                        selection: selection,
                        onSelect: onSelect,
                        accessibilityLabel: axLabel,
                        accessibilityValue: axValue
                    ) {
                        if !cell.label.isEmpty {
                            Text(cell.label)
                                .font(.caption2.weight(.semibold))
                                .foregroundStyle(paletteColor(.text))
                        }
                    }
                }
                .accessibilityLabel(axLabel)
                .accessibilityValue(axValue)
                .accessibilityHidden(onSelect != nil && selection != nil)
            }
        }
        .chartXScale(domain: 0.0...Double(cols))
        .chartYScale(domain: 0.0...Double(rows))
        .chartXAxis {
            if !model.spec.xLabels.isEmpty {
                AxisMarks(values: (0..<cols).map { Double($0) + 0.5 }) { mark in
                    if let v = mark.as(Double.self) {
                        let idx = Int(v.rounded(.down))
                        if idx >= 0 && idx < model.spec.xLabels.count {
                            AxisValueLabel(model.spec.xLabels[idx])
                        }
                    }
                }
            }
        }
        .chartYAxis {
            if !model.spec.yLabels.isEmpty {
                AxisMarks(position: .leading, values: (0..<rows).map { Double($0) + 0.5 }) { mark in
                    if let v = mark.as(Double.self) {
                        let idx = rows - 1 - Int(v.rounded(.down))
                        if idx >= 0 && idx < model.spec.yLabels.count {
                            AxisValueLabel(model.spec.yLabels[idx])
                        }
                    }
                }
            }
        }
        .chartLegend(.hidden)
    }

    // MARK: - Helpers

    @ChartContentBuilder
    private func referenceLineMarks(horizontalValueAxis: Bool, categories: [String]) -> some ChartContent {
        let items = model.spec.referenceLines.enumerated().map { idx, ref in
            RefLineItem(id: "\(idx):\(ref.axis):\(ref.value):\(ref.label)", ref: ref)
        }
        ForEach(items) { item in
            let ref = item.ref
            let refColor = paletteColor(ref.colorSlot)
            let style = StrokeStyle(lineWidth: 1.5, dash: ref.dashed ? [5, 3] : [])
            let labelTitle = ref.label.isEmpty ? "Threshold" : ref.label
            if ref.axis == NveChartSpecModel.axisX {
                // Categorical axis marker: map finite in-range index to category String so we
                // never mix numeric Double `RuleMark(x:)` with categorical String X-axes.
                if ref.value.isFinite {
                    let idx = Int(ref.value.rounded())
                    if idx >= 0 && idx < categories.count {
                        let cat = categories[idx]
                        if horizontalValueAxis {
                            RuleMark(y: .value(labelTitle, cat))
                                .foregroundStyle(refColor)
                                .lineStyle(style)
                                .annotation(position: .top, alignment: .trailing) {
                                    if !ref.label.isEmpty {
                                        Text(ref.label).font(.caption2).foregroundStyle(refColor)
                                    }
                                }
                        } else {
                            RuleMark(x: .value(labelTitle, cat))
                                .foregroundStyle(refColor)
                                .lineStyle(style)
                                .annotation(position: .top, alignment: .trailing) {
                                    if !ref.label.isEmpty {
                                        Text(ref.label).font(.caption2).foregroundStyle(refColor)
                                    }
                                }
                        }
                    }
                }
            } else if isValidPlotValue(Double(ref.value)) {
                if horizontalValueAxis {
                    RuleMark(x: .value(labelTitle, Double(ref.value)))
                        .foregroundStyle(refColor)
                        .lineStyle(style)
                        .annotation(position: .top, alignment: .trailing) {
                            if !ref.label.isEmpty {
                                Text(ref.label).font(.caption2).foregroundStyle(refColor)
                            }
                        }
                } else {
                    RuleMark(y: .value(labelTitle, Double(ref.value)))
                        .foregroundStyle(refColor)
                        .lineStyle(style)
                        .annotation(position: .top, alignment: .trailing) {
                            if !ref.label.isEmpty {
                                Text(ref.label).font(.caption2).foregroundStyle(refColor)
                            }
                        }
                }
            }
        }
    }

    private func categoryLabel(index: Int, point: NveChartPoint) -> String {
        if !point.label.isEmpty { return point.label }
        if index < model.spec.xLabels.count && !model.spec.xLabels[index].isEmpty {
            return model.spec.xLabels[index]
        }
        return String(index)
    }

    private struct StackedSegment: Identifiable {
        let id: String
        let category: String
        let seriesName: String
        let colorSlot: NveChartColorSlot
        let start: Double
        let end: Double
        let value: Double
    }

    private func stackedSegments(domain: ClosedRange<Double>) -> [StackedSegment] {
        let isLog = model.spec.yScale == .log10
        let count = Swift.max(model.spec.xLabels.count, model.spec.series.map(\.points.count).max() ?? 0)
        var out: [StackedSegment] = []
        for ci in 0..<count {
            var posAcc = 0.0
            var negAcc = 0.0
            for (si, series) in model.spec.series.enumerated() where ci < series.points.count {
                let pt = series.points[ci]
                let v = Double(pt.y)
                guard v.isFinite, v != 0 else { continue }
                let start: Double
                let end: Double
                if v > 0 {
                    let base = isLog ? Swift.max(posAcc, domain.lowerBound) : posAcc
                    posAcc += v
                    guard posAcc > base else { continue }
                    start = base
                    end = posAcc
                } else {
                    guard !isLog else { continue }
                    end = negAcc
                    negAcc += v
                    start = negAcc
                }
                out.append(StackedSegment(
                    id: "\(ci):\(si)",
                    category: categoryLabel(index: ci, point: pt),
                    seriesName: series.name.isEmpty ? "Series \(si + 1)" : series.name,
                    colorSlot: series.colorSlot,
                    start: start,
                    end: end,
                    value: v
                ))
            }
        }
        return out
    }

    private func makeSelection(group: Int, item: Int) -> NveChartSelection? {
        guard let g = UInt16(exactly: group), let i = UInt16(exactly: item) else { return nil }
        return NveChartSelection(groupIdx: g, itemIdx: i)
    }

    private func paletteColor(_ slot: NveChartColorSlot) -> Color {
        let rgba = model.palette.color(slot)
        return Color(
            .sRGB,
            red: Double(rgba.r) / 255.0,
            green: Double(rgba.g) / 255.0,
            blue: Double(rgba.b) / 255.0,
            opacity: Double(rgba.a) / 255.0
        )
    }
}

#endif
