import Foundation

extension NvChartLayout {
    /// Computes the secondary Y2 numeric domain for dual-axis composed charts.
    public static func secondaryValueDomain(for spec: NvChartSpecModel) -> ClosedRange<Double> {
        let isLog = spec.y2Scale == .log10
        var lo = Double.infinity, hi = -Double.infinity
        let hasStacked = spec.kind == .composed && spec.series.contains { $0.secondaryAxis && $0.isStackedBarInComposed }
        if hasStacked {
            let count = categoryCount(spec)
            for i in 0..<count {
                var pos = 0.0, neg = 0.0, minPos = Double.infinity, anyS = false
                for s in spec.series where s.secondaryAxis && s.isStackedBarInComposed && i < s.points.count {
                    let y = Double(s.points[i].y)
                    if y.isFinite {
                        anyS = true
                        if y > 0 { minPos = Swift.min(minPos, y); pos += y } else if y < 0 { neg += y }
                    }
                }
                if anyS {
                    if isLog {
                        if pos > 0 {
                            lo = Swift.min(lo, minPos.isFinite ? minPos * 0.5 : pos * 0.5)
                            hi = Swift.max(hi, pos)
                        }
                    } else {
                        lo = Swift.min(lo, neg); hi = Swift.max(hi, pos)
                    }
                }
            }
        }
        for s in spec.series where s.secondaryAxis && !(spec.kind == .composed && s.isStackedBarInComposed) {
            for pt in s.points where pt.y.isFinite && (!isLog || pt.y > 0) {
                lo = Swift.min(lo, Double(pt.y)); hi = Swift.max(hi, Double(pt.y))
            }
        }
        for ref in spec.referenceLines where ref.axis == NvChartSpecModel.axisY2 && ref.value.isFinite && (!isLog || ref.value > 0) {
            lo = Swift.min(lo, Double(ref.value)); hi = Swift.max(hi, Double(ref.value))
        }
        if !lo.isFinite || !hi.isFinite { lo = isLog ? 1.0 : 0.0; hi = isLog ? 10.0 : 1.0 }
        if let mn = spec.y2Min, mn.isFinite { lo = Double(mn) } else if !isLog && lo > 0 { lo = 0 }
        if let mx = spec.y2Max, mx.isFinite { hi = Double(mx) }
        if hi < lo { swap(&lo, &hi) }
        if isLog {
            let minPos = lo > 0 ? Swift.max(lo, 1e-12) : (hi > 0 ? Swift.max(hi / 10.0, 1e-12) : 1.0)
            return minPos...Swift.max(hi, minPos * 10.0)
        }
        if abs(hi - lo) < 1e-9 { hi = lo + (spec.y2Format == .percent ? 100.0 : 1.0) }
        return lo...hi
    }

    public static func mapAxisValue(_ v: Double, domain: ClosedRange<Double>, scale: NvAxisScale) -> Double {
        if scale == .log10 {
            let lo = log10(Swift.max(domain.lowerBound, 1e-12)), hi = log10(Swift.max(domain.upperBound, domain.lowerBound * 10.0))
            return Swift.min(Swift.max((log10(Swift.max(v, 1e-12)) - lo) / Swift.max(hi - lo, 1e-9), 0.0), 1.0)
        }
        return Swift.min(Swift.max((v - domain.lowerBound) / Swift.max(domain.upperBound - domain.lowerBound, 1e-9), 0.0), 1.0)
    }

