#if canImport(SwiftUI) && canImport(Charts)
import Charts
import NveHost
import SwiftUI
#if canImport(Accessibility)
import Accessibility
#endif

/// Concrete SwiftUI view lowering `NveChartModel` directly to native Swift Charts (`zero AnyView`).
public struct NveChartView: View {
    public nonisolated let model: NveChartModel

    public nonisolated init(model: NveChartModel) {
        self.model = model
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

    private var legendRow: some View {
        HStack(spacing: 12) {
            ForEach(Array(model.spec.series.enumerated()), id: \.offset) { _, series in
                HStack(spacing: 4) {
                    Circle()
                        .fill(paletteColor(series.colorSlot))
                        .frame(width: 8, height: 8)
                    Text(series.name)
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
        let multiSeries = model.spec.series.count > 1
        Chart {
            ForEach(Array(model.spec.series.enumerated()), id: \.offset) { sIdx, series in
                let seriesKey = series.name.isEmpty ? "Series \(sIdx + 1)" : series.name
                let color = paletteColor(series.colorSlot)
                ForEach(Array(series.points.enumerated()), id: \.offset) { pIdx, pt in
                    let category = categoryLabel(index: pIdx, point: pt)
                    if model.spec.horizontal {
                        BarMark(
                            x: .value("Value", Double(pt.y)),
                            y: .value("Category", category)
                        )
                        .foregroundStyle(color)
                        .position(by: .value("Series", multiSeries ? seriesKey : "single"))
                        .accessibilityLabel("\(seriesKey) \(category)")
                        .accessibilityValue(model.spec.yFormat.format(Double(pt.y)))
                    } else {
                        BarMark(
                            x: .value("Category", category),
                            y: .value("Value", Double(pt.y))
                        )
                        .foregroundStyle(color)
                        .position(by: .value("Series", multiSeries ? seriesKey : "single"))
                        .accessibilityLabel("\(seriesKey) \(category)")
                        .accessibilityValue(model.spec.yFormat.format(Double(pt.y)))
                    }
                }
            }
            referenceLineMarks(horizontalValueAxis: model.spec.horizontal)
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: false))
    }

    @ViewBuilder
    private var stackedBarChart: some View {
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let segments = stackedSegments()
        Chart {
            ForEach(segments) { seg in
                let color = paletteColor(seg.colorSlot)
                if model.spec.horizontal {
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
            referenceLineMarks(horizontalValueAxis: model.spec.horizontal)
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: false))
    }

    // MARK: - Line, Area & Sparkline

    @ViewBuilder
    private func lineAreaChart(isSparkline: Bool) -> some View {
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let forceArea = model.spec.kind == .area
        Chart {
            ForEach(Array(model.spec.series.enumerated()), id: \.offset) { sIdx, series in
                let seriesKey = series.name.isEmpty ? "Series \(sIdx + 1)" : series.name
                let color = paletteColor(series.colorSlot)
                let stroke = StrokeStyle(
                    lineWidth: isSparkline ? 1.75 : 2.0,
                    lineCap: .round,
                    lineJoin: .round,
                    dash: series.dashed ? [5, 3] : []
                )
                ForEach(Array(series.points.enumerated()), id: \.offset) { pIdx, pt in
                    let xLabel = categoryLabel(index: pIdx, point: pt)
                    if forceArea || series.areaFill {
                        AreaMark(
                            x: .value("X", xLabel),
                            y: .value("Y", Double(pt.y)),
                            series: .value("Series", seriesKey)
                        )
                        .foregroundStyle(color.opacity(0.22))
                    }
                    LineMark(
                        x: .value("X", xLabel),
                        y: .value("Y", Double(pt.y)),
                        series: .value("Series", seriesKey)
                    )
                    .foregroundStyle(color)
                    .lineStyle(stroke)
                    .accessibilityLabel("\(seriesKey) \(xLabel)")
                    .accessibilityValue(model.spec.yFormat.format(Double(pt.y)))
                }
            }
            if !isSparkline {
                referenceLineMarks(horizontalValueAxis: false)
            }
        }
        .modifier(CartesianChartAxesModifier(spec: model.spec, gridColor: paletteColor(.grid), domain: domain, isSparkline: isSparkline))
    }

    // MARK: - Treemap

    @ViewBuilder
    private var treemapChart: some View {
        let layout = NveChartLayout.computeTreemap(spec: model.spec)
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
                .annotation(position: .topLeading, alignment: .topLeading, spacing: 2) {
                    if group.showHeader {
                        Text(group.label)
                            .font(.caption2.weight(.semibold))
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(groupColor.opacity(0.22), in: Capsule())
                            .foregroundStyle(paletteColor(.text))
                    }
                }
            }
            ForEach(layout.tiles) { tile in
                let r = tile.rect
                let baseColor = paletteColor(tile.colorSlot)
                RectangleMark(
                    xStart: .value("X0", r.x),
                    xEnd: .value("X1", r.x + r.w),
                    yStart: .value("Y0", 1.0 - (r.y + r.h)),
                    yEnd: .value("Y1", 1.0 - r.y)
                )
                .foregroundStyle(tile.hatched ? baseColor.opacity(0.45) : baseColor.opacity(0.85))
                .cornerRadius(3)
                .annotation(position: .overlay, alignment: .center) {
                    if tile.hatched {
                        NveDiagonalHatchShape()
                            .stroke(baseColor.opacity(0.65), lineWidth: 1)
                            .clipped()
                    }
                }
                .annotation(position: .topLeading, alignment: .topLeading, spacing: 2) {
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
                .accessibilityLabel(tile.label)
                .accessibilityValue(tile.detail.isEmpty ? "\(tile.weight)" : tile.detail)
            }
        }
        .chartXScale(domain: 0.0...1.0)
        .chartYScale(domain: 0.0...1.0)
        .chartXAxis(.hidden)
        .chartYAxis(.hidden)
        .chartLegend(.hidden)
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
        Chart {
            ForEach(Array(model.spec.heatmapCells.enumerated()), id: \.offset) { _, cell in
                let c = Double(cell.col)
                let flippedRow = Double(rows - 1 - Int(cell.row))
                let color = paletteColor(cell.colorSlot)
                let rowName = Int(cell.row) < model.spec.yLabels.count ? model.spec.yLabels[Int(cell.row)] : "Row \(cell.row)"
                let colName = Int(cell.col) < model.spec.xLabels.count ? model.spec.xLabels[Int(cell.col)] : "Col \(cell.col)"
                RectangleMark(
                    xStart: .value("Col0", c + 0.04),
                    xEnd: .value("Col1", c + 0.96),
                    yStart: .value("Row0", flippedRow + 0.04),
                    yEnd: .value("Row1", flippedRow + 0.96)
                )
                .foregroundStyle(color)
                .cornerRadius(3)
                .annotation(position: .overlay, alignment: .center) {
                    if !cell.label.isEmpty {
                        Text(cell.label)
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(paletteColor(.text))
                    }
                }
                .accessibilityLabel("\(rowName), \(colName)")
                .accessibilityValue(cell.label.isEmpty ? "\(cell.value)" : cell.label)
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
    private func referenceLineMarks(horizontalValueAxis: Bool) -> some ChartContent {
        ForEach(Array(model.spec.referenceLines.enumerated()), id: \.offset) { _, ref in
            let refColor = paletteColor(ref.colorSlot)
            let style = StrokeStyle(lineWidth: 1.5, dash: ref.dashed ? [5, 3] : [])
            if horizontalValueAxis || ref.axis == NveChartSpecModel.axisX {
                RuleMark(x: .value(ref.label.isEmpty ? "Threshold" : ref.label, Double(ref.value)))
                    .foregroundStyle(refColor)
                    .lineStyle(style)
                    .annotation(position: .top, alignment: .trailing) {
                        if !ref.label.isEmpty {
                            Text(ref.label).font(.caption2).foregroundStyle(refColor)
                        }
                    }
            } else {
                RuleMark(y: .value(ref.label.isEmpty ? "Threshold" : ref.label, Double(ref.value)))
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

    private func stackedSegments() -> [StackedSegment] {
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
                if v >= 0 {
                    start = posAcc
                    posAcc += v
                    end = posAcc
                } else {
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

private struct CartesianChartAxesModifier: ViewModifier {
    let spec: NveChartSpecModel
    let gridColor: Color
    let domain: ClosedRange<Double>
    let isSparkline: Bool

    func body(content: Content) -> some View {
        let scaled = applyScale(to: content)
        if isSparkline || !spec.showAxes {
            scaled
                .chartXAxis(.hidden)
                .chartYAxis(.hidden)
                .chartLegend(.hidden)
        } else {
            scaled
                .chartXAxis {
                    AxisMarks { value in
                        if spec.showGrid {
                            AxisGridLine().foregroundStyle(gridColor)
                        }
                        if spec.horizontal, let d = value.as(Double.self) {
                            AxisValueLabel(spec.yFormat.format(d))
                        } else {
                            AxisValueLabel()
                        }
                    }
                }
                .chartYAxis {
                    AxisMarks(position: .leading) { value in
                        if spec.showGrid {
                            AxisGridLine().foregroundStyle(gridColor)
                        }
                        if !spec.horizontal, let d = value.as(Double.self) {
                            AxisValueLabel(spec.yFormat.format(d))
                        } else {
                            AxisValueLabel()
                        }
                    }
                }
                .chartLegend(.hidden)
        }
    }

    @ViewBuilder
    private func applyScale<V: View>(to view: V) -> some View {
        if spec.horizontal && (spec.kind == .bar || spec.kind == .stackedBar) {
            if spec.yScale == .log10 {
                view.chartXScale(domain: domain, type: .log)
            } else {
                view.chartXScale(domain: domain)
            }
        } else {
            if spec.yScale == .log10 {
                view.chartYScale(domain: domain, type: .log)
            } else {
                view.chartYScale(domain: domain)
            }
        }
    }
}

private struct NveDiagonalHatchShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        let step: CGFloat = 6
        var x = rect.minX - rect.height
        while x < rect.maxX + rect.height {
            path.move(to: CGPoint(x: x, y: rect.maxY))
            path.addLine(to: CGPoint(x: x + rect.height, y: rect.minY))
            x += step
        }
        return path
    }
}

#if canImport(Accessibility)
/// Native Audio Graph descriptor enabling VoiceOver audio exploration on all 7 chart kinds.
public struct NveChartAXDescriptor: AXChartDescriptorRepresentable {
    public let model: NveChartModel

    public init(model: NveChartModel) {
        self.model = model
    }

    public func makeChartDescriptor() -> AXChartDescriptor {
        let title = !model.title.isEmpty ? model.title : (!model.ariaLabel.isEmpty ? model.ariaLabel : "Chart")
        let domain = NveChartLayout.valueDomain(for: model.spec)
        let format = model.spec.yFormat
        let yAxis = AXNumericDataAxisDescriptor(
            title: model.spec.yTitle.isEmpty ? "Value" : model.spec.yTitle,
            range: domain,
            gridlinePositions: []
        ) { value in
            format.format(value)
        }

        var categoryLabels: [String] = []
        var axSeries: [AXDataSeriesDescriptor] = []

        switch model.spec.kind {
        case .treemap:
            var points: [AXDataPoint] = []
            for group in model.spec.treemapGroups {
                for item in group.items {
                    categoryLabels.append(item.label)
                    points.append(AXDataPoint(
                        x: item.label,
                        y: Double(item.weight),
                        additionalValues: [],
                        label: item.detail.isEmpty ? item.label : "\(item.label): \(item.detail)"
                    ))
                }
            }
            axSeries.append(AXDataSeriesDescriptor(name: title, isContinuous: false, dataPoints: points))
        case .heatmap:
            var points: [AXDataPoint] = []
            for cell in model.spec.heatmapCells {
                let r = Int(cell.row) < model.spec.yLabels.count ? model.spec.yLabels[Int(cell.row)] : "R\(cell.row)"
                let c = Int(cell.col) < model.spec.xLabels.count ? model.spec.xLabels[Int(cell.col)] : "C\(cell.col)"
                let key = "\(r) \(c)"
                categoryLabels.append(key)
                points.append(AXDataPoint(x: key, y: Double(cell.value), additionalValues: [], label: cell.label))
            }
            axSeries.append(AXDataSeriesDescriptor(name: title, isContinuous: false, dataPoints: points))
        default:
            let continuous = model.spec.kind == .line || model.spec.kind == .area || model.spec.kind == .sparkline
            categoryLabels = model.spec.xLabels
            for (sIdx, series) in model.spec.series.enumerated() {
                let pts = series.points.enumerated().map { idx, pt -> AXDataPoint in
                    let xName = !pt.label.isEmpty
                        ? pt.label
                        : (idx < model.spec.xLabels.count ? model.spec.xLabels[idx] : String(idx))
                    if !categoryLabels.contains(xName) { categoryLabels.append(xName) }
                    return AXDataPoint(x: xName, y: Double(pt.y))
                }
                axSeries.append(AXDataSeriesDescriptor(
                    name: series.name.isEmpty ? "Series \(sIdx + 1)" : series.name,
                    isContinuous: continuous,
                    dataPoints: pts
                ))
            }
        }

        let xAxis = AXCategoricalDataAxisDescriptor(
            title: model.spec.xTitle.isEmpty ? "Category" : model.spec.xTitle,
            categoryOrder: categoryLabels
        )
        return AXChartDescriptor(
            title: title,
            summary: model.ariaLabel.isEmpty ? nil : model.ariaLabel,
            xAxis: xAxis,
            yAxis: yAxis,
            additionalAxes: [],
            series: axSeries
        )
    }
}
#endif
#endif
