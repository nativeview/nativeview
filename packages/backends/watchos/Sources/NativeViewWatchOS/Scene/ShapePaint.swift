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

    private static func gradient(from stops: [NvGradientStop]) -> Gradient {
        Gradient(stops: stops.map { stop in
            Gradient.Stop(
                color: NvSceneRenderer.color(NvColor(stop.color)) ?? .clear,
                location: CGFloat(min(max(stop.offset, 0), 1))
            )
        })
    }

    /// Resolves solid, wide-color, linear gradient, or radial gradient `GraphicsContext.Shading`.
    static func resolveBackgroundShading(
        _ t: NvRuntimeTables, _ i: Int, in rect: CGRect, store: NvSceneStore? = nil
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
                let rad = Double(angleDeg) * .pi / 180.0
                let dx = CGFloat(sin(rad))
                let dy = CGFloat(-cos(rad))
                let halfLen = (abs(dx) * rect.width + abs(dy) * rect.height) * 0.5
                return .linearGradient(
                    gradient(from: stops),
                    startPoint: CGPoint(x: rect.midX - dx * halfLen, y: rect.midY - dy * halfLen),
                    endPoint: CGPoint(x: rect.midX + dx * halfLen, y: rect.midY + dy * halfLen)
                )
            case let .radial(centerX, centerY, radius, stops):
                guard !stops.isEmpty else { break }
                let center = CGPoint(x: rect.minX + CGFloat(centerX) * rect.width, y: rect.minY + CGFloat(centerY) * rect.height)
                return .radialGradient(
                    gradient(from: stops), center: center, startRadius: 0,
                    endRadius: max(0, CGFloat(radius) * max(rect.width, rect.height) * 0.5)
                )
            case let .conic(centerX, centerY, startAngleRad, stops):
                guard !stops.isEmpty else { break }
                let center = CGPoint(x: rect.minX + CGFloat(centerX) * rect.width, y: rect.minY + CGFloat(centerY) * rect.height)
                // SwiftUI conicGradient angle 0° is 3 o'clock clockwise; CSS 0° is 12 o'clock clockwise.
                return .conicGradient(gradient(from: stops), center: center, angle: Angle(radians: Double(startAngleRad)) - .degrees(90))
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
        _ style: NvBorderStyle, width: CGFloat, dashWidth: CGFloat? = nil,
        perimeter: Float = 0, dash: NvDashPattern? = nil, lineJoin: CGLineJoin = .miter
    ) -> StrokeStyle {
        guard let res = NvResolvedBoxBorders.resolveDashPattern(
            style: style, strokeWidth: Float(dashWidth ?? width), perimeterPx: perimeter, pattern: dash
        ) else {
            return StrokeStyle(lineWidth: width, lineJoin: lineJoin)
        }
        let cap: CGLineCap = switch UInt32(res.cap) {
        case nvStrokeCapRound: .round
        case nvStrokeCapSquare: .square
        default: .butt
        }
        let eps = min(0.01, res.off * 0.25)
        let on = (res.on <= 0 && cap != .butt) ? eps : res.on
        let off = (res.on <= 0 && cap != .butt) ? max(res.off - eps, eps) : res.off
        return StrokeStyle(lineWidth: width, lineCap: cap, lineJoin: lineJoin, dash: [CGFloat(on), CGFloat(off)])
    }

    static func pathTightBounds(_ path: Path?, fallback: CGRect) -> CGRect {
        guard let p = path else { return fallback }
        let b = p.boundingRect
        guard !b.isNull, !b.isEmpty, !b.isInfinite,
              b.origin.x.isFinite, b.origin.y.isFinite,
              b.width.isFinite, b.height.isFinite,
              b.width > 0, b.height > 0
        else { return fallback }
        return b
    }

    static func ellipticalRRectPath(in r: CGRect, radii raw: (CGSize, CGSize, CGSize, CGSize)) -> Path {
        let x0 = r.minX, y0 = r.minY, w = r.width, h = r.height
        let x1 = x0 + w, y1 = y0 + h
        func clean(_ s: CGSize) -> CGSize {
            CGSize(width: s.width.isFinite && s.width > 0 ? s.width : 0,
                   height: s.height.isFinite && s.height > 0 ? s.height : 0)
        }
        var c0 = clean(raw.0), c1 = clean(raw.1), c2 = clean(raw.2), c3 = clean(raw.3)
        var scale: CGFloat = 1
        func limit(_ sum: CGFloat, _ span: CGFloat) {
            if sum > span && sum > 0 { scale = min(scale, span / sum) }
        }
        limit(c0.width + c1.width, w); limit(c3.width + c2.width, w)
        limit(c0.height + c3.height, h); limit(c1.height + c2.height, h)
        if scale < 1 {
            c0 = CGSize(width: c0.width * scale, height: c0.height * scale)
            c1 = CGSize(width: c1.width * scale, height: c1.height * scale)
            c2 = CGSize(width: c2.width * scale, height: c2.height * scale)
            c3 = CGSize(width: c3.width * scale, height: c3.height * scale)
        }
        if c0 == .zero && c1 == .zero && c2 == .zero && c3 == .zero { return Path(r) }
        let omk: CGFloat = 1 - 0.552_284_749_830_793_6
        var p = Path()
        p.move(to: CGPoint(x: x0 + c0.width, y: y0))
        p.addLine(to: CGPoint(x: x1 - c1.width, y: y0))
        if c1.width > 0 && c1.height > 0 {
            p.addCurve(to: CGPoint(x: x1, y: y0 + c1.height),
                       control1: CGPoint(x: x1 - c1.width * omk, y: y0),
                       control2: CGPoint(x: x1, y: y0 + c1.height * omk))
        } else {
            p.addLine(to: CGPoint(x: x1, y: y0)); p.addLine(to: CGPoint(x: x1, y: y0 + c1.height))
        }
        p.addLine(to: CGPoint(x: x1, y: y1 - c2.height))
        if c2.width > 0 && c2.height > 0 {
            p.addCurve(to: CGPoint(x: x1 - c2.width, y: y1),
                       control1: CGPoint(x: x1, y: y1 - c2.height * omk),
                       control2: CGPoint(x: x1 - c2.width * omk, y: y1))
        } else {
            p.addLine(to: CGPoint(x: x1, y: y1)); p.addLine(to: CGPoint(x: x1 - c2.width, y: y1))
        }
        p.addLine(to: CGPoint(x: x0 + c3.width, y: y1))
        if c3.width > 0 && c3.height > 0 {
            p.addCurve(to: CGPoint(x: x0, y: y1 - c3.height),
                       control1: CGPoint(x: x0 + c3.width * omk, y: y1),
                       control2: CGPoint(x: x0, y: y1 - c3.height * omk))
        } else {
            p.addLine(to: CGPoint(x: x0, y: y1)); p.addLine(to: CGPoint(x: x0, y: y1 - c3.height))
        }
        p.addLine(to: CGPoint(x: x0, y: y0 + c0.height))
        if c0.width > 0 && c0.height > 0 {
            p.addCurve(to: CGPoint(x: x0 + c0.width, y: y0),
                       control1: CGPoint(x: x0, y: y0 + c0.height * omk),
                       control2: CGPoint(x: x0 + c0.width * omk, y: y0))
        } else {
            p.addLine(to: CGPoint(x: x0, y: y0)); p.addLine(to: CGPoint(x: x0 + c0.width, y: y0))
        }
        p.closeSubpath()
        return p
    }

    static func convexRectCornerRadii(
        _ outerPath: Path, in ob: CGRect
    ) -> (radii: (CGFloat, CGFloat, CGFloat, CGFloat), continuous: Bool)? {
        let center = CGPoint(x: ob.midX, y: ob.midY)
        var cubicCount = 0
        var anyConcave = false
        var hasTopEdge = false, hasBotEdge = false
        var topMinX = ob.maxX, topMaxX = ob.minX
        var botMinX = ob.maxX, botMaxX = ob.minX
        var cur = CGPoint.zero
        let eps: CGFloat = 0.25
        outerPath.cgPath.applyWithBlock { ptr in
            let el = ptr.pointee, pts = el.points
            switch el.type {
            case .moveToPoint: cur = pts[0]
            case .addLineToPoint:
                let p = pts[0]
                if abs(cur.y - ob.minY) <= eps && abs(p.y - ob.minY) <= eps && abs(p.x - cur.x) > eps {
                    hasTopEdge = true; topMinX = min(topMinX, min(cur.x, p.x)); topMaxX = max(topMaxX, max(cur.x, p.x))
                } else if abs(cur.y - ob.maxY) <= eps && abs(p.y - ob.maxY) <= eps && abs(p.x - cur.x) > eps {
                    hasBotEdge = true; botMinX = min(botMinX, min(cur.x, p.x)); botMaxX = max(botMaxX, max(cur.x, p.x))
                }
                cur = p
            case .addCurveToPoint:
                cubicCount += 1
                let mx = 0.125 * cur.x + 0.375 * pts[0].x + 0.375 * pts[1].x + 0.125 * pts[2].x
                let my = 0.125 * cur.y + 0.375 * pts[0].y + 0.375 * pts[1].y + 0.125 * pts[2].y
                let cx = 0.5 * (cur.x + pts[2].x), cy = 0.5 * (cur.y + pts[2].y)
                let dm = (mx - center.x) * (mx - center.x) + (my - center.y) * (my - center.y)
                let dc = (cx - center.x) * (cx - center.x) + (cy - center.y) * (cy - center.y)
                if dm + 1e-3 < dc { anyConcave = true }
                cur = pts[2]
            case .addQuadCurveToPoint: cur = pts[1]
            case .closeSubpath: break
            @unknown default: break
            }
        }
        guard cubicCount > 0, !anyConcave, hasTopEdge || hasBotEdge else { return nil }
        let continuous = cubicCount > 4
        let div: CGFloat = continuous ? 1.528_665 : 1.0
        let half = min(ob.width, ob.height) * 0.5
        let tl = hasTopEdge ? min(max(0, (topMinX - ob.minX) / div), half) : 0
        let tr = hasTopEdge ? min(max(0, (ob.maxX - topMaxX) / div), half) : 0
        let br = hasBotEdge ? min(max(0, (ob.maxX - botMaxX) / div), half) : 0
        let bl = hasBotEdge ? min(max(0, (botMinX - ob.minX) / div), half) : 0
        return ((tl, tr, br, bl), continuous)
    }

    static func shapeIgnoresInset(
        _ bytes: UnsafeRawBufferPointer, outerPath: Path, in rect: CGRect, probe: CGFloat
    ) -> Bool {
        guard probe > 0, let insetPath = boxShapePath(bytes, in: rect, inset: probe) else { return false }
        return outerPath.cgPath == insetPath.cgPath
    }

    static func innerBorderContourPath(
        bytes: UnsafeRawBufferPointer?,
        outerPath: Path?,
        outerBounds ob: CGRect,
        rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        widths w: (t: CGFloat, r: CGFloat, b: CGFloat, l: CGFloat)
    ) -> Path? {
        let iw = ob.width - w.l - w.r, ih = ob.height - w.t - w.b
        guard iw > 0, ih > 0 else { return nil }
        let innerRect = CGRect(x: ob.minX + w.l, y: ob.minY + w.t, width: iw, height: ih)
        let uniformW = w.t == w.r && w.r == w.b && w.b == w.l
        if let bytes {
            if uniformW {
                return w.t > 0 ? boxShapePath(bytes, in: rect, inset: w.t) : outerPath
            }
            if let outer = outerPath {
                if shapeIgnoresInset(bytes, outerPath: outer, in: rect, probe: 1) { return outer }
                if let cr = convexRectCornerRadii(outer, in: ob) {
                    let (r0, r1, r2, r3) = cr.radii
                    return ellipticalRRectPath(in: innerRect, radii: (
                        CGSize(width: max(0, r0 - w.l), height: max(0, r0 - w.t)),
                        CGSize(width: max(0, r1 - w.r), height: max(0, r1 - w.t)),
                        CGSize(width: max(0, r2 - w.r), height: max(0, r2 - w.b)),
                        CGSize(width: max(0, r3 - w.l), height: max(0, r3 - w.b))
                    ))
                }
                let sx = iw / ob.width, sy = ih / ob.height
                let tx = CGAffineTransform(
                    a: sx, b: 0, c: 0, d: sy,
                    tx: innerRect.minX - ob.minX * sx, ty: innerRect.minY - ob.minY * sy
                )
                return outer.applying(tx)
            }
            return Path(innerRect)
        }
        let baseR = max(0, min(radius, min(ob.width, ob.height) * 0.5))
        guard baseR > 0 else { return Path(innerRect) }
        if uniformW {
            let ir = min(max(0, baseR - w.t), min(iw, ih) * 0.5)
            return ir > 0 ? Path(roundedRect: innerRect, cornerRadius: ir, style: cornerStyle) : Path(innerRect)
        }
        return ellipticalRRectPath(in: innerRect, radii: (
            CGSize(width: max(0, baseR - w.l), height: max(0, baseR - w.t)),
            CGSize(width: max(0, baseR - w.r), height: max(0, baseR - w.t)),
            CGSize(width: max(0, baseR - w.r), height: max(0, baseR - w.b)),
            CGSize(width: max(0, baseR - w.l), height: max(0, baseR - w.b))
        ))
    }
}
