import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Renders `Visual::border_shape` (`nv.res.box_shape`) geometry, `box-shadow` stacks, gradient
/// fills, concave-safe inner borders, and offset focus outlines via `NvBoxShape`.
internal enum NvShapePaint {
    /// Borrows active `nv.res.box_shape` bytes of resource `resId` directly from the runtime scene
    /// without copying into `[UInt8]`.
    static func withBoxShape<R>(
        _ resId: UInt32,
        _ t: NvRuntimeTables,
        store: NvSceneStore,
        _ body: (UnsafeRawBufferPointer) -> R
    ) -> R? {
        guard resId != 0 else { return nil }
        return store.withFlatResource(resId, kind: NvBoxShape.resourceKind, in: t.scene) { raw -> R? in
            NvBoxShape.isActive(raw) ? body(raw) : nil
        } ?? nil
    }

    static func resolveBoxShadows(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore) -> [NvBoxShadow] {
        let resId = t.boxShadowsResourceId(i)
        guard resId != 0 else { return [] }
        return (store.withFlatResource(resId, kind: NvBoxShadowsView.resourceKind, in: t.scene) {
            NvBoxShadowsView.decode($0)?.shadows
        } ?? nil) ?? []
    }

    /// Builds a SwiftUI `Path` for borrowed `nv.res.box_shape` bytes anchored at `rect` with signed `inset`.
    static func boxShapePath(_ bytes: UnsafeRawBufferPointer, in rect: CGRect, inset: CGFloat = 0) -> Path? {
        guard rect.width > 0, rect.height > 0, rect.origin.x.isFinite, rect.origin.y.isFinite,
              rect.width.isFinite, rect.height.isFinite, inset.isFinite
        else { return nil }
        var path = Path()
        let ok = NvBoxShape.resolve(bytes: bytes, in: rect, inset: inset) { cmd in
            switch cmd {
            case let .moveTo(x, y):
                path.move(to: CGPoint(x: CGFloat(x), y: CGFloat(y)))
            case let .lineTo(x, y):
                path.addLine(to: CGPoint(x: CGFloat(x), y: CGFloat(y)))
            case let .cubicTo(c1x, c1y, c2x, c2y, x, y):
                path.addCurve(
                    to: CGPoint(x: CGFloat(x), y: CGFloat(y)),
                    control1: CGPoint(x: CGFloat(c1x), y: CGFloat(c1y)),
                    control2: CGPoint(x: CGFloat(c2x), y: CGFloat(c2y))
                )
            case .close:
                path.closeSubpath()
            }
        }
        return ok && !path.isEmpty ? path : nil
    }

    /// Resolves solid, wide-color, linear gradient, or radial gradient `GraphicsContext.Shading`.
    static func resolveBackgroundShading(
        _ t: NvRuntimeTables,
        _ i: Int,
        in rect: CGRect,
        store: NvSceneStore? = nil
    ) -> GraphicsContext.Shading? {
        let fillRes = t.backgroundFillResourceId(i)
        let decodedFill: NvBackgroundFillView? = if fillRes != 0 {
            (store?.withFlatResource(fillRes, kind: NvBackgroundFillView.resourceKind, in: t.scene) {
                NvBackgroundFillView.decode($0)
            } ?? nil)
                ?? t.flatResource(fillRes, kind: NvBackgroundFillView.resourceKind).flatMap { NvBackgroundFillView.decode($0) }
        } else {
            nil
        }
        if let fill = decodedFill {
            switch fill {
            case let .wideSolid(wc):
                return NvSceneRenderer.wideColor(wc).map { .color($0) }
            case let .solid(rgba):
                return NvSceneRenderer.color(NvColor(rgba)).map { .color($0) }
            case let .linear(angleDeg, stops):
                guard !stops.isEmpty else { break }
                let gradStops = stops.map { stop in
                    Gradient.Stop(
                        color: NvSceneRenderer.color(NvColor(stop.color)) ?? .clear,
                        location: CGFloat(min(max(stop.offset, 0), 1))
                    )
                }
                let rad = Double(angleDeg) * .pi / 180.0
                let dx = CGFloat(sin(rad))
                let dy = CGFloat(-cos(rad))
                let halfLen = (abs(dx) * rect.width + abs(dy) * rect.height) * 0.5
                let cx = rect.midX, cy = rect.midY
                let start = CGPoint(x: cx - dx * halfLen, y: cy - dy * halfLen)
                let end = CGPoint(x: cx + dx * halfLen, y: cy + dy * halfLen)
                return .linearGradient(Gradient(stops: gradStops), startPoint: start, endPoint: end)
            case let .radial(centerX, centerY, radius, stops):
                guard !stops.isEmpty else { break }
                let gradStops = stops.map { stop in
                    Gradient.Stop(
                        color: NvSceneRenderer.color(NvColor(stop.color)) ?? .clear,
                        location: CGFloat(min(max(stop.offset, 0), 1))
                    )
                }
                let center = CGPoint(
                    x: rect.minX + CGFloat(centerX) * rect.width,
                    y: rect.minY + CGFloat(centerY) * rect.height
                )
                let endRadius = max(0, CGFloat(radius) * max(rect.width, rect.height) * 0.5)
                return .radialGradient(Gradient(stops: gradStops), center: center, startRadius: 0, endRadius: endRadius)
            case let .conic(centerX, centerY, startAngleRad, stops):
                guard !stops.isEmpty else { break }
                let gradStops = stops.map { stop in
                    Gradient.Stop(
                        color: NvSceneRenderer.color(NvColor(stop.color)) ?? .clear,
                        location: CGFloat(min(max(stop.offset, 0), 1))
                    )
                }
                let center = CGPoint(
                    x: rect.minX + CGFloat(centerX) * rect.width,
                    y: rect.minY + CGFloat(centerY) * rect.height
                )
                // SwiftUI conicGradient angle 0° is 3 o'clock clockwise; CSS 0° is 12 o'clock clockwise.
                return .conicGradient(
                    Gradient(stops: gradStops),
                    center: center,
                    angle: Angle(radians: Double(startAngleRad)) - .degrees(90)
                )
            }
        }
        return NvSceneRenderer.color(t.background(i)).map { .color($0) }
    }

