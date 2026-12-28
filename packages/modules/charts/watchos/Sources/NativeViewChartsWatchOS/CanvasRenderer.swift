import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewHost
import SwiftUI

/// Pure SwiftUI `GraphicsContext` renderer for all 10 `NvChartKind`s reusing `NvChartModel`,
/// `NvChartPalette`, `NvChartLayout`, and `NvAxisFormat` from `NativeViewChartsApple`.
public enum NvChartCanvasRenderer {
    public static func draw(_ model: NvChartModel, in rect: CGRect, cornerRadius: CGFloat, into context: inout GraphicsContext) {
        if cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: rect, cornerRadius: cornerRadius))
            draw(model, in: rect, into: &clipped)
        } else {
            draw(model, in: rect, into: &context)
        }
    }

    public static func draw(_ model: NvChartModel, in rect: CGRect, into context: inout GraphicsContext) {
        let (w, h) = (rect.width, rect.height)
        guard w.isFinite, h.isFinite, w > 1, h > 1 else { return }
        let (spec, pal) = (model.spec, model.palette)
        context.fill(Path(roundedRect: rect, cornerRadius: min(6.0, min(w, h) * 0.5)), with: .color(color(pal.bg)))
        let lf = NvChartLayout.computeChartFrame(spec: spec, width: Double(w), height: Double(h))
        let plot = CGRect(x: rect.minX + CGFloat(lf.plot.x), y: rect.minY + CGFloat(lf.plot.y), width: CGFloat(lf.plot.w), height: CGFloat(lf.plot.h))
        if let ly = lf.legendY { drawLegend(spec: spec, pal: pal, startX: plot.minX, y: rect.minY + CGFloat(ly), maxX: rect.maxX - 8, into: &context) }
        switch spec.kind {
        case .bar, .stackedBar, .composed:
            drawBars(spec: spec, pal: pal, bounds: rect, plot: plot, into: &context)
            if spec.kind == .composed { drawLines(spec: spec, pal: pal, bounds: rect, plot: plot, into: &context) }
        case .line, .area, .sparkline: drawLines(spec: spec, pal: pal, bounds: rect, plot: plot, into: &context)
        case .pie, .donut: drawPie(spec: spec, pal: pal, plot: plot, selected: model.selected, into: &context)
        case .treemap: drawTreemap(spec: spec, pal: pal, plot: plot, selected: model.selected, into: &context)
        case .heatmap: drawHeatmap(spec: spec, pal: pal, bounds: rect, plot: plot, selected: model.selected, into: &context)
        }
    }

    private static func mapVal(_ v: Double, _ dom: ClosedRange<Double>, _ sc: NvAxisScale) -> CGFloat {
        CGFloat(NvChartLayout.mapAxisValue(v, domain: dom, scale: sc))
    }

    private static func fillBar(_ r: CGRect, _ rgba: Rgba, into ctx: inout GraphicsContext) {
        guard r.width > 0, r.height > 0 else { return }
        ctx.fill(Path(roundedRect: r, cornerRadius: min(min(r.width, r.height) * 0.5, 3)), with: .color(color(rgba)))
    }

    private static func drawLegend(spec: NvChartSpecModel, pal: NvChartPalette, startX: CGFloat, y: CGFloat, maxX: CGFloat, into ctx: inout GraphicsContext) {
        var cx = startX
        func paintItem(_ name: String, _ slot: NvChartColorSlot, into ctx: inout GraphicsContext) -> Bool {
            guard !name.isEmpty, cx + 16 <= maxX else { return cx + 16 <= maxX }
            ctx.fill(Path(roundedRect: CGRect(x: cx, y: y - 4, width: 8, height: 8), cornerRadius: 2), with: .color(color(pal.color(slot))))
            cx += 12
            let res = ctx.resolve(Text(name).font(.system(size: 10, weight: .medium)).foregroundColor(color(pal.textMuted)))
            let sz = res.measure(in: CGSize(width: max(1, maxX - cx), height: 16))
            ctx.draw(res, at: CGPoint(x: cx, y: y), anchor: .leading)
            cx += sz.width + 12
            return true
        }
        if (spec.kind == .pie || spec.kind == .donut), let first = spec.series.first {
            for (i, pt) in first.points.enumerated() {
                let lbl = !pt.label.isEmpty ? pt.label : (i < spec.xLabels.count ? spec.xLabels[i] : "")
                let slot = pt.colorSlot ?? NvChartColorSlot(rawValue: UInt8(i % 6)) ?? .series0
                if !paintItem(lbl, slot, into: &ctx) { break }
            }
        } else {
            for s in spec.series where !paintItem(s.name, s.colorSlot, into: &ctx) { break }
        }
    }

    private static func drawPie(spec: NvChartSpecModel, pal: NvChartPalette, plot: CGRect, selected: NvChartSelection?, into ctx: inout GraphicsContext) {
        guard let first = spec.series.first else { return }
        let (cx, cy, rOut) = (plot.midX, plot.midY, max(1, min(plot.width, plot.height) * 0.5 - 4))
        let ratio = spec.hasPieConfig ? CGFloat(spec.innerRadiusRatio) : (spec.kind == .donut ? 0.58 : 0)
        let rIn = rOut * min(max(ratio, 0), 0.95)
        var total = 0.0, active = 0
        for pt in first.points where pt.y.isFinite && pt.y > 0 { total += Double(pt.y); active += 1 }
        let tau = Double.pi * 2
        let padRad = active > 1 ? min(min(max(Double(spec.paddingAngle), 0), 45) * (Double.pi / 180), (tau / Double(active)) * 0.45) : 0
        var cur = -Double.pi / 2
        for (i, pt) in first.points.enumerated() where total > 0 && pt.y.isFinite && pt.y > 0 {
            let sw = (Double(pt.y) / total) * tau, hp = min(padRad * 0.5, sw * 0.35), a0 = cur + hp, a1 = cur + sw - hp
            let slot = pt.colorSlot ?? NvChartColorSlot(rawValue: UInt8(i % 6)) ?? .series0
            let isSel = selected.map { $0.groupIdx == 0 && Int($0.itemIdx) == i } ?? false
            if active == 1 && rIn > 0.5 && (a1 - a0) >= tau - 1e-3 {
                var ring = Path()
                ring.addEllipse(in: CGRect(x: cx - rOut, y: cy - rOut, width: rOut * 2, height: rOut * 2))
                ring.addEllipse(in: CGRect(x: cx - rIn, y: cy - rIn, width: rIn * 2, height: rIn * 2))
                ctx.fill(ring, with: .color(color(pal.color(slot))), style: FillStyle(eoFill: true))
                if isSel { ctx.stroke(ring, with: .color(color(pal.focus)), lineWidth: 2.25) }
            } else {
                var p = Path()
                p.addArc(center: CGPoint(x: cx, y: cy), radius: rOut, startAngle: .radians(a0), endAngle: .radians(a1), clockwise: false)
                if rIn > 0.5 { p.addArc(center: CGPoint(x: cx, y: cy), radius: rIn, startAngle: .radians(a1), endAngle: .radians(a0), clockwise: true) } else { p.addLine(to: CGPoint(x: cx, y: cy)) }
                p.closeSubpath()
                ctx.fill(p, with: .color(color(pal.color(slot))))
                if isSel { ctx.stroke(p, with: .color(color(pal.focus)), lineWidth: 2.25) }
            }
            cur += sw
        }
        if !spec.centerMetric.isEmpty {
            let m = ctx.resolve(Text(spec.centerMetric).font(.system(size: 13, weight: .semibold)).foregroundColor(color(pal.text)))
            ctx.draw(m, at: CGPoint(x: cx, y: spec.centerLabel.isEmpty ? cy : cy - 6), anchor: .center)
        }
        if !spec.centerLabel.isEmpty {
            let l = ctx.resolve(Text(spec.centerLabel).font(.system(size: 9)).foregroundColor(color(pal.textMuted)))
            ctx.draw(l, at: CGPoint(x: cx, y: spec.centerMetric.isEmpty ? cy : cy + 8), anchor: .center)
        }
    }

    private static func drawAxisTitles(spec: NvChartSpecModel, pal: NvChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext) {
        if !spec.xTitle.isEmpty {
            ctx.draw(ctx.resolve(Text(spec.xTitle).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: CGPoint(x: plot.midX, y: bounds.maxY - 2), anchor: .bottom)
        }
        if !spec.yTitle.isEmpty {
            var rot = ctx
            rot.translateBy(x: bounds.minX + 8, y: plot.midY)
            rot.rotate(by: .degrees(-90))
            rot.draw(ctx.resolve(Text(spec.yTitle).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: .zero, anchor: .center)
        }
    }

    private static func drawAxesAndGrid(spec: NvChartSpecModel, pal: NvChartPalette, bounds: CGRect, plot: CGRect, domain: ClosedRange<Double>, isBar: Bool, into ctx: inout GraphicsContext) {
        let gridStroke = StrokeStyle(lineWidth: 1), horiz = spec.horizontal && isBar
        for i in 0...4 {
            let t = CGFloat(i) / 4.0
            let val = spec.yScale == .log10
                ? pow(10.0, log10(max(domain.lowerBound, 1e-12)) + Double(t) * (log10(max(domain.upperBound, 1e-11)) - log10(max(domain.lowerBound, 1e-12))))
                : domain.lowerBound + Double(t) * (domain.upperBound - domain.lowerBound)
            if horiz {
                let x = plot.minX + t * plot.width
                if spec.showGrid { var p = Path(); p.move(to: CGPoint(x: x, y: plot.minY)); p.addLine(to: CGPoint(x: x, y: plot.maxY)); ctx.stroke(p, with: .color(color(pal.grid)), style: gridStroke) }
                if spec.showAxes { ctx.draw(ctx.resolve(Text(spec.yFormat.format(val)).font(.system(size: 9).monospacedDigit()).foregroundColor(color(pal.textMuted))), at: CGPoint(x: x, y: plot.maxY + 4), anchor: .top) }
            } else {
                let y = plot.maxY - t * plot.height
                if spec.showGrid { var p = Path(); p.move(to: CGPoint(x: plot.minX, y: y)); p.addLine(to: CGPoint(x: plot.maxX, y: y)); ctx.stroke(p, with: .color(color(pal.grid)), style: gridStroke) }
                if spec.showAxes { ctx.draw(ctx.resolve(Text(spec.yFormat.format(val)).font(.system(size: 9).monospacedDigit()).foregroundColor(color(pal.textMuted))), at: CGPoint(x: plot.minX - 6, y: y), anchor: .trailing) }
            }
        }
        guard spec.showAxes else { return }
        let cats = NvChartLayout.categoryCount(spec)
        if horiz, cats > 0 {
            let slotH = plot.height / CGFloat(cats), step = max(1, Int(ceil(Double(cats) / max(1.0, Double(plot.height / 14.0)))))
            for i in stride(from: 0, to: cats, by: step) where i < spec.xLabels.count && !spec.xLabels[i].isEmpty {
                ctx.draw(ctx.resolve(Text(spec.xLabels[i]).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: CGPoint(x: plot.minX - 6, y: plot.minY + (CGFloat(i) + 0.5) * slotH), anchor: .trailing)
            }
        } else if !horiz {
            var axis = Path(); axis.move(to: CGPoint(x: plot.minX, y: plot.maxY)); axis.addLine(to: CGPoint(x: plot.maxX, y: plot.maxY))
            ctx.stroke(axis, with: .color(color(pal.axis)), style: gridStroke)
            if cats > 0 {
                let step = max(1, Int(ceil(Double(cats) / max(1.0, Double(plot.width / 56.0)))))
                for i in stride(from: 0, to: cats, by: step) where i < spec.xLabels.count && !spec.xLabels[i].isEmpty {
                    let cx = isBar ? plot.minX + (CGFloat(i) + 0.5) * (plot.width / CGFloat(cats)) : (cats > 1 ? plot.minX + CGFloat(i) / CGFloat(cats - 1) * plot.width : plot.midX)
                    ctx.draw(ctx.resolve(Text(spec.xLabels[i]).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: CGPoint(x: cx, y: plot.maxY + 4), anchor: .top)
                }
            }
        }
        drawAxisTitles(spec: spec, pal: pal, bounds: bounds, plot: plot, into: &ctx)
    }

    private static func drawReferenceLines(spec: NvChartSpecModel, pal: NvChartPalette, plot: CGRect, domain: ClosedRange<Double>, domain2: ClosedRange<Double>? = nil, into ctx: inout GraphicsContext) {
        let horiz = spec.horizontal && (spec.kind == .bar || spec.kind == .stackedBar)
        for ref in spec.referenceLines where ref.value.isFinite {
            let isY2 = ref.axis == NvChartSpecModel.axisY2 && domain2 != nil
            guard ref.axis == NvChartSpecModel.axisY || isY2 else { continue }
            let sc = isY2 ? spec.y2Scale : spec.yScale, dom = isY2 ? (domain2 ?? domain) : domain
            guard sc != .log10 || ref.value > 0 else { continue }
            let frac = mapVal(Double(ref.value), dom, sc)
            var p = Path()
            if horiz { let x = plot.minX + frac * plot.width; p.move(to: CGPoint(x: x, y: plot.minY)); p.addLine(to: CGPoint(x: x, y: plot.maxY)) }
            else { let y = plot.maxY - frac * plot.height; p.move(to: CGPoint(x: plot.minX, y: y)); p.addLine(to: CGPoint(x: plot.maxX, y: y)) }
            ctx.stroke(p, with: .color(color(pal.color(ref.colorSlot))), style: StrokeStyle(lineWidth: 1.5, dash: ref.dashed ? [5, 4] : []))
        }
    }

    private static func drawBars(spec: NvChartSpecModel, pal: NvChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext) {
        let domain = NvChartLayout.valueDomain(for: spec), cats = NvChartLayout.categoryCount(spec)
        let composed = spec.kind == .composed, hasY2 = spec.hasSecondaryYAxis
        let dom2 = hasY2 ? NvChartLayout.secondaryValueDomain(for: spec) : domain
        let barIndices = spec.series.indices.filter { !composed || spec.series[$0].isBarInComposed }
        drawAxesAndGrid(spec: spec, pal: pal, bounds: bounds, plot: plot, domain: domain, isBar: !composed || !barIndices.isEmpty, into: &ctx)
        guard cats > 0, !barIndices.isEmpty else {
            if !composed { drawReferenceLines(spec: spec, pal: pal, plot: plot, domain: domain, domain2: hasY2 ? dom2 : nil, into: &ctx) }
            return
        }
        let stacked = spec.kind == .stackedBar, isLog = spec.yScale == .log10
        let zeroFrac: CGFloat = isLog ? 0 : mapVal(0.0, domain, spec.yScale)
        if spec.horizontal && !composed {
            let slotH = plot.height / CGFloat(cats), padY = min(max(slotH * 0.16, 2), 10), availH = max(slotH - padY * 2, 2), zeroX = plot.minX + zeroFrac * plot.width
            for ci in 0..<cats {
                let baseY = plot.minY + CGFloat(ci) * slotH + padY
                if stacked {
                    var pos = 0.0, neg = 0.0
                    for s in spec.series where ci < s.points.count {
                        let v = Double(s.points[ci].y); guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let v0 = v >= 0 ? (isLog && pos == 0 ? domain.lowerBound : pos) : (neg + v), v1 = v >= 0 ? (pos + v) : neg
                        if v >= 0 { pos += v } else { neg += v }
                        let x0 = plot.minX + mapVal(v0, domain, spec.yScale) * plot.width, x1 = plot.minX + mapVal(v1, domain, spec.yScale) * plot.width
                        let bx = min(max(min(x0, x1), plot.minX), plot.maxX), bw = min(max(abs(x1 - x0), 1), plot.maxX - bx)
                        fillBar(CGRect(x: bx, y: baseY, width: bw, height: availH), pal.color(s.points[ci].colorSlot ?? s.colorSlot), into: &ctx)
                    }
                } else {
                    let gap: CGFloat = barIndices.count > 1 ? 2 : 0, barH = max((availH - gap * CGFloat(barIndices.count - 1)) / CGFloat(barIndices.count), 2)
                    for (si, s) in spec.series.enumerated() where ci < s.points.count {
                        let v = Double(s.points[ci].y); guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let vx = plot.minX + mapVal(v, domain, spec.yScale) * plot.width
                        let bw = v >= 0 ? min(max(vx - zeroX, 2), plot.maxX - zeroX) : min(max(zeroX - vx, 2), zeroX - plot.minX)
                        fillBar(CGRect(x: v >= 0 ? zeroX : zeroX - bw, y: baseY + CGFloat(si) * (barH + gap), width: bw, height: barH), pal.color(s.points[ci].colorSlot ?? s.colorSlot), into: &ctx)
                    }
                }
            }
        } else {
            let slotW = plot.width / CGFloat(cats), padX = min(max(slotW * 0.16, 2), 12), availW = max(slotW - padX * 2, 2)
            for ci in 0..<cats {
                let baseX = plot.minX + CGFloat(ci) * slotW + padX
                if stacked {
                    var pos = 0.0, neg = 0.0
                    for s in spec.series where ci < s.points.count {
                        let v = Double(s.points[ci].y); guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let v0 = v >= 0 ? (isLog && pos == 0 ? domain.lowerBound : pos) : (neg + v), v1 = v >= 0 ? (pos + v) : neg
                        if v >= 0 { pos += v } else { neg += v }
                        let y0 = plot.maxY - mapVal(v0, domain, spec.yScale) * plot.height, y1 = plot.maxY - mapVal(v1, domain, spec.yScale) * plot.height
                        let yHi = min(max(max(y0, y1), plot.minY), plot.maxY), bh = min(max(abs(y1 - y0), 1), yHi - plot.minY)
                        fillBar(CGRect(x: baseX, y: yHi - bh, width: availW, height: bh), pal.color(s.points[ci].colorSlot ?? s.colorSlot), into: &ctx)
                    }
                } else {
                    let stackedL = composed ? barIndices.filter { spec.series[$0].isStackedBarInComposed && !spec.series[$0].secondaryAxis } : []
                    let stackedR = composed ? barIndices.filter { spec.series[$0].isStackedBarInComposed && spec.series[$0].secondaryAxis } : []
                    let grouped = composed ? barIndices.filter { !spec.series[$0].isStackedBarInComposed } : barIndices
                    let totalLanes = grouped.count + (stackedL.isEmpty ? 0 : 1) + (stackedR.isEmpty ? 0 : 1)
                    let gap: CGFloat = totalLanes > 1 ? 2 : 0, barW = max((availW - gap * CGFloat(max(totalLanes - 1, 0))) / CGFloat(max(totalLanes, 1)), 2)
                    var lane = 0
                    for (stackGroup, isSec) in [(stackedL, false), (stackedR, true)] where !stackGroup.isEmpty {
                        let lx = baseX + CGFloat(lane) * (barW + gap); lane += 1
                        let sc = (isSec && hasY2) ? spec.y2Scale : spec.yScale, dom = (isSec && hasY2) ? dom2 : domain
                        var pos = 0.0, neg = 0.0
                        for si in stackGroup where ci < spec.series[si].points.count {
                            let s = spec.series[si], v = Double(s.points[ci].y); guard v.isFinite, sc == .log10 ? (v > 0) : (v != 0) else { continue }
                            let v0 = v >= 0 ? (sc == .log10 && pos == 0 ? dom.lowerBound : pos) : (neg + v), v1 = v >= 0 ? (pos + v) : neg
                            if v >= 0 { pos += v } else { neg += v }
                            let y0 = plot.maxY - mapVal(v0, dom, sc) * plot.height, y1 = plot.maxY - mapVal(v1, dom, sc) * plot.height
                            fillBar(CGRect(x: lx, y: min(y0, y1), width: barW, height: max(abs(y1 - y0), 1)), pal.color(s.points[ci].colorSlot ?? s.colorSlot), into: &ctx)
                        }
                    }
                    for si in grouped {
                        let myLane = lane; lane += 1
                        guard ci < spec.series[si].points.count else { continue }
                        let s = spec.series[si], v = Double(s.points[ci].y), useY2 = composed && s.secondaryAxis && hasY2
                        let sc = useY2 ? spec.y2Scale : spec.yScale, dom = useY2 ? dom2 : domain
                        guard v.isFinite, sc == .log10 ? (v > 0) : (v != 0) else { continue }
                        let zy = plot.maxY - (sc == .log10 ? 0 : mapVal(0.0, dom, sc)) * plot.height
                        let vy = plot.maxY - mapVal(v, dom, sc) * plot.height
                        let bh = v >= 0 ? min(max(zy - vy, 2), zy - plot.minY) : min(max(vy - zy, 2), plot.maxY - zy)
                        fillBar(CGRect(x: baseX + CGFloat(myLane) * (barW + gap), y: v >= 0 ? zy - bh : zy, width: barW, height: bh), pal.color(s.points[ci].colorSlot ?? s.colorSlot), into: &ctx)
                    }
                }
            }
        }
        if !composed { drawReferenceLines(spec: spec, pal: pal, plot: plot, domain: domain, domain2: hasY2 ? dom2 : nil, into: &ctx) }
    }

    private static func drawLines(spec: NvChartSpecModel, pal: NvChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext) {
        let domain = NvChartLayout.valueDomain(for: spec), composed = spec.kind == .composed, hasY2 = spec.hasSecondaryYAxis
        let dom2 = hasY2 ? NvChartLayout.secondaryValueDomain(for: spec) : domain
        if spec.kind != .sparkline && !composed { drawAxesAndGrid(spec: spec, pal: pal, bounds: bounds, plot: plot, domain: domain, isBar: false, into: &ctx) }
        let cats = NvChartLayout.categoryCount(spec), hasBars = composed && spec.series.contains(where: \.isBarInComposed)
        let lineW: CGFloat = spec.kind == .sparkline ? 1.75 : 2.0
        for s in spec.series {
            if composed && s.isBarInComposed { continue }
            let useY2 = composed && s.secondaryAxis && hasY2, sc = useY2 ? spec.y2Scale : spec.yScale, dom = useY2 ? dom2 : domain
            var pts: [CGPoint] = []
            pts.reserveCapacity(s.points.count)
            for (idx, pt) in s.points.enumerated() where pt.y.isFinite && (sc != .log10 || pt.y > 0) {
                let x = hasBars ? (plot.minX + (CGFloat(idx) + 0.5) * (plot.width / CGFloat(max(cats, 1)))) : (cats > 1 ? plot.minX + CGFloat(idx) / CGFloat(cats - 1) * plot.width : plot.midX)
                pts.append(CGPoint(x: x, y: plot.maxY - mapVal(Double(pt.y), dom, sc) * plot.height))
            }
            guard !pts.isEmpty else { continue }
            let baseRgba = pal.color(s.colorSlot)
            if (spec.kind == .area || s.seriesKind == 4 || s.areaFill) && pts.count >= 2 {
                var area = Path(); area.move(to: CGPoint(x: pts[0].x, y: plot.maxY))
                for p in pts { area.addLine(to: p) }
                area.addLine(to: CGPoint(x: pts[pts.count - 1].x, y: plot.maxY)); area.closeSubpath()
                ctx.fill(area, with: .color(color(baseRgba, alphaScale: 0.16)))
            }
            if pts.count >= 2 {
                var line = Path(); line.move(to: pts[0]); for p in pts.dropFirst() { line.addLine(to: p) }
                ctx.stroke(line, with: .color(color(baseRgba)), style: StrokeStyle(lineWidth: lineW, lineCap: .round, lineJoin: .round, dash: s.dashed ? [5, 3] : []))
            } else {
                ctx.fill(Path(ellipseIn: CGRect(x: pts[0].x - 3, y: pts[0].y - 3, width: 6, height: 6)), with: .color(color(baseRgba)))
            }
        }
        if spec.kind != .sparkline { drawReferenceLines(spec: spec, pal: pal, plot: plot, domain: domain, domain2: hasY2 ? dom2 : nil, into: &ctx) }
    }

    private static func drawTreemap(spec: NvChartSpecModel, pal: NvChartPalette, plot: CGRect, selected: NvChartSelection?, into ctx: inout GraphicsContext) {
        let layout = NvChartLayout.computeTreemap(spec: spec, refWidth: Double(plot.width), refHeight: Double(plot.height))
        for g in layout.groups {
            let gr = CGRect(x: plot.minX + CGFloat(g.rect.x) * plot.width, y: plot.minY + CGFloat(g.rect.y) * plot.height, width: CGFloat(g.rect.w) * plot.width, height: CGFloat(g.rect.h) * plot.height)
            guard gr.width >= 1, gr.height >= 1 else { continue }
            let path = Path(roundedRect: gr, cornerRadius: 6)
            ctx.fill(path, with: .color(color(pal.surface))); ctx.stroke(path, with: .color(color(pal.grid)), lineWidth: 1)
        }
        for tile in layout.tiles {
            let tr = CGRect(x: plot.minX + CGFloat(tile.rect.x) * plot.width, y: plot.minY + CGFloat(tile.rect.y) * plot.height, width: CGFloat(tile.rect.w) * plot.width, height: CGFloat(tile.rect.h) * plot.height)
            guard tr.width >= 1, tr.height >= 1 else { continue }
            let isSel = selected.map { Int($0.groupIdx) == tile.groupIdx && Int($0.itemIdx) == tile.itemIdx } ?? false
            let rgba = pal.color(tile.colorSlot), path = Path(roundedRect: tr, cornerRadius: 4)
            ctx.fill(path, with: .color(color(rgba, alphaScale: isSel ? 0.38 : 0.22)))
            if tile.hatched {
                var hc = ctx; hc.clip(to: path); var hp = Path(); var off = -tr.height
                while off < tr.width + tr.height { hp.move(to: CGPoint(x: tr.minX + off, y: tr.maxY)); hp.addLine(to: CGPoint(x: tr.minX + off + tr.height, y: tr.minY)); off += 10 }
                hc.stroke(hp, with: .color(color(rgba, alphaScale: 0.38)), lineWidth: 1.5)
            }
            ctx.stroke(path, with: .color(isSel ? color(pal.focus) : color(rgba, alphaScale: 0.75)), lineWidth: isSel ? 2.25 : 1)
        }
    }

    private static func drawHeatmap(spec: NvChartSpecModel, pal: NvChartPalette, bounds: CGRect, plot: CGRect, selected: NvChartSelection?, into ctx: inout GraphicsContext) {
        let layout = NvChartLayout.computeHeatmapLayout(spec: spec, plot: NvChartPlotRect(x: Double(plot.minX), y: Double(plot.minY), w: Double(plot.width), h: Double(plot.height)))
        guard layout.rows > 0, layout.cols > 0 else { return }
        let (gap, cellW, cellH) = (CGFloat(layout.gap), CGFloat(layout.cellW), CGFloat(layout.cellH))
        for cell in layout.cells {
            let cr = CGRect(x: CGFloat(cell.x), y: CGFloat(cell.y), width: CGFloat(cell.w), height: CGFloat(cell.h))
            let isSel = selected.map { Int($0.groupIdx) == cell.row && Int($0.itemIdx) == cell.col } ?? false
            let rgba = pal.color(cell.colorSlot), path = Path(roundedRect: cr, cornerRadius: 4)
            ctx.fill(path, with: .color(color(rgba, alphaScale: isSel ? 0.42 : 0.28)))
            ctx.stroke(path, with: .color(isSel ? color(pal.focus) : color(rgba, alphaScale: 0.80)), lineWidth: isSel ? 2.25 : 1)
        }
        let xStep = max(1, Int(ceil(Double(layout.cols) / max(1.0, Double(plot.width / 44.0)))))
        for c in stride(from: 0, to: min(layout.cols, spec.xLabels.count), by: xStep) where !spec.xLabels[c].isEmpty {
            ctx.draw(ctx.resolve(Text(spec.xLabels[c]).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: CGPoint(x: plot.minX + CGFloat(c) * (cellW + gap) + cellW * 0.5, y: plot.maxY + 4), anchor: .top)
        }
        let yStep = max(1, Int(ceil(Double(layout.rows) / max(1.0, Double(plot.height / 14.0)))))
        for r in stride(from: 0, to: min(layout.rows, spec.yLabels.count), by: yStep) where !spec.yLabels[r].isEmpty {
            ctx.draw(ctx.resolve(Text(spec.yLabels[r]).font(.system(size: 9)).foregroundColor(color(pal.textMuted))), at: CGPoint(x: plot.minX - 6, y: plot.minY + CGFloat(r) * (cellH + gap) + cellH * 0.5), anchor: .trailing)
        }
        drawAxisTitles(spec: spec, pal: pal, bounds: bounds, plot: plot, into: &ctx)
    }

    private static func color(_ c: Rgba, alphaScale: Double = 1.0) -> Color {
        Color(.sRGB, red: Double(c.r) / 255.0, green: Double(c.g) / 255.0, blue: Double(c.b) / 255.0, opacity: min(1.0, max(0.0, (Double(c.a) / 255.0) * alphaScale)))
    }
}