    /// Hit-tests a polar (pie/donut) chart directly against a precomputed `plot` rectangle.
    public static func hitTestPolar(
        spec: NvChartSpecModel,
        plot: NvChartPlotRect,
        x: Double,
        y: Double
    ) -> NvChartSelection? {
        guard x.isFinite, y.isFinite, let first = spec.series.first else { return nil }
        let cx = plot.x + plot.w * 0.5, cy = plot.y + plot.h * 0.5
        let rOut = Swift.max(1.0, Swift.min(plot.w, plot.h) * 0.5 - 4.0)
        let ratio = spec.hasPieConfig ? Double(spec.innerRadiusRatio) : (spec.kind == .donut ? 0.58 : 0.0)
        let rIn = rOut * Swift.min(Swift.max(ratio, 0.0), 0.95)
        let dist = hypot(x - cx, y - cy)
        guard dist >= rIn, dist <= rOut else { return nil }
        var total = 0.0, active = 0
        for pt in first.points where pt.y.isFinite && pt.y > 0 { total += Double(pt.y); active += 1 }
        guard total > 0 else { return nil }
        let tau = Double.pi * 2.0
        let padRad = active > 1 ? Swift.min(Swift.min(Swift.max(Double(spec.paddingAngle), 0.0), 45.0) * (Double.pi / 180.0), (tau / Double(active)) * 0.45) : 0.0
        var ang = (atan2(y - cy, x - cx) + Double.pi * 0.5).truncatingRemainder(dividingBy: tau)
        if ang < 0 { ang += tau }
        var acc = 0.0
        for (i, pt) in first.points.enumerated() where pt.y.isFinite && pt.y > 0 {
            let sw = (Double(pt.y) / total) * tau
            let hp = Swift.min(padRad * 0.5, sw * 0.35)
            if ang >= acc + hp && ang <= acc + sw - hp, let idx = UInt16(exactly: i) {
                return NvChartSelection(groupIdx: 0, itemIdx: idx)
            }
            acc += sw
        }
        return nil
    }