    /// Padding-box path (`inset = borderWidth`) that children clip to and inset shadows paint in.
    /// A border wide enough to collapse the shape yields an empty path (children clip to nothing,
    /// no inset shadows), never the outer path.
    static func boxShapeInnerPath(_ bytes: UnsafeRawBufferPointer, outer: Path, in rect: CGRect, borderWidth: CGFloat) -> Path {
        borderWidth > 0 ? (boxShapePath(bytes, in: rect, inset: borderWidth) ?? Path()) : outer
    }

    @inline(__always)
    private static func cubicArcLength(_ p0: CGPoint, _ p1: CGPoint, _ p2: CGPoint, _ p3: CGPoint) -> CGFloat {
        let ax = p1.x - p0.x, ay = p1.y - p0.y
        let bx = p2.x - p1.x, by = p2.y - p1.y
        let cx = p3.x - p2.x, cy = p3.y - p2.y
        @inline(__always)
        func term(_ t: CGFloat, _ w: CGFloat) -> CGFloat {
            let mt = 1 - t
            return w * hypot(3 * mt * mt * ax + 6 * mt * t * bx + 3 * t * t * cx,
                             3 * mt * mt * ay + 6 * mt * t * by + 3 * t * t * cy)
        }
        return term(0.046_910_08, 0.118_463_44)
            + term(0.230_765_34, 0.239_314_34)
            + term(0.5, 0.284_444_44)
            + term(0.769_234_66, 0.239_314_34)
            + term(0.953_089_92, 0.118_463_44)
    }

    /// Exact arc-length perimeter of a SwiftUI `Path` via 5-point Gauss-Legendre cubic quadrature (zero allocations).
    static func pathPerimeter(_ path: Path) -> Float {
        var start = CGPoint.zero
        var cur = CGPoint.zero
        var hasSubpath = false
        var total: CGFloat = 0
        path.cgPath.applyWithBlock { ptr in
            let el = ptr.pointee
            let pts = el.points
            switch el.type {
            case .moveToPoint:
                start = pts[0]; cur = pts[0]; hasSubpath = true
            case .addLineToPoint:
                total += hypot(pts[0].x - cur.x, pts[0].y - cur.y); cur = pts[0]
            case .addQuadCurveToPoint:
                let c1 = CGPoint(x: cur.x + (2.0 / 3.0) * (pts[0].x - cur.x), y: cur.y + (2.0 / 3.0) * (pts[0].y - cur.y))
                let c2 = CGPoint(x: pts[1].x + (2.0 / 3.0) * (pts[0].x - pts[1].x), y: pts[1].y + (2.0 / 3.0) * (pts[0].y - pts[1].y))
                total += cubicArcLength(cur, c1, c2, pts[1])
                cur = pts[1]
            case .addCurveToPoint:
                total += cubicArcLength(cur, pts[0], pts[1], pts[2])
                cur = pts[2]
            case .closeSubpath:
                if hasSubpath {
                    total += hypot(start.x - cur.x, start.y - cur.y)
                    cur = start; hasSubpath = false
                }
            @unknown default:
                break
            }
        }
        return Float(total)
    }

