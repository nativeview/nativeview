#if canImport(SwiftUI) && canImport(Charts)
import Charts
import SwiftUI
#if canImport(Accessibility)
import Accessibility
#endif

struct CartesianChartAxesModifier: ViewModifier {
    let spec: NveChartSpecModel
    let gridColor: Color
    let domain: ClosedRange<Double>
    let isSparkline: Bool

    private var isHorizontalBar: Bool {
        spec.horizontal && (spec.kind == .bar || spec.kind == .stackedBar)
    }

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
                        if isHorizontalBar, let d = value.as(Double.self) {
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
                        if !isHorizontalBar, let d = value.as(Double.self) {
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
        if isHorizontalBar {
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

struct NveDiagonalHatchShape: Shape {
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

struct NveChartSelectableOverlay<Content: View>: View {
    let alignment: Alignment
    let isSelected: Bool
    let focusColor: Color
    let selection: NveChartSelection?
    let onSelect: (@Sendable (NveChartSelection) -> Void)?
    let accessibilityLabel: String
    let accessibilityValue: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        let overlay = ZStack(alignment: alignment) {
            Color.clear
            content()
            if isSelected {
                RoundedRectangle(cornerRadius: 3)
                    .strokeBorder(focusColor, lineWidth: 2.25)
            }
        }
        if let onSelect, let selection {
            Button {
                onSelect(selection)
            } label: {
                overlay.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(accessibilityLabel)
            .accessibilityValue(accessibilityValue)
            .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
        } else {
            overlay
        }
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
        let domain = NveChartLayout.accessibilityValueDomain(for: model.spec)
        let format = model.spec.yFormat
        let yAxis = AXNumericDataAxisDescriptor(
            title: model.spec.yTitle.isEmpty ? "Value" : model.spec.yTitle,
            range: domain,
            gridlinePositions: []
        ) { value in
            format.format(value)
        }

        var categoryLabels: [String] = []
        var seenCategories = Set<String>()
        var axSeries: [AXDataSeriesDescriptor] = []

        func appendCategory(_ label: String) {
            if seenCategories.insert(label).inserted {
                categoryLabels.append(label)
            }
        }

        switch model.spec.kind {
        case .treemap:
            var points: [AXDataPoint] = []
            for group in model.spec.treemapGroups {
                for item in group.items {
                    appendCategory(item.label)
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
                appendCategory(key)
                points.append(AXDataPoint(x: key, y: Double(cell.value), additionalValues: [], label: cell.label))
            }
            axSeries.append(AXDataSeriesDescriptor(name: title, isContinuous: false, dataPoints: points))
        default:
            let continuous = model.spec.kind == .line || model.spec.kind == .area || model.spec.kind == .sparkline
            for lbl in model.spec.xLabels {
                appendCategory(lbl)
            }
            for (sIdx, series) in model.spec.series.enumerated() {
                let pts = series.points.enumerated().map { idx, pt -> AXDataPoint in
                    let xName = !pt.label.isEmpty
                        ? pt.label
                        : (idx < model.spec.xLabels.count ? model.spec.xLabels[idx] : String(idx))
                    appendCategory(xName)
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