    /// Hit-tests any chart kind at chart-local pixel coordinates `(x, y)` inside `(width, height)`.
    public static func hitTestChart(
        spec: NvChartSpecModel,
        width: Double,
        height: Double,
        x: Double,
        y: Double
    ) -> NvChartSelection? {
        guard width.isFinite, height.isFinite, width > 1.0, height > 1.0, x.isFinite, y.isFinite else { return nil }
        let plot = computeChartFrame(spec: spec, width: width, height: height).plot
        switch spec.kind {
        case .treemap:
            for tile in computeTreemap(spec: spec, refWidth: plot.w, refHeight: plot.h).tiles {
                let tx = plot.x + tile.rect.x * plot.w, ty = plot.y + tile.rect.y * plot.h
                let tw = tile.rect.w * plot.w, th = tile.rect.h * plot.h
                if tw >= 1, th >= 1, x >= tx, x <= tx + tw, y >= ty, y <= ty + th,
                   let g = UInt16(exactly: tile.groupIdx), let i = UInt16(exactly: tile.itemIdx) {
                    return NvChartSelection(groupIdx: g, itemIdx: i)
                }
            }
            return nil
        case .heatmap:
            for cell in computeHeatmapLayout(spec: spec, plot: plot).cells {
                if x >= cell.x, x <= cell.x + cell.w, y >= cell.y, y <= cell.y + cell.h,
                   let r = UInt16(exactly: cell.row), let c = UInt16(exactly: cell.col) {
                    return NvChartSelection(groupIdx: r, itemIdx: c)
                }
            }
            return nil
        case .pie, .donut:
            return hitTestPolar(spec: spec, plot: plot, x: x, y: y)
        case .bar, .stackedBar, .line, .area, .sparkline, .composed:
            guard !spec.series.isEmpty else { return nil }
            let cats = categoryCount(spec)
            guard cats > 0 else { return nil }
            let dom1 = valueDomain(for: spec)
            let hasY2 = spec.series.contains(where: \.secondaryAxis)
            let dom2 = hasY2 ? secondaryValueDomain(for: spec) : dom1
            let composed = spec.kind == .composed
            let hasBars = composed && spec.series.contains(where: \.isBarInComposed)

            func findLine(maxDist: Double?) -> NvChartSelection? {
                let m = 6.0
                guard x >= plot.x - m, x <= plot.right + m, y >= plot.y - m, y <= plot.bottom + m else { return nil }
                var bestDx = Double.infinity, bestD2 = Double.infinity
                var best: NvChartSelection?
                for (si, s) in spec.series.enumerated() {
                    if composed && s.isBarInComposed { continue }
                    let useY2 = composed && s.secondaryAxis && hasY2
                    let sc = useY2 ? spec.y2Scale : spec.yScale
                    let dom = useY2 ? dom2 : dom1
                    let cnt = Swift.max(cats, s.points.count)
                    for (pi, pt) in s.points.enumerated() where pt.y.isFinite && (sc != .log10 || pt.y > 0) {
                        let px = hasBars
                            ? (plot.x + (Double(pi) + 0.5) * (plot.w / Double(cats)))
                            : (cnt > 1 ? plot.x + (Double(pi) / Double(cnt - 1)) * plot.w : plot.x + plot.w * 0.5)
                        let py = plot.bottom - mapAxisValue(Double(pt.y), domain: dom, scale: sc) * plot.h
                        let dx = abs(x - px), dy = abs(y - py), d2 = dx * dx + dy * dy
                        if let limit = maxDist, d2 > limit * limit { continue }
                        let better = maxDist != nil ? (d2 < bestD2) : (dx + 1e-3 < bestDx || (abs(dx - bestDx) <= 1e-3 && d2 < bestD2))
                        if better, let g = UInt16(exactly: si), let it = UInt16(exactly: pi) {
                            bestDx = dx; bestD2 = d2; best = NvChartSelection(groupIdx: g, itemIdx: it)
                        }
                    }
                }
                return best
            }

            func findBar() -> NvChartSelection? {
                let horiz = spec.horizontal && !composed
                let slot = (horiz ? plot.h : plot.w) / Double(cats)
                let pad = Swift.min(Swift.max(slot * 0.16, 2.0), horiz ? 10.0 : 12.0)
                let avail = Swift.max(2.0, slot - pad * 2.0)
                let origin = horiz ? plot.y : plot.x
                let barIndices = spec.series.indices.filter { !composed || spec.series[$0].isBarInComposed }
                guard !barIndices.isEmpty else { return nil }
                var rects: [(si: Int, ci: Int, x: Double, y: Double, w: Double, h: Double)] = []
                for ci in 0..<cats {
                    let baseCross = origin + Double(ci) * slot + pad
                    if spec.kind == .stackedBar {
                        var pos = 0.0, neg = 0.0
                        let isLog = spec.yScale == .log10
                        for si in barIndices where ci < spec.series[si].points.count {
                            let v = Double(spec.series[si].points[ci].y)
                            guard v.isFinite, isLog ? (v > 0) : (v != 0) else { continue }
                            let v0 = v >= 0 ? (isLog && pos == 0 ? dom1.lowerBound : pos) : (neg + v)
                            let v1 = v >= 0 ? (pos + v) : neg
                            if v >= 0 { pos += v } else { neg += v }
                            let f0 = mapAxisValue(v0, domain: dom1, scale: spec.yScale), f1 = mapAxisValue(v1, domain: dom1, scale: spec.yScale)
                            let (bx, by, bw, bh) = horiz
                                ? (plot.x + Swift.min(f0, f1) * plot.w, baseCross, Swift.max(abs(f1 - f0) * plot.w, 1.0), avail)
                                : (baseCross, plot.bottom - Swift.max(f0, f1) * plot.h, avail, Swift.max(abs(f1 - f0) * plot.h, 1.0))
                            rects.append((si, ci, bx, by, bw, bh))
                        }
                    } else {
                        let stackedL = composed ? barIndices.filter { spec.series[$0].isStackedBarInComposed && !spec.series[$0].secondaryAxis } : []
                        let stackedR = composed ? barIndices.filter { spec.series[$0].isStackedBarInComposed && spec.series[$0].secondaryAxis } : []
                        let grouped = composed ? barIndices.filter { !spec.series[$0].isStackedBarInComposed } : barIndices
                        let totalLanes = grouped.count + (stackedL.isEmpty ? 0 : 1) + (stackedR.isEmpty ? 0 : 1)
                        let gap = totalLanes > 1 ? 2.0 : 0.0
                        let bCross = Swift.max(2.0, (avail - gap * Double(Swift.max(totalLanes - 1, 0))) / Double(Swift.max(totalLanes, 1)))
                        var lane = 0
                        for (stackGroup, isSec) in [(stackedL, false), (stackedR, true)] where !stackGroup.isEmpty {
                            let cPos = baseCross + Double(lane) * (bCross + gap); lane += 1
                            let sc = (isSec && hasY2) ? spec.y2Scale : spec.yScale
                            let dom = (isSec && hasY2) ? dom2 : dom1
                            var pos = 0.0, neg = 0.0
                            for si in stackGroup where ci < spec.series[si].points.count {
                                let v = Double(spec.series[si].points[ci].y)
                                guard v.isFinite, sc == .log10 ? (v > 0) : (v != 0) else { continue }
                                let v0 = v >= 0 ? (sc == .log10 && pos == 0 ? dom.lowerBound : pos) : (neg + v)
                                let v1 = v >= 0 ? (pos + v) : neg
                                if v >= 0 { pos += v } else { neg += v }
                                let f0 = mapAxisValue(v0, domain: dom, scale: sc), f1 = mapAxisValue(v1, domain: dom, scale: sc)
                                rects.append((si, ci, cPos, plot.bottom - Swift.max(f0, f1) * plot.h, bCross, Swift.max(abs(f1 - f0) * plot.h, 1.0)))
                            }
                        }
                        for si in grouped {
                            let myLane = lane; lane += 1
                            guard ci < spec.series[si].points.count else { continue }
                            let s = spec.series[si], v = Double(s.points[ci].y)
                            let useY2 = composed && s.secondaryAxis && hasY2
                            let sc = useY2 ? spec.y2Scale : spec.yScale
                            let dom = useY2 ? dom2 : dom1
                            guard v.isFinite, sc == .log10 ? (v > 0) : (v != 0) else { continue }
                            let f0 = mapAxisValue(sc == .log10 ? dom.lowerBound : 0.0, domain: dom, scale: sc)
                            let f1 = mapAxisValue(v, domain: dom, scale: sc)
                            let cPos = baseCross + Double(myLane) * (bCross + gap)
                            let (bx, by, bw, bh) = horiz
                                ? (plot.x + Swift.min(f0, f1) * plot.w, cPos, Swift.max(abs(f1 - f0) * plot.w, 3.0), bCross)
                                : (cPos, plot.bottom - Swift.max(f0, f1) * plot.h, bCross, Swift.max(abs(f1 - f0) * plot.h, 3.0))
                            rects.append((si, ci, bx, by, bw, bh))
                        }
                    }
                }
                for r in rects.reversed() where x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h {
                    if let g = UInt16(exactly: r.si), let it = UInt16(exactly: r.ci) { return NvChartSelection(groupIdx: g, itemIdx: it) }
                }
                guard x >= plot.x, x <= plot.right, y >= plot.y, y <= plot.bottom else { return nil }
                let cat = Swift.min(cats - 1, Swift.max(0, Int(floor((horiz ? (y - plot.y) / plot.h : (x - plot.x) / plot.w) * Double(cats)))))
                var bestD2 = Double.infinity, best: NvChartSelection?
                for r in rects where r.ci == cat {
                    let cx = r.x + r.w * 0.5, cy = r.y + r.h * 0.5, d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy)
                    if d2 < bestD2, let g = UInt16(exactly: r.si), let it = UInt16(exactly: r.ci) { bestD2 = d2; best = NvChartSelection(groupIdx: g, itemIdx: it) }
                }
                return best
            }

            if composed {
                if let h = findLine(maxDist: 14.0) { return h }
                if let h = findBar() { return h }
                return findLine(maxDist: nil)
            }
            if spec.kind == .bar || spec.kind == .stackedBar { return findBar() }
            return findLine(maxDist: nil)
        }
    }
}