    /// Builds a `StrokeStyle` honoring `NvBorderStyle` (`solid`, `dashed`, `dotted`) and optional
    /// custom `NvDashPattern` with perimeter alignment and round/square cap compensation.
    static func strokeStyle(
        _ style: NvBorderStyle,
        width: CGFloat,
        dashWidth: CGFloat? = nil,
        perimeter: Float = 0,
        dash: NvDashPattern? = nil,
        lineJoin: CGLineJoin = .miter
    ) -> StrokeStyle {
        let effW = Float(dashWidth ?? width)
        if let res = NvResolvedBoxBorders.resolveDashPattern(
            style: style, strokeWidth: effW, perimeterPx: perimeter, pattern: dash
        ) {
            let cap: CGLineCap
            switch UInt32(res.cap) {
            case nvStrokeCapRound: cap = .round
            case nvStrokeCapSquare: cap = .square
            default: cap = .butt
            }
            let on: Float
            let off: Float
            if res.on <= 0 && cap != .butt {
                let eps = min(0.01, res.off * 0.25)
                on = eps
                off = max(res.off - eps, eps)
            } else {
                on = res.on
                off = res.off
            }
            return StrokeStyle(
                lineWidth: width,
                lineCap: cap,
                lineJoin: lineJoin,
                dash: [CGFloat(on), CGFloat(off)]
            )
        }
        return StrokeStyle(lineWidth: width, lineJoin: lineJoin)
    }

