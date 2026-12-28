#if canImport(SwiftUI) && canImport(Charts)
import Charts
import SwiftUI

@available(iOS 16.0, macOS 13.0, tvOS 16.0, watchOS 9.0, *)
extension NvChartView {
    @ViewBuilder
    var pieDonutChart: some View {
        GeometryReader { geo in
            let w = max(1.0, Double(geo.size.width)), h = max(1.0, Double(geo.size.height))
            // `NvChartView` renders `legendRow` in the outer `VStack`, so use uniform 12px polar
            // margins without double-reserving top legend height.
            let plot = NvChartPlotRect(x: 12.0, y: 12.0, w: max(1.0, w - 24.0), h: max(1.0, h - 24.0))
            ZStack {
                Canvas { ctx, _ in
                    guard let first = model.spec.series.first else { return }
                    let cx = CGFloat(plot.x + plot.w * 0.5), cy = CGFloat(plot.y + plot.h * 0.5)
                    let rOut = max(1, CGFloat(min(plot.w, plot.h)) * 0.5 - 4)
                    let ratio = model.spec.hasPieConfig ? CGFloat(model.spec.innerRadiusRatio) : (model.spec.kind == .donut ? 0.58 : 0)
                    let rIn = rOut * min(max(ratio, 0), 0.95)
                    var total = 0.0, active = 0
                    for pt in first.points where pt.y.isFinite && pt.y > 0 { total += Double(pt.y); active += 1 }
                    guard total > 0 else { return }
                    let tau = Double.pi * 2
                    let padRad = active > 1 ? min(min(max(Double(model.spec.paddingAngle), 0), 45) * (Double.pi / 180), (tau / Double(active)) * 0.45) : 0
                    var cur = -Double.pi / 2
                    for (i, pt) in first.points.enumerated() where pt.y.isFinite && pt.y > 0 {
                        let sw = (Double(pt.y) / total) * tau, hp = min(padRad * 0.5, sw * 0.35), a0 = cur + hp, a1 = cur + sw - hp
                        let slot = pt.colorSlot ?? NvChartColorSlot(rawValue: UInt8(i % 6)) ?? .series0
                        let isSel = model.selected.map { $0.groupIdx == 0 && Int($0.itemIdx) == i } ?? false
                        let isHov = model.hovered.map { $0.groupIdx == 0 && Int($0.itemIdx) == i } ?? false
                        if active == 1 && rIn > 0.5 && (a1 - a0) >= tau - 1e-3 {
                            var ring = Path()
                            ring.addEllipse(in: CGRect(x: cx - rOut, y: cy - rOut, width: rOut * 2, height: rOut * 2))
                            ring.addEllipse(in: CGRect(x: cx - rIn, y: cy - rIn, width: rIn * 2, height: rIn * 2))
                            ctx.fill(ring, with: .color(paletteColor(slot)), style: FillStyle(eoFill: true))
                            if isSel || isHov { ctx.stroke(ring, with: .color(paletteColor(.focus)), lineWidth: isSel ? 2.25 : 1.5) }
                        } else {
                            var p = Path()
                            if rIn > 0.5 {
                                p.addArc(center: CGPoint(x: cx, y: cy), radius: rOut, startAngle: .radians(a0), endAngle: .radians(a1), clockwise: false)
                                p.addArc(center: CGPoint(x: cx, y: cy), radius: rIn, startAngle: .radians(a1), endAngle: .radians(a0), clockwise: true)
                            } else {
                                p.move(to: CGPoint(x: cx, y: cy))
                                p.addArc(center: CGPoint(x: cx, y: cy), radius: rOut, startAngle: .radians(a0), endAngle: .radians(a1), clockwise: false)
                            }
                            p.closeSubpath()
                            ctx.fill(p, with: .color(paletteColor(slot)))
                            if isSel || isHov { ctx.stroke(p, with: .color(paletteColor(.focus)), lineWidth: isSel ? 2.25 : 1.5) }
                        }
                        cur += sw
                    }
                }
                if !model.spec.centerMetric.isEmpty || !model.spec.centerLabel.isEmpty {
                    VStack(spacing: 2) {
                        if !model.spec.centerMetric.isEmpty { Text(model.spec.centerMetric).font(.headline).foregroundStyle(paletteColor(.text)) }
                        if !model.spec.centerLabel.isEmpty { Text(model.spec.centerLabel).font(.caption2).foregroundStyle(paletteColor(.textMuted)) }
                    }
                    .position(x: CGFloat(plot.x + plot.w * 0.5), y: CGFloat(plot.y + plot.h * 0.5))
                    .allowsHitTesting(false)
                }
            }
            .contentShape(Rectangle())
            .onTapGesture { loc in
                guard let onSelect else { return }
                if let hit = NvChartLayout.hitTestPolar(spec: model.spec, plot: plot, x: Double(loc.x), y: Double(loc.y)) {
                    onSelect(hit)
                }
            }
            .accessibilityChildren {
                if let first = model.spec.series.first {
                    let tot = first.points.reduce(0.0) { $0 + ($1.y.isFinite && $1.y > 0 ? Double($1.y) : 0.0) }
                    ForEach(Array(first.points.enumerated()), id: \.offset) { idx, pt in
                        if pt.y.isFinite && pt.y > 0 {
                            let lbl = !pt.label.isEmpty ? pt.label : (idx < model.spec.xLabels.count && !model.spec.xLabels[idx].isEmpty ? model.spec.xLabels[idx] : "Slice \(idx + 1)")
                            let pct = tot > 0 ? String(format: "%.1f%%", (Double(pt.y) / tot) * 100.0) : ""
                            let isSel = model.selected.map { $0.groupIdx == 0 && Int($0.itemIdx) == idx } ?? false
                            Button(lbl) {
                                if let onSelect, let item = UInt16(exactly: idx) { onSelect(NvChartSelection(groupIdx: 0, itemIdx: item)) }
                            }
                            .accessibilityLabel(lbl)
                            .accessibilityValue("\(model.spec.yFormat.format(Double(pt.y))) (\(pct))")
                            .accessibilityAddTraits(isSel ? .isSelected : [])
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    var composedChart: some View {
        let dom1 = NvChartLayout.valueDomain(for: model.spec), hasY2 = model.spec.hasSecondaryYAxis
        let dom2 = hasY2 ? NvChartLayout.secondaryValueDomain(for: model.spec) : dom1
        let y1IsLog = model.spec.yScale == .log10
        let scaleToY1: (Double, Bool) -> Double = { v, isSec in
            guard isSec && hasY2 else { return v }
            let frac = NvChartLayout.mapAxisValue(v, domain: dom2, scale: model.spec.y2Scale)
            if y1IsLog {
                let lo = log10(max(dom1.lowerBound, 1e-12)), hi = log10(max(dom1.upperBound, dom1.lowerBound * 10))
                return pow(10.0, lo + frac * (hi - lo))
            }
            return dom1.lowerBound + frac * (dom1.upperBound - dom1.lowerBound)
        }
        let y2Mid = model.spec.y2Scale == .log10 ? sqrt(max(dom2.lowerBound, 1e-12) * max(dom2.upperBound, 1e-12)) : (dom2.lowerBound + dom2.upperBound) * 0.5
        let categoryLabel: (Int, Int) -> String = { sIdx, pIdx in
            if sIdx < model.spec.series.count, pIdx < model.spec.series[sIdx].points.count {
                let lbl = model.spec.series[sIdx].points[pIdx].label
                if !lbl.isEmpty { return lbl }
            }
            return (pIdx < model.spec.xLabels.count && !model.spec.xLabels[pIdx].isEmpty) ? model.spec.xLabels[pIdx] : "\(pIdx + 1)"
        }
        let stackedRanges: [(Int, Int, Double, Double)] = {
            var out: [(Int, Int, Double, Double)] = []
            let cats = NvChartLayout.categoryCount(model.spec)
            for isSec in [false, true] {
                let sc = (isSec && hasY2) ? model.spec.y2Scale : model.spec.yScale, dom = (isSec && hasY2) ? dom2 : dom1
                let idxs = model.spec.series.indices.filter { model.spec.series[$0].isStackedBarInComposed && model.spec.series[$0].secondaryAxis == isSec }
                guard !idxs.isEmpty else { continue }
                for ci in 0..<cats {
                    var pos = 0.0, neg = 0.0
                    for si in idxs where ci < model.spec.series[si].points.count {
                        let v = Double(model.spec.series[si].points[ci].y)
                        guard v.isFinite, sc == .log10 ? (v > 0) : (v != 0) else { continue }
                        let v0 = v >= 0 ? (sc == .log10 && pos == 0 ? dom.lowerBound : pos) : (neg + v), v1 = v >= 0 ? (pos + v) : neg
                        if v >= 0 { pos += v } else { neg += v }
                        out.append((si, ci, scaleToY1(v0, isSec), scaleToY1(v1, isSec)))
                    }
                }
            }
            return out
        }()
        HStack(spacing: 2) {
            Chart {
                ForEach(Array(model.spec.series.enumerated()), id: \.offset) { idx, series in
                    let col = paletteColor(series.colorSlot), key = "\(idx):\(series.name.isEmpty ? "Series \(idx + 1)" : series.name)"
                    let sc = (series.secondaryAxis && hasY2) ? model.spec.y2Scale : model.spec.yScale
                    let interp: InterpolationMethod = series.smooth ? .monotone : .linear
                    ForEach(Array(series.points.enumerated()), id: \.offset) { pIdx, pt in
                        if pt.y.isFinite && (sc != .log10 || pt.y > 0) {
                            let cat = categoryLabel(idx, pIdx)
                            let isSel = model.selected.map { Int($0.groupIdx) == idx && Int($0.itemIdx) == pIdx } ?? false
                            let isHov = model.hovered.map { Int($0.groupIdx) == idx && Int($0.itemIdx) == pIdx } ?? false
                            if series.isStackedBarInComposed {
                                if let seg = stackedRanges.first(where: { $0.0 == idx && $0.1 == pIdx }) {
                                    BarMark(x: .value("Category", cat), yStart: .value("Start", seg.2), yEnd: .value("End", seg.3))
                                        .foregroundStyle(isSel ? paletteColor(.focus) : paletteColor(pt.colorSlot ?? series.colorSlot))
                                        .position(by: .value("Lane", series.secondaryAxis ? "stack-r" : "stack-l"))
                                }
                            } else if series.isBarInComposed {
                                let y0 = scaleToY1(sc == .log10 ? (series.secondaryAxis && hasY2 ? dom2.lowerBound : dom1.lowerBound) : 0.0, series.secondaryAxis)
                                let y1 = scaleToY1(Double(pt.y), series.secondaryAxis)
                                BarMark(x: .value("Category", cat), yStart: .value("Start", y0), yEnd: .value("End", y1))
                                    .foregroundStyle(isSel ? paletteColor(.focus) : paletteColor(pt.colorSlot ?? series.colorSlot))
                                    .position(by: .value("Lane", "bar-\(idx)"))
                            } else {
                                let yVal = scaleToY1(Double(pt.y), series.secondaryAxis)
                                if series.seriesKind == 4 || series.areaFill {
                                    AreaMark(x: .value("Category", cat), y: .value("Value", yVal), series: .value("Series", key))
                                        .foregroundStyle(col.opacity(0.22)).interpolationMethod(interp)
                                }
                                LineMark(x: .value("Category", cat), y: .value("Value", yVal), series: .value("Series", key))
                                    .foregroundStyle(col).interpolationMethod(interp)
                                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round, dash: series.dashed ? [5, 3] : []))
                                if pt.colorSlot != nil || isSel || isHov {
                                    PointMark(x: .value("Category", cat), y: .value("Value", yVal))
                                        .foregroundStyle((isSel || isHov) ? paletteColor(.focus) : paletteColor(pt.colorSlot ?? series.colorSlot))
                                        .symbolSize((isSel || isHov) ? 52 : 28)
                                }
                            }
                        }
                    }
                }
                ForEach(Array(model.spec.referenceLines.enumerated()), id: \.offset) { _, ref in
                    let isY2 = ref.axis == NvChartSpecModel.axisY2 && hasY2
                    if (ref.axis == NvChartSpecModel.axisY || isY2) && ref.value.isFinite {
                        let sc = isY2 ? model.spec.y2Scale : model.spec.yScale
                        if sc != .log10 || ref.value > 0 {
                            RuleMark(y: .value("Reference", scaleToY1(Double(ref.value), isY2)))
                                .foregroundStyle(paletteColor(ref.colorSlot))
                                .lineStyle(StrokeStyle(lineWidth: 1.5, dash: ref.dashed ? [5, 4] : []))
                        }
                    }
                }
                if model.spec.showCrosshair, let hov = model.hovered {
                    let cat = categoryLabel(Int(hov.groupIdx), Int(hov.itemIdx))
                    RuleMark(x: .value("Hover", cat)).foregroundStyle(paletteColor(.focus)).lineStyle(StrokeStyle(lineWidth: 1, dash: [3, 3]))
                }
            }
            .chartYScale(domain: dom1, type: y1IsLog ? .log : .linear)
            .chartYAxis(model.spec.showAxes ? .automatic : .hidden)
            .chartXAxis(model.spec.showAxes ? .automatic : .hidden)
            .chartOverlay { proxy in
                GeometryReader { overlayGeo in
                    let plotFrame = overlayGeo[proxy.plotAreaFrame]
                    Color.clear.contentShape(Rectangle()).onTapGesture { loc in
                        guard let onSelect, plotFrame.width > 1, plotFrame.height > 1 else { return }
                        let frame = NvChartLayout.computeChartFrame(spec: model.spec, width: Double(overlayGeo.size.width), height: Double(overlayGeo.size.height))
                        let nx = (Double(loc.x) - Double(plotFrame.minX)) / Double(plotFrame.width)
                        let ny = (Double(loc.y) - Double(plotFrame.minY)) / Double(plotFrame.height)
                        if let hit = NvChartLayout.hitTestChart(spec: model.spec, width: Double(overlayGeo.size.width), height: Double(overlayGeo.size.height), x: frame.plot.x + nx * frame.plot.w, y: frame.plot.y + ny * frame.plot.h) {
                            onSelect(hit)
                        }
                    }
                }
            }
            if hasY2 && model.spec.showAxes {
                VStack {
                    Text(model.spec.y2Format.format(dom2.upperBound)).font(.caption2).foregroundStyle(paletteColor(.textMuted))
                    Spacer()
                    Text(model.spec.y2Format.format(y2Mid)).font(.caption2).foregroundStyle(paletteColor(.textMuted))
                    Spacer()
                    Text(model.spec.y2Format.format(dom2.lowerBound)).font(.caption2).foregroundStyle(paletteColor(.textMuted))
                }.frame(width: 40).padding(.vertical, 8)
            }
        }
    }
}
#endif
