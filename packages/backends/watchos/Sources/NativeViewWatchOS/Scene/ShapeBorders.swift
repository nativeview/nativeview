import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Flat-clipped isolated borders (`BorderCornerJoin.flatClip`), curved non-uniform rings
/// (`followCurve` / `SpinnerRecipe`), padding-box clipped `EdgeStripe`, focus rings, and outlines.
extension NvShapePaint {
    private static func sideWidths(_ rb: NvResolvedBoxBorders) -> (t: CGFloat, r: CGFloat, b: CGFloat, l: CGFloat) {
        (
            rb.sidePresent(0) ? CGFloat(rb.top.width) : 0,
            rb.sidePresent(1) ? CGFloat(rb.right.width) : 0,
            rb.sidePresent(2) ? CGFloat(rb.bottom.width) : 0,
            rb.sidePresent(3) ? CGFloat(rb.left.width) : 0
        )
    }

    private static func sideAt(_ rb: NvResolvedBoxBorders, _ idx: Int) -> NvResolvedSideBorder {
        switch idx {
        case 0: return rb.top
        case 1: return rb.right
        case 2: return rb.bottom
        default: return rb.left
        }
    }

    private static func appendSideWedge(
        to path: inout Path, rect: CGRect,
        widths w: (t: CGFloat, r: CGFloat, b: CGFloat, l: CGFloat),
        cornerExt: CGFloat, sideIndex: Int
    ) {
        let x0 = rect.minX, y0 = rect.minY, rw = rect.width, rh = rect.height
        let x1 = x0 + rw, y1 = y0 + rh
        let sx: CGFloat = (w.l + w.r > rw && w.l + w.r > 0) ? (rw / (w.l + w.r)) : 1
        let sy: CGFloat = (w.t + w.b > rh && w.t + w.b > 0) ? (rh / (w.t + w.b)) : 1
        func cornerPt(_ wx: CGFloat, _ wy: CGFloat) -> CGPoint {
            let dx = wx * sx, dy = wy * sy
            if cornerExt <= 0 { return CGPoint(x: dx, y: dy) }
            if dx == 0 && dy == 0 { return .zero }
            if dx == 0 { return CGPoint(x: 0, y: min(max(dy, cornerExt), rh)) }
            if dy == 0 { return CGPoint(x: min(max(dx, cornerExt), rw), y: 0) }
            let scale = max(cornerExt / max(dx, dy), 1)
            return CGPoint(x: min(dx * scale, rw * 0.5), y: min(dy * scale, rh * 0.5))
        }
        let tl = cornerPt(w.l, w.t), tr = cornerPt(w.r, w.t)
        let br = cornerPt(w.r, w.b), bl = cornerPt(w.l, w.b)
        let pts: (CGPoint, CGPoint, CGPoint, CGPoint) = switch sideIndex {
        case 0: (CGPoint(x: x0, y: y0), CGPoint(x: x1, y: y0), CGPoint(x: x1 - tr.x, y: y0 + tr.y), CGPoint(x: x0 + tl.x, y: y0 + tl.y))
        case 1: (CGPoint(x: x1, y: y0), CGPoint(x: x1, y: y1), CGPoint(x: x1 - br.x, y: y1 - br.y), CGPoint(x: x1 - tr.x, y: y0 + tr.y))
        case 2: (CGPoint(x: x1, y: y1), CGPoint(x: x0, y: y1), CGPoint(x: x0 + bl.x, y: y1 - bl.y), CGPoint(x: x1 - br.x, y: y1 - br.y))
        default: (CGPoint(x: x0, y: y1), CGPoint(x: x0, y: y0), CGPoint(x: x0 + tl.x, y: y0 + tl.y), CGPoint(x: x0 + bl.x, y: y1 - bl.y))
        }
        path.move(to: pts.0); path.addLine(to: pts.1); path.addLine(to: pts.2); path.addLine(to: pts.3); path.closeSubpath()
    }