    private static func drawPerSideEdges(_ rb: NvResolvedBoxBorders, rect: CGRect, into ctx: inout GraphicsContext) {
        let sides = [rb.top, rb.right, rb.bottom, rb.left]
        let allSolid = sides.allSatisfy { !$0.isVisible || $0.style == .solid }
        let x0 = rect.minX, y0 = rect.minY, x1 = rect.maxX, y1 = rect.maxY
        if allSolid {
            let tw = rb.top.isVisible ? CGFloat(rb.top.width) : 0
            let rw = rb.right.isVisible ? CGFloat(rb.right.width) : 0
            let bw = rb.bottom.isVisible ? CGFloat(rb.bottom.width) : 0
            let lw = rb.left.isVisible ? CGFloat(rb.left.width) : 0
            func fillTrap(_ s: NvResolvedSideBorder, _ a: CGPoint, _ b: CGPoint, _ c: CGPoint, _ d: CGPoint) {
                guard s.isVisible, let col = NvSceneRenderer.color(NvColor(s.color)) else { return }
                var p = Path(); p.move(to: a); p.addLine(to: b); p.addLine(to: c); p.addLine(to: d); p.closeSubpath()
                ctx.fill(p, with: .color(col))
            }
            fillTrap(rb.top, CGPoint(x: x0, y: y0), CGPoint(x: x1, y: y0), CGPoint(x: x1 - rw, y: y0 + tw), CGPoint(x: x0 + lw, y: y0 + tw))
            fillTrap(rb.right, CGPoint(x: x1, y: y0), CGPoint(x: x1, y: y1), CGPoint(x: x1 - rw, y: y1 - bw), CGPoint(x: x1 - rw, y: y0 + tw))
            fillTrap(rb.bottom, CGPoint(x: x1, y: y1), CGPoint(x: x0, y: y1), CGPoint(x: x0 + lw, y: y1 - bw), CGPoint(x: x1 - rw, y: y1 - bw))
            fillTrap(rb.left, CGPoint(x: x0, y: y1), CGPoint(x: x0, y: y0), CGPoint(x: x0 + lw, y: y0 + tw), CGPoint(x: x0 + lw, y: y1 - bw))
        } else {
            let minDouble = CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth)
            func strokeEdge(_ s: NvResolvedSideBorder, _ p0: CGPoint, _ p1: CGPoint, _ nx: CGFloat, _ ny: CGFloat) {
                guard s.isVisible, let col = NvSceneRenderer.color(NvColor(s.color)) else { return }
                let w = CGFloat(s.width)
                if s.style == .double && w >= minDouble {
                    let band = w / 3, off = (w - band) * 0.5
                    for k: CGFloat in [-1, 1] {
                        var p = Path()
                        p.move(to: CGPoint(x: p0.x + nx * off * k, y: p0.y + ny * off * k))
                        p.addLine(to: CGPoint(x: p1.x + nx * off * k, y: p1.y + ny * off * k))
                        ctx.stroke(p, with: .color(col), lineWidth: band)
                    }
                    return
                }
                var p = Path(); p.move(to: p0); p.addLine(to: p1)
                let edgeLen = Float(hypot(p1.x - p0.x, p1.y - p0.y))
                ctx.stroke(p, with: .color(col), style: strokeStyle(s.style, width: w, perimeter: edgeLen, dash: rb.dash))
            }
            strokeEdge(rb.top, CGPoint(x: x0, y: y0 + CGFloat(rb.top.width) * 0.5), CGPoint(x: x1, y: y0 + CGFloat(rb.top.width) * 0.5), 0, 1)
            strokeEdge(rb.right, CGPoint(x: x1 - CGFloat(rb.right.width) * 0.5, y: y0), CGPoint(x: x1 - CGFloat(rb.right.width) * 0.5, y: y1), 1, 0)
            strokeEdge(rb.bottom, CGPoint(x: x0, y: y1 - CGFloat(rb.bottom.width) * 0.5), CGPoint(x: x1, y: y1 - CGFloat(rb.bottom.width) * 0.5), 0, 1)
            strokeEdge(rb.left, CGPoint(x: x0 + CGFloat(rb.left.width) * 0.5, y: y0), CGPoint(x: x0 + CGFloat(rb.left.width) * 0.5, y: y1), 1, 0)
        }
    }

    /// Concave-safe CSS border-box inner border for `border_shape` nodes, handling uniform
    /// (`solid`, `double`, `dashed`, `dotted`) and per-side clipped borders.
    static func strokeBoxShapeBorders(
        _ bytes: UnsafeRawBufferPointer?,
        outerPath: Path,
        rb: NvResolvedBoxBorders,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        guard rb.hasVisibleBorder else { return }
        let fillStyle = FillStyle(eoFill: bytes.map { !NvBoxShape.isNonZeroFillRule($0) } ?? true)
        if !rb.isUniformBorder {
            var clipped = ctx
            clipped.clip(to: outerPath, style: fillStyle)
            drawPerSideEdges(rb, rect: rect, into: &clipped)
            return
        }
        let s = rb.top
        let width = CGFloat(s.width)
        guard width > 0, s.style != .none_, let color = NvSceneRenderer.color(NvColor(s.color)) else { return }
        func strokeSolidBand(_ p: Path, _ bw: CGFloat) {
            var borderCtx = ctx
            borderCtx.clip(to: p, style: fillStyle)
            borderCtx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: bw * 2, lineJoin: .round))
        }
        if s.style == .double && width >= CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth) {
            let band = width / 3
            strokeSolidBand(outerPath, band)
            if let bytes, let inner = boxShapePath(bytes, in: rect, inset: width - band) {
                strokeSolidBand(inner, band)
            }
            return
        }
        if s.style == .dashed || s.style == .dotted {
            if let bytes, let midPath = boxShapePath(bytes, in: rect, inset: width * 0.5) {
                let perim = pathPerimeter(midPath)
                ctx.stroke(midPath, with: .color(color), style: strokeStyle(s.style, width: width, perimeter: perim, dash: rb.dash, lineJoin: .round))
                return
            }
            var borderCtx = ctx
            borderCtx.clip(to: outerPath, style: fillStyle)
            let perim = pathPerimeter(outerPath)
            borderCtx.stroke(outerPath, with: .color(color), style: strokeStyle(s.style, width: width * 2, dashWidth: width, perimeter: perim, dash: rb.dash, lineJoin: .round))
            return
        }
        strokeSolidBand(outerPath, width)
    }

    /// Paints resolved uniform or per-side borders (including dashed/dotted/double) around `rect`.
    static func strokeResolvedBorders(
        _ rb: NvResolvedBoxBorders,
        rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        into ctx: inout GraphicsContext
    ) {
        guard rb.hasVisibleBorder else { return }
        if rb.isUniformBorder {
            let s = rb.top
            let bw = CGFloat(s.width)
            guard bw > 0, s.style != .none_, let col = NvSceneRenderer.color(NvColor(s.color)) else { return }
            if s.style == .double && bw >= CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth) {
                let band = bw / 3
                for inset in [band * 0.5, bw - band * 0.5] {
                    let sr = rect.insetBy(dx: inset, dy: inset)
                    guard sr.width > 0, sr.height > 0 else { continue }
                    let p = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset), style: cornerStyle) : Path(sr)
                    ctx.stroke(p, with: .color(col), lineWidth: band)
                }
                return
            }
            let inset = bw * 0.5
            let sr = rect.width > bw && rect.height > bw ? rect.insetBy(dx: inset, dy: inset) : rect
            let cr = radius > 0 ? max(0, radius - inset) : 0
            let p = cr > 0 ? Path(roundedRect: sr, cornerRadius: cr, style: cornerStyle) : Path(sr)
            let perim = NvResolvedBoxBorders.rrectPerimeter(
                width: Float(sr.width), height: Float(sr.height),
                radius: Float(cr), continuous: cornerStyle == .continuous
            )
            ctx.stroke(p, with: .color(col), style: strokeStyle(s.style, width: bw, perimeter: perim, dash: rb.dash))
            return
        }
        if radius > 0 {
            var clipped = ctx
            clipped.clip(to: Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle))
            drawPerSideEdges(rb, rect: rect, into: &clipped)
        } else {
            drawPerSideEdges(rb, rect: rect, into: &ctx)
        }
    }

    /// Paints a decoupled layout-neutral focus ring (with optional offset color band & inset polarity).
    static func drawFocusRing(
        _ ring: NvResolvedRing,
        in rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        borderShapeBytes: UnsafeRawBufferPointer?,
        into ctx: inout GraphicsContext
    ) {
        guard ring.isVisible else { return }
        func strokeBand(width: CGFloat, offset: CGFloat, color: Color) {
            guard width > 0 else { return }
            let mid = offset + width * 0.5
            if let bytes = borderShapeBytes, let p = boxShapePath(bytes, in: rect, inset: -mid) {
                ctx.stroke(p, with: .color(color), style: StrokeStyle(lineWidth: width, lineJoin: .round))
                return
            }
            let sw = rect.width + 2 * mid, sh = rect.height + 2 * mid
            guard sw > 0, sh > 0 else { return }
            let r = CGRect(x: rect.minX - mid, y: rect.minY - mid, width: sw, height: sh)
            let cr = radius > 0 ? min(max(0, radius + mid), min(sw, sh) * 0.5) : 0
            ctx.stroke(cr > 0 ? Path(roundedRect: r, cornerRadius: cr, style: cornerStyle) : Path(r), with: .color(color), lineWidth: width)
        }
        let ow = CGFloat(ring.offsetWidth), rw = CGFloat(ring.width)
        if ow > 0, let oc = NvSceneRenderer.color(NvColor(ring.offsetColor)) {
            strokeBand(width: ow, offset: ring.inset ? -ow : 0, color: oc)
        }
        if let rc = NvSceneRenderer.color(NvColor(ring.color)) {
            strokeBand(width: rw, offset: ring.inset ? -(ow + rw) : ow, color: rc)
        }
    }

    /// Focus `outline` around `border_shape`: handles `solid`, `double`, `dashed`, and `dotted`.
    static func drawOutline(
        bytes: UnsafeRawBufferPointer,
        in rect: CGRect,
        width: CGFloat,
        offset: CGFloat,
        color: Color,
        style: NvBorderStyle = .solid,
        into ctx: inout GraphicsContext
    ) {
        guard width.isFinite, width > 0, style != .none_ else { return }
        let off = offset.isFinite ? offset : 0
        if style == .double && width >= CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth) {
            let band = width / 3
            drawOutline(bytes: bytes, in: rect, width: band, offset: off, color: color, style: .solid, into: &ctx)
            drawOutline(bytes: bytes, in: rect, width: band, offset: off + width - band, color: color, style: .solid, into: &ctx)
            return
        }
        if style == .dashed || style == .dotted {
            let mid = -(off + 0.5 * width)
            if mid.isFinite, let midPath = boxShapePath(bytes, in: rect, inset: mid) {
                let perim = pathPerimeter(midPath)
                ctx.stroke(midPath, with: .color(color), style: strokeStyle(style, width: width, perimeter: perim, lineJoin: .round))
                return
            }
        }
        let outerInset = -(off + width)
        guard outerInset.isFinite,
              let outlineOuter = boxShapePath(bytes, in: rect, inset: outerInset)
        else { return }
        var outlineCtx = ctx
        outlineCtx.clip(to: outlineOuter, style: FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(bytes)))
        let perim = pathPerimeter(outlineOuter)
        outlineCtx.stroke(outlineOuter, with: .color(color), style: strokeStyle(style, width: width * 2, dashWidth: width, perimeter: perim, lineJoin: .round))
    }
}
