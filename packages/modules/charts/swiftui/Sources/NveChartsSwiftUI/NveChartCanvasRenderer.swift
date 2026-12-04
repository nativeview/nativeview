import CoreGraphics
import Foundation
import NveChartsApple
import NveHost
import SwiftUI

/// Pure SwiftUI `GraphicsContext` renderer for all 7 `NveChartKind`s reusing `NveChartModel`,
/// `NveChartPalette`, `NveChartLayout`, and `NveAxisFormat` from `NveChartsApple`.
public enum NveChartCanvasRenderer {
    /// Paints `model` into `rect` of `context`.
    public static func draw(_ model: NveChartModel, in rect: CGRect, into context: inout GraphicsContext) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 1, h > 1 else { return }

        let spec = model.spec
        let palette = model.palette
        let bgPath = Path(roundedRect: rect, cornerRadius: min(6.0, min(w, h) * 0.5))
        context.fill(bgPath, with: .color(color(palette.bg)))

        let frame = computeFrame(spec: spec, in: rect)
        let plot = frame.plot

        if let legendY = frame.legendY {
            drawLegend(spec: spec, palette: palette, startX: plot.minX, y: legendY, maxX: rect.maxX - 8, into: &context)
        }

        switch spec.kind {
        case .bar, .stackedBar:
            drawBars(spec: spec, palette: palette, bounds: rect, plot: plot, into: &context)
        case .line, .area, .sparkline:
            drawLines(spec: spec, palette: palette, bounds: rect, plot: plot, into: &context)
        case .treemap:
            drawTreemap(spec: spec, palette: palette, plot: plot, into: &context)
        case .heatmap:
            drawHeatmap(spec: spec, palette: palette, bounds: rect, plot: plot, into: &context)
        }
    }

    // MARK: - Frame & Value Mapping

    private struct ChartFrame {
        let plot: CGRect
        let legendY: CGFloat?
    }

    private static func computeFrame(spec: NveChartSpecModel, in rect: CGRect) -> ChartFrame {
        let w = rect.width
        let h = rect.height
        if spec.kind == .sparkline {
            let pad = min(2.0, min(w * 0.1, h * 0.1))
            return ChartFrame(
                plot: CGRect(x: rect.minX + pad, y: rect.minY + pad, width: max(1, w - pad * 2), height: max(1, h - pad * 2)),
                legendY: nil
            )
        }
        let isCartesian = spec.kind == .bar || spec.kind == .stackedBar || spec.kind == .line || spec.kind == .area
        let hasLegend = spec.showLegend && !spec.series.isEmpty && isCartesian
        let top: CGFloat = hasLegend ? 28 : 12
        let legendY: CGFloat? = hasLegend ? rect.minY + 14 : nil

        let left: CGFloat
        let right: CGFloat
        let bottom: CGFloat
        switch spec.kind {
        case .treemap:
            left = 4; right = 4; bottom = 4
        case .heatmap:
            left = (spec.yLabels.isEmpty ? 12 : 64) + (spec.yTitle.isEmpty ? 0 : 14)
            right = 12
            bottom = (spec.xLabels.isEmpty ? 12 : 24) + (spec.xTitle.isEmpty ? 0 : 14)
        case .bar where spec.horizontal, .stackedBar where spec.horizontal:
            left = (spec.showAxes ? (spec.xLabels.isEmpty ? 40 : 72) : 12) + (spec.showAxes && !spec.yTitle.isEmpty ? 14 : 0)
            right = 16
            bottom = spec.showAxes ? (spec.xTitle.isEmpty ? 24 : 36) : 10
        default:
            left = spec.showAxes ? (spec.yTitle.isEmpty ? 48 : 62) : 10
            right = 12
            bottom = spec.showAxes ? (spec.xTitle.isEmpty ? 24 : 36) : 10
        }
        let pw = max(1, w - left - right)
        let ph = max(1, h - top - bottom)
        return ChartFrame(plot: CGRect(x: rect.minX + left, y: rect.minY + top, width: pw, height: ph), legendY: legendY)
    }

    private static func mapValue(_ v: Double, domain: ClosedRange<Double>, scale: NveAxisScale) -> CGFloat {
        if scale == .log10 {
            let lo = log10(max(domain.lowerBound, 1e-12))
            let hi = log10(max(domain.upperBound, domain.lowerBound * 10.0))
            let span = max(hi - lo, 1e-9)
            let lv = log10(max(v, 1e-12))
            return CGFloat(min(max((lv - lo) / span, 0.0), 1.0))
        }
        let span = max(domain.upperBound - domain.lowerBound, 1e-9)
        return CGFloat(min(max((v - domain.lowerBound) / span, 0.0), 1.0))
    }

    private static func categoryCount(_ spec: NveChartSpecModel) -> Int {
        max(spec.xLabels.count, spec.series.map(\.points.count).max() ?? 0)
    }

    // MARK: - Legend, Axes & Reference Lines

    private static func drawLegend(
        spec: NveChartSpecModel, palette: NveChartPalette, startX: CGFloat, y: CGFloat, maxX: CGFloat, into ctx: inout GraphicsContext
    ) {
        var cx = startX
        for s in spec.series where !s.name.isEmpty {
            if cx + 16 > maxX { break }
            ctx.fill(
                Path(roundedRect: CGRect(x: cx, y: y - 4, width: 8, height: 8), cornerRadius: 2),
                with: .color(color(palette.color(s.colorSlot)))
            )
            cx += 12
            let resolved = ctx.resolve(Text(s.name).font(.system(size: 10, weight: .medium)).foregroundColor(color(palette.textMuted)))
            let sz = resolved.measure(in: CGSize(width: max(1, maxX - cx), height: 16))
            ctx.draw(resolved, at: CGPoint(x: cx, y: y), anchor: .leading)
            cx += sz.width + 12
        }
    }

    private static func drawAxisTitles(
        spec: NveChartSpecModel, palette: NveChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext
    ) {
        if !spec.xTitle.isEmpty {
            let lbl = ctx.resolve(Text(spec.xTitle).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
            ctx.draw(lbl, at: CGPoint(x: plot.midX, y: bounds.maxY - 2), anchor: .bottom)
        }
        if !spec.yTitle.isEmpty {
            let lbl = ctx.resolve(Text(spec.yTitle).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
            var rotated = ctx
            rotated.translateBy(x: bounds.minX + 8, y: plot.midY)
            rotated.rotate(by: .degrees(-90))
            rotated.draw(lbl, at: .zero, anchor: .center)
        }
    }

    private static func drawAxesAndGrid(
        spec: NveChartSpecModel, palette: NveChartPalette, bounds: CGRect, plot: CGRect, domain: ClosedRange<Double>, isBar: Bool, into ctx: inout GraphicsContext
    ) {
        let ticks = 4
        let gridStroke = StrokeStyle(lineWidth: 1)
        let horizontalBar = spec.horizontal && isBar

        for i in 0...ticks {
            let t = CGFloat(i) / CGFloat(ticks)
            let val = spec.yScale == .log10
                ? pow(10.0, log10(max(domain.lowerBound, 1e-12)) + Double(t) * (log10(max(domain.upperBound, 1e-11)) - log10(max(domain.lowerBound, 1e-12))))
                : domain.lowerBound + Double(t) * (domain.upperBound - domain.lowerBound)
            if horizontalBar {
                let x = plot.minX + t * plot.width
                if spec.showGrid {
                    var p = Path(); p.move(to: CGPoint(x: x, y: plot.minY)); p.addLine(to: CGPoint(x: x, y: plot.maxY))
                    ctx.stroke(p, with: .color(color(palette.grid)), style: gridStroke)
                }
                if spec.showAxes {
                    let lbl = ctx.resolve(Text(spec.yFormat.format(val)).font(.system(size: 9).monospacedDigit()).foregroundColor(color(palette.textMuted)))
                    ctx.draw(lbl, at: CGPoint(x: x, y: plot.maxY + 4), anchor: .top)
                }
            } else {
                let y = plot.maxY - t * plot.height
                if spec.showGrid {
                    var p = Path(); p.move(to: CGPoint(x: plot.minX, y: y)); p.addLine(to: CGPoint(x: plot.maxX, y: y))
                    ctx.stroke(p, with: .color(color(palette.grid)), style: gridStroke)
                }
                if spec.showAxes {
                    let lbl = ctx.resolve(Text(spec.yFormat.format(val)).font(.system(size: 9).monospacedDigit()).foregroundColor(color(palette.textMuted)))
                    let tickLabelX = plot.minX - 6
                    ctx.draw(lbl, at: CGPoint(x: tickLabelX, y: y), anchor: .trailing)
                }
            }
        }

        if spec.showAxes {
            let cats = categoryCount(spec)
            if horizontalBar {
                if cats > 0 {
                    let slotH = plot.height / CGFloat(cats)
                    let step = max(1, Int(ceil(Double(cats) / max(1.0, Double(plot.height / 14.0)))))
                    for i in stride(from: 0, to: cats, by: step) where i < spec.xLabels.count && !spec.xLabels[i].isEmpty {
                        let cy = plot.minY + (CGFloat(i) + 0.5) * slotH
                        let labelX = plot.minX - 6
                        let lbl = ctx.resolve(Text(spec.xLabels[i]).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
                        ctx.draw(lbl, at: CGPoint(x: labelX, y: cy), anchor: .trailing)
                    }
                }
            } else {
                var axis = Path(); axis.move(to: CGPoint(x: plot.minX, y: plot.maxY)); axis.addLine(to: CGPoint(x: plot.maxX, y: plot.maxY))
                ctx.stroke(axis, with: .color(color(palette.axis)), style: gridStroke)
                if cats > 0 {
                    let step = max(1, Int(ceil(Double(cats) / max(1.0, Double(plot.width / 56.0)))))
                    for i in stride(from: 0, to: cats, by: step) where i < spec.xLabels.count && !spec.xLabels[i].isEmpty {
                        let cx = isBar
                            ? plot.minX + (CGFloat(i) + 0.5) * (plot.width / CGFloat(cats))
                            : (cats > 1 ? plot.minX + CGFloat(i) / CGFloat(cats - 1) * plot.width : plot.midX)
                        let lbl = ctx.resolve(Text(spec.xLabels[i]).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
                        ctx.draw(lbl, at: CGPoint(x: cx, y: plot.maxY + 4), anchor: .top)
                    }
                }
            }
            drawAxisTitles(spec: spec, palette: palette, bounds: bounds, plot: plot, into: &ctx)
        }
    }

    private static func drawReferenceLines(
        spec: NveChartSpecModel, palette: NveChartPalette, plot: CGRect, domain: ClosedRange<Double>, into ctx: inout GraphicsContext
    ) {
        let horizontalBar = spec.horizontal && (spec.kind == .bar || spec.kind == .stackedBar)
        for ref in spec.referenceLines where ref.axis == NveChartSpecModel.axisY && ref.value.isFinite && (spec.yScale != .log10 || ref.value > 0) {
            let frac = mapValue(Double(ref.value), domain: domain, scale: spec.yScale)
            let stroke = StrokeStyle(lineWidth: 1.5, dash: ref.dashed ? [5, 4] : [])
            var p = Path()
            if horizontalBar {
                let x = plot.minX + frac * plot.width
                p.move(to: CGPoint(x: x, y: plot.minY)); p.addLine(to: CGPoint(x: x, y: plot.maxY))
            } else {
                let y = plot.maxY - frac * plot.height
                p.move(to: CGPoint(x: plot.minX, y: y)); p.addLine(to: CGPoint(x: plot.maxX, y: y))
            }
            ctx.stroke(p, with: .color(color(palette.color(ref.colorSlot))), style: stroke)
        }
    }

    // MARK: - Bar & StackedBar

    private static func drawBars(
        spec: NveChartSpecModel, palette: NveChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext
    ) {
        let domain = NveChartLayout.valueDomain(for: spec)
        drawAxesAndGrid(spec: spec, palette: palette, bounds: bounds, plot: plot, domain: domain, isBar: true, into: &ctx)

        let cats = categoryCount(spec)
        let nSeries = spec.series.count
        guard cats > 0, nSeries > 0 else {
            drawReferenceLines(spec: spec, palette: palette, plot: plot, domain: domain, into: &ctx)
            return
        }
        let stacked = spec.kind == .stackedBar
        let isLog = spec.yScale == .log10
        let zeroFrac: CGFloat = isLog ? 0 : mapValue(0.0, domain: domain, scale: spec.yScale)

        if spec.horizontal {
            let slotH = plot.height / CGFloat(cats)
            let padY = min(max(slotH * 0.16, 2), 10)
            let availH = max(slotH - padY * 2, 2)
            let zeroX = plot.minX + zeroFrac * plot.width
            for ci in 0..<cats {
                let baseY = plot.minY + CGFloat(ci) * slotH + padY
                if stacked {
                    var posAcc = 0.0, negAcc = 0.0
                    for s in spec.series where ci < s.points.count {
                        let v = Double(s.points[ci].y)
                        guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let v0 = v >= 0 ? (isLog && posAcc == 0 ? domain.lowerBound : posAcc) : (negAcc + v)
                        let v1 = v >= 0 ? (posAcc + v) : negAcc
                        if v >= 0 { posAcc += v } else { negAcc += v }
                        let x0 = plot.minX + mapValue(v0, domain: domain, scale: spec.yScale) * plot.width
                        let x1 = plot.minX + mapValue(v1, domain: domain, scale: spec.yScale) * plot.width
                        let bx = min(max(min(x0, x1), plot.minX), plot.maxX)
                        let bw = min(max(abs(x1 - x0), 1), plot.maxX - bx)
                        guard bw > 0 else { continue }
                        let r = CGRect(x: bx, y: baseY, width: bw, height: availH)
                        ctx.fill(Path(roundedRect: r, cornerRadius: min(min(r.width, r.height) * 0.5, 3)), with: .color(color(palette.color(s.colorSlot))))
                    }
                } else {
                    let gap: CGFloat = nSeries > 1 ? 2 : 0
                    let barH = max((availH - gap * CGFloat(nSeries - 1)) / CGFloat(nSeries), 2)
                    for (si, s) in spec.series.enumerated() where ci < s.points.count {
                        let v = Double(s.points[ci].y)
                        guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let vx = plot.minX + mapValue(v, domain: domain, scale: spec.yScale) * plot.width
                        let bx: CGFloat
                        let bw: CGFloat
                        if v >= 0 {
                            bx = zeroX
                            bw = min(max(vx - zeroX, 2), plot.maxX - zeroX)
                        } else {
                            bw = min(max(zeroX - vx, 2), zeroX - plot.minX)
                            bx = zeroX - bw
                        }
                        guard bw > 0 else { continue }
                        let r = CGRect(x: bx, y: baseY + CGFloat(si) * (barH + gap), width: bw, height: barH)
                        ctx.fill(Path(roundedRect: r, cornerRadius: min(min(r.width, r.height) * 0.5, 3)), with: .color(color(palette.color(s.colorSlot))))
                    }
                }
            }
        } else {
            let slotW = plot.width / CGFloat(cats)
            let padX = min(max(slotW * 0.16, 2), 12)
            let availW = max(slotW - padX * 2, 2)
            let zeroY = plot.maxY - zeroFrac * plot.height
            for ci in 0..<cats {
                let baseX = plot.minX + CGFloat(ci) * slotW + padX
                if stacked {
                    var posAcc = 0.0, negAcc = 0.0
                    for s in spec.series where ci < s.points.count {
                        let v = Double(s.points[ci].y)
                        guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let v0 = v >= 0 ? (isLog && posAcc == 0 ? domain.lowerBound : posAcc) : (negAcc + v)
                        let v1 = v >= 0 ? (posAcc + v) : negAcc
                        if v >= 0 { posAcc += v } else { negAcc += v }
                        let y0 = plot.maxY - mapValue(v0, domain: domain, scale: spec.yScale) * plot.height
                        let y1 = plot.maxY - mapValue(v1, domain: domain, scale: spec.yScale) * plot.height
                        let yHi = min(max(max(y0, y1), plot.minY), plot.maxY)
                        let bh = min(max(abs(y1 - y0), 1), yHi - plot.minY)
                        guard bh > 0 else { continue }
                        let r = CGRect(x: baseX, y: yHi - bh, width: availW, height: bh)
                        ctx.fill(Path(roundedRect: r, cornerRadius: min(min(r.width, r.height) * 0.5, 3)), with: .color(color(palette.color(s.colorSlot))))
                    }
                } else {
                    let gap: CGFloat = nSeries > 1 ? 2 : 0
                    let barW = max((availW - gap * CGFloat(nSeries - 1)) / CGFloat(nSeries), 2)
                    for (si, s) in spec.series.enumerated() where ci < s.points.count {
                        let v = Double(s.points[ci].y)
                        guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                        let vy = plot.maxY - mapValue(v, domain: domain, scale: spec.yScale) * plot.height
                        let by: CGFloat
                        let bh: CGFloat
                        if v >= 0 {
                            bh = min(max(zeroY - vy, 2), zeroY - plot.minY)
                            by = zeroY - bh
                        } else {
                            bh = min(max(vy - zeroY, 2), plot.maxY - zeroY)
                            by = zeroY
                        }
                        guard bh > 0 else { continue }
                        let r = CGRect(x: baseX + CGFloat(si) * (barW + gap), y: by, width: barW, height: bh)
                        ctx.fill(Path(roundedRect: r, cornerRadius: min(min(r.width, r.height) * 0.5, 3)), with: .color(color(palette.color(s.colorSlot))))
                    }
                }
            }
        }
        drawReferenceLines(spec: spec, palette: palette, plot: plot, domain: domain, into: &ctx)
    }

    // MARK: - Line, Area & Sparkline

    private static func drawLines(
        spec: NveChartSpecModel, palette: NveChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext
    ) {
        let domain = NveChartLayout.valueDomain(for: spec)
        if spec.kind != .sparkline {
            drawAxesAndGrid(spec: spec, palette: palette, bounds: bounds, plot: plot, domain: domain, isBar: false, into: &ctx)
        }
        let cats = categoryCount(spec)
        let lineW: CGFloat = spec.kind == .sparkline ? 1.75 : 2.0

        for s in spec.series {
            var pts: [CGPoint] = []
            pts.reserveCapacity(s.points.count)
            for (idx, pt) in s.points.enumerated() where pt.y.isFinite && (spec.yScale != .log10 || pt.y > 0) {
                let x = cats > 1 ? plot.minX + CGFloat(idx) / CGFloat(cats - 1) * plot.width : plot.midX
                let y = plot.maxY - mapValue(Double(pt.y), domain: domain, scale: spec.yScale) * plot.height
                pts.append(CGPoint(x: x, y: y))
            }
            guard !pts.isEmpty else { continue }
            let baseRgba = palette.color(s.colorSlot)
            let fillArea = spec.kind == .area || s.areaFill
            if fillArea && pts.count >= 2 {
                var area = Path()
                area.move(to: CGPoint(x: pts[0].x, y: plot.maxY))
                for p in pts { area.addLine(to: p) }
                area.addLine(to: CGPoint(x: pts[pts.count - 1].x, y: plot.maxY))
                area.closeSubpath()
                ctx.fill(area, with: .color(color(baseRgba, alphaScale: 0.18)))
            }
            if pts.count >= 2 {
                var line = Path()
                line.move(to: pts[0])
                for p in pts.dropFirst() { line.addLine(to: p) }
                let style = StrokeStyle(lineWidth: lineW, lineCap: .round, lineJoin: .round, dash: s.dashed ? [5, 3] : [])
                ctx.stroke(line, with: .color(color(baseRgba)), style: style)
            } else {
                let p = pts[0]
                ctx.fill(Path(ellipseIn: CGRect(x: p.x - 3, y: p.y - 3, width: 6, height: 6)), with: .color(color(baseRgba)))
            }
        }
        if spec.kind != .sparkline {
            drawReferenceLines(spec: spec, palette: palette, plot: plot, domain: domain, into: &ctx)
        }
    }

    // MARK: - Treemap & Heatmap

    private static func drawTreemap(
        spec: NveChartSpecModel, palette: NveChartPalette, plot: CGRect, into ctx: inout GraphicsContext
    ) {
        let layout = NveChartLayout.computeTreemap(spec: spec, refWidth: Double(plot.width), refHeight: Double(plot.height))
        for g in layout.groups {
            let gr = CGRect(x: plot.minX + CGFloat(g.rect.x) * plot.width, y: plot.minY + CGFloat(g.rect.y) * plot.height,
                            width: CGFloat(g.rect.w) * plot.width, height: CGFloat(g.rect.h) * plot.height)
            guard gr.width >= 1, gr.height >= 1 else { continue }
            let path = Path(roundedRect: gr, cornerRadius: 5)
            ctx.fill(path, with: .color(color(palette.surface)))
            ctx.stroke(path, with: .color(color(palette.grid)), lineWidth: 1)
        }
        for tile in layout.tiles {
            let tr = CGRect(x: plot.minX + CGFloat(tile.rect.x) * plot.width, y: plot.minY + CGFloat(tile.rect.y) * plot.height,
                            width: CGFloat(tile.rect.w) * plot.width, height: CGFloat(tile.rect.h) * plot.height)
            guard tr.width >= 1, tr.height >= 1 else { continue }
            let rgba = palette.color(tile.colorSlot)
            let path = Path(roundedRect: tr, cornerRadius: 4)
            ctx.fill(path, with: .color(color(rgba, alphaScale: tile.hatched ? 0.35 : 0.72)))
            if tile.hatched {
                var hatchCtx = ctx
                hatchCtx.clip(to: path)
                var hp = Path()
                var offset = -tr.height
                while offset < tr.width + tr.height {
                    hp.move(to: CGPoint(x: tr.minX + offset, y: tr.maxY))
                    hp.addLine(to: CGPoint(x: tr.minX + offset + tr.height, y: tr.minY))
                    offset += 10
                }
                hatchCtx.stroke(hp, with: .color(color(rgba, alphaScale: 0.65)), lineWidth: 1.5)
            }
            ctx.stroke(path, with: .color(color(rgba, alphaScale: 0.9)), lineWidth: 1)
        }
    }

    private static func drawHeatmap(
        spec: NveChartSpecModel, palette: NveChartPalette, bounds: CGRect, plot: CGRect, into ctx: inout GraphicsContext
    ) {
        let rows = max(spec.yLabels.count, spec.heatmapCells.map { Int($0.row) + 1 }.max() ?? 0)
        let cols = max(spec.xLabels.count, spec.heatmapCells.map { Int($0.col) + 1 }.max() ?? 0)
        guard rows > 0, cols > 0 else { return }
        let gap: CGFloat = 2
        let cellW = max(1, (plot.width - gap * CGFloat(max(0, cols - 1))) / CGFloat(cols))
        let cellH = max(1, (plot.height - gap * CGFloat(max(0, rows - 1))) / CGFloat(rows))

        for cell in spec.heatmapCells {
            let x = plot.minX + CGFloat(cell.col) * (cellW + gap)
            let y = plot.minY + CGFloat(cell.row) * (cellH + gap)
            let cr = CGRect(x: x, y: y, width: cellW, height: cellH)
            let rgba = palette.color(cell.colorSlot)
            let path = Path(roundedRect: cr, cornerRadius: 3)
            ctx.fill(path, with: .color(color(rgba, alphaScale: 0.75)))
            ctx.stroke(path, with: .color(color(rgba)), lineWidth: 1)
        }
        let xStep = max(1, Int(ceil(Double(cols) / max(1.0, Double(plot.width / 44.0)))))
        for c in stride(from: 0, to: min(cols, spec.xLabels.count), by: xStep) where !spec.xLabels[c].isEmpty {
            let cx = plot.minX + CGFloat(c) * (cellW + gap) + cellW * 0.5
            let lbl = ctx.resolve(Text(spec.xLabels[c]).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
            ctx.draw(lbl, at: CGPoint(x: cx, y: plot.maxY + 4), anchor: .top)
        }
        let yStep = max(1, Int(ceil(Double(rows) / max(1.0, Double(plot.height / 14.0)))))
        for r in stride(from: 0, to: min(rows, spec.yLabels.count), by: yStep) where !spec.yLabels[r].isEmpty {
            let cy = plot.minY + CGFloat(r) * (cellH + gap) + cellH * 0.5
            let labelX = plot.minX - 6
            let lbl = ctx.resolve(Text(spec.yLabels[r]).font(.system(size: 9)).foregroundColor(color(palette.textMuted)))
            ctx.draw(lbl, at: CGPoint(x: labelX, y: cy), anchor: .trailing)
        }
        drawAxisTitles(spec: spec, palette: palette, bounds: bounds, plot: plot, into: &ctx)
    }

    private static func color(_ c: Rgba, alphaScale: Double = 1.0) -> Color {
        let a = min(1.0, max(0.0, (Double(c.a) / 255.0) * alphaScale))
        return Color(.sRGB, red: Double(c.r) / 255.0, green: Double(c.g) / 255.0, blue: Double(c.b) / 255.0, opacity: a)
    }
}