    /// Paints a flush padding-box clipped `EdgeStripe` above background and below borders.
    static func drawEdgeStripe(
        _ rb: NvResolvedBoxBorders,
        rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        borderShapeBytes: UnsafeRawBufferPointer?,
        outerPath: Path?,
        into ctx: inout GraphicsContext
    ) {
        guard let stripe = rb.stripe, stripe.isVisible,
              let col = NvSceneRenderer.color(NvColor(stripe.color)),
              rect.width > 0, rect.height > 0
        else { return }
        let ob = pathTightBounds(outerPath, fallback: rect)
        let bw = sideWidths(rb)
        let padW = ob.width - bw.l - bw.r, padH = ob.height - bw.t - bw.b
        guard padW > 0, padH > 0 else { return }
        let padRect = CGRect(x: ob.minX + bw.l, y: ob.minY + bw.t, width: padW, height: padH)
        let sw = CGFloat(stripe.width)
        let stripeRect: CGRect = switch stripe.side {
        case 0: CGRect(x: padRect.minX, y: padRect.minY, width: padW, height: min(sw, padH))
        case 1: CGRect(x: padRect.maxX - min(sw, padW), y: padRect.minY, width: min(sw, padW), height: padH)
        case 2: CGRect(x: padRect.minX, y: padRect.maxY - min(sw, padH), width: padW, height: min(sw, padH))
        case 3: CGRect(x: padRect.minX, y: padRect.minY, width: min(sw, padW), height: padH)
        default: .zero
        }
        guard stripeRect.width > 0, stripeRect.height > 0 else { return }
        let hasBorder = bw.t > 0 || bw.r > 0 || bw.b > 0 || bw.l > 0
        let needClip = borderShapeBytes != nil || radius > 0
        if needClip {
            let clipPath: Path? = if hasBorder {
                innerBorderContourPath(bytes: borderShapeBytes, outerPath: outerPath, outerBounds: ob,
                                       rect: rect, radius: radius, cornerStyle: cornerStyle, widths: bw)
            } else {
                outerPath ?? (radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect))
            }
            guard let clip = clipPath, !clip.isEmpty else { return }
            let fillStyle = borderShapeBytes.map { FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule($0)) } ?? FillStyle()
            var clipped = ctx
            clipped.clip(to: clip, style: fillStyle)
            clipped.fill(Path(stripeRect), with: .color(col))
        } else {
            ctx.fill(Path(stripeRect), with: .color(col))
        }
    }

    private static func strokeStraightEdge(
        _ s: NvResolvedSideBorder, _ p0: CGPoint, _ p1: CGPoint, _ nx: CGFloat, _ ny: CGFloat,
        dash: NvDashPattern?, into ctx: inout GraphicsContext
    ) {
        guard s.isVisible, let col = NvSceneRenderer.color(NvColor(s.color)) else { return }
        let w = CGFloat(s.width)
        if s.style == .double && w >= CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth) {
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
        ctx.stroke(p, with: .color(col), style: strokeStyle(s.style, width: w, perimeter: edgeLen, dash: dash))
    }

    private static func drawPerSideBorders(
        _ rb: NvResolvedBoxBorders,
        rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        borderShapeBytes: UnsafeRawBufferPointer?,
        outerPath: Path?,
        into ctx: inout GraphicsContext
    ) {
        let ob = pathTightBounds(outerPath, fallback: rect)
        let widths = sideWidths(rb)
        let isRoundedOrShaped = borderShapeBytes != nil || radius > 0
        let fillStyle = borderShapeBytes.map { FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule($0)) } ?? FillStyle()
        let effectiveOuter: Path = outerPath ?? (radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect))
        var clipped = ctx
        if isRoundedOrShaped { clipped.clip(to: effectiveOuter, style: fillStyle) }

        // 1. Flat-clipped isolated solid sides: axis-aligned strips anchored to `ob`.
        let fsx: CGFloat = (widths.l + widths.r > ob.width && widths.l + widths.r > 0) ? (ob.width / (widths.l + widths.r)) : 1
        let fsy: CGFloat = (widths.t + widths.b > ob.height && widths.t + widths.b > 0) ? (ob.height / (widths.t + widths.b)) : 1
        var anyCurved = false
        for i in 0..<4 {
            let s = sideAt(rb, i)
            guard s.isVisible else { continue }
            guard rb.isFlatClippedSide(i) else { anyCurved = true; continue }
            guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let strip: CGRect = switch i {
            case 0: CGRect(x: ob.minX, y: ob.minY, width: ob.width, height: widths.t * fsy)
            case 1: CGRect(x: ob.maxX - widths.r * fsx, y: ob.minY, width: widths.r * fsx, height: ob.height)
            case 2: CGRect(x: ob.minX, y: ob.maxY - widths.b * fsy, width: ob.width, height: widths.b * fsy)
            default: CGRect(x: ob.minX, y: ob.minY, width: widths.l * fsx, height: ob.height)
            }
            clipped.fill(Path(strip), with: .color(col))
        }
        guard anyCurved else { return }

        let minDouble = CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth)
        if !isRoundedOrShaped {
            for i in 0..<4 {
                let s = sideAt(rb, i)
                guard s.isVisible, !rb.isFlatClippedSide(i) else { continue }
                if s.style == .solid || (s.style == .double && CGFloat(s.width) < minDouble) {
                    guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
                    var trap = Path()
                    appendSideWedge(to: &trap, rect: ob, widths: widths, cornerExt: 0, sideIndex: i)
                    clipped.fill(trap, with: .color(col))
                } else {
                    let hw = CGFloat(s.width) * 0.5
                    switch i {
                    case 0: strokeStraightEdge(s, CGPoint(x: ob.minX, y: ob.minY + hw), CGPoint(x: ob.maxX, y: ob.minY + hw), 0, 1, dash: rb.dash, into: &clipped)
                    case 1: strokeStraightEdge(s, CGPoint(x: ob.maxX - hw, y: ob.minY), CGPoint(x: ob.maxX - hw, y: ob.maxY), 1, 0, dash: rb.dash, into: &clipped)
                    case 2: strokeStraightEdge(s, CGPoint(x: ob.minX, y: ob.maxY - hw), CGPoint(x: ob.maxX, y: ob.maxY - hw), 0, 1, dash: rb.dash, into: &clipped)
                    default: strokeStraightEdge(s, CGPoint(x: ob.minX + hw, y: ob.minY), CGPoint(x: ob.minX + hw, y: ob.maxY), 1, 0, dash: rb.dash, into: &clipped)
                    }
                }
            }
            return
        }

        // 2. Curved rounded-rect / BoxShape sides: EvenOdd ring masked by miter wedges.
        let halfMin = min(ob.width, ob.height) * 0.5
        let cornerExt: CGFloat = if borderShapeBytes != nil {
            if let cr = convexRectCornerRadii(effectiveOuter, in: ob) {
                min(max(max(cr.radii.0, cr.radii.1), max(cr.radii.2, cr.radii.3)) * (cr.continuous ? 1.53 : 1.0), halfMin)
            } else {
                halfMin
            }
        } else {
            min(max(0, radius) * (cornerStyle == .continuous ? 1.53 : 1.0), halfMin)
        }
        let exactOffset = borderShapeBytes.map { !shapeIgnoresInset($0, outerPath: effectiveOuter, in: rect, probe: 1) } ?? true
        var ringPath = Path()
        if exactOffset {
            ringPath.addPath(effectiveOuter)
            if let inner = innerBorderContourPath(bytes: borderShapeBytes, outerPath: effectiveOuter, outerBounds: ob,
                                                  rect: rect, radius: radius, cornerStyle: cornerStyle, widths: widths) {
                ringPath.addPath(inner)
            }
        }
        var handled = (false, false, false, false)
        func isHandled(_ i: Int) -> Bool { i == 0 ? handled.0 : (i == 1 ? handled.1 : (i == 2 ? handled.2 : handled.3)) }
        func markHandled(_ i: Int) {
            switch i { case 0: handled.0 = true; case 1: handled.1 = true; case 2: handled.2 = true; default: handled.3 = true }
        }
        for i in 0..<4 {
            let s = sideAt(rb, i)
            guard s.isVisible, !rb.isFlatClippedSide(i), !isHandled(i),
                  let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let isSolidLike = s.style == .solid || (s.style == .double && CGFloat(s.width) < minDouble)
            if isSolidLike && exactOffset {
                var wedge = Path()
                for j in i..<4 {
                    let sj = sideAt(rb, j)
                    let sjSolid = sj.style == .solid || (sj.style == .double && CGFloat(sj.width) < minDouble)
                    guard sj.isVisible, !rb.isFlatClippedSide(j), sjSolid, sj.color == s.color else { continue }
                    appendSideWedge(to: &wedge, rect: ob, widths: widths, cornerExt: cornerExt, sideIndex: j)
                    markHandled(j)
                }
                var wCtx = clipped
                wCtx.clip(to: wedge)
                wCtx.fill(ringPath, with: .color(col), style: FillStyle(eoFill: true))
                continue
            }
            var wedge = Path()
            appendSideWedge(to: &wedge, rect: ob, widths: widths, cornerExt: cornerExt, sideIndex: i)
            var wCtx = clipped
            wCtx.clip(to: wedge)
            let w = CGFloat(s.width)
            if isSolidLike {
                wCtx.stroke(effectiveOuter, with: .color(col), style: StrokeStyle(lineWidth: w * 2, lineCap: .round, lineJoin: .round))
            } else if s.style == .double {
                let band = w / 3
                for inset in [band * 0.5, w - band * 0.5] {
                    if let bytes = borderShapeBytes {
                        if exactOffset, let bp = boxShapePath(bytes, in: rect, inset: inset) {
                            wCtx.stroke(bp, with: .color(col), style: StrokeStyle(lineWidth: band, lineJoin: .round))
                        } else if !exactOffset {
                            wCtx.stroke(effectiveOuter, with: .color(col), style: StrokeStyle(lineWidth: band * 2, lineJoin: .round))
                        }
                    } else {
                        let sr = rect.insetBy(dx: inset, dy: inset)
                        guard sr.width > 0, sr.height > 0 else { continue }
                        let cr = max(0, radius - inset)
                        wCtx.stroke(cr > 0 ? Path(roundedRect: sr, cornerRadius: cr, style: cornerStyle) : Path(sr),
                                    with: .color(col), lineWidth: band)
                    }
                }
            } else {
                let half = w * 0.5
                if let bytes = borderShapeBytes {
                    if exactOffset, let mid = boxShapePath(bytes, in: rect, inset: half) {
                        wCtx.stroke(mid, with: .color(col), style: strokeStyle(s.style, width: w, perimeter: pathPerimeter(mid), dash: rb.dash, lineJoin: .round))
                    } else {
                        wCtx.stroke(effectiveOuter, with: .color(col), style: strokeStyle(s.style, width: w * 2, dashWidth: w, perimeter: pathPerimeter(effectiveOuter), dash: rb.dash, lineJoin: .round))
                    }
                } else {
                    let sr = rect.insetBy(dx: half, dy: half)
                    if sr.width > 0, sr.height > 0 {
                        let cr = max(0, radius - half)
                        let mid = cr > 0 ? Path(roundedRect: sr, cornerRadius: cr, style: cornerStyle) : Path(sr)
                        let perim = NvResolvedBoxBorders.rrectPerimeter(width: Float(sr.width), height: Float(sr.height), radius: Float(cr), continuous: cornerStyle == .continuous)
                        wCtx.stroke(mid, with: .color(col), style: strokeStyle(s.style, width: w, perimeter: perim, dash: rb.dash, lineJoin: .round))
                    }
                }
            }
        }
    }

    /// Concave-safe CSS border-box inner border for `border_shape` nodes, handling uniform
    /// (`solid`, `double`, `dashed`, `dotted`) and per-side flat-clipped / curved borders.
    static func strokeBoxShapeBorders(
        _ bytes: UnsafeRawBufferPointer?,
        outerPath: Path,
        rb: NvResolvedBoxBorders,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        guard rb.hasVisibleBorder else { return }
        if !rb.isUniformBorder {
            drawPerSideBorders(rb, rect: rect, radius: 0, cornerStyle: .circular,
                               borderShapeBytes: bytes, outerPath: outerPath, into: &ctx)
            return
        }
        let fillStyle = FillStyle(eoFill: bytes.map { !NvBoxShape.isNonZeroFillRule($0) } ?? true)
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

    /// Paints resolved uniform or per-side borders (including flat-clipped, curved, dashed/dotted/double).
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
        drawPerSideBorders(rb, rect: rect, radius: radius, cornerStyle: cornerStyle,
                           borderShapeBytes: nil, outerPath: nil, into: &ctx)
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
