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

    /// `Visual.filter` as `GraphicsContext` filters: `.blur(radius:)` (the deviation),
    /// `.colorMatrix` (the Rust-computed 4x5 matrix) and `.shadow`. The context applies them to
    /// each later drawing operation of the node and its subtree.
    static func addFilters(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore, into ctx: inout GraphicsContext) {
        let resId = t.filterResourceId(i)
        guard resId != 0 else { return }
        _ = store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw in
            guard let list = NvFilterListView.decode(raw) else { return }
            for i in 0..<Int(list.stageCount) {
                let f = { list.stageF(i, $0) }
                switch list.stage(i).kind {
                case nvFilterStageBlur:
                    ctx.addFilter(.blur(radius: CGFloat(f(0))))
                case nvFilterStageMatrix:
                    var m = ColorMatrix()
                    (m.r1, m.r2, m.r3, m.r4, m.r5) = (f(0), f(1), f(2), f(3), f(4))
                    (m.g1, m.g2, m.g3, m.g4, m.g5) = (f(5), f(6), f(7), f(8), f(9))
                    (m.b1, m.b2, m.b3, m.b4, m.b5) = (f(10), f(11), f(12), f(13), f(14))
                    (m.a1, m.a2, m.a3, m.a4, m.a5) = (f(15), f(16), f(17), f(18), f(19))
                    ctx.addFilter(.colorMatrix(m))
                case nvFilterStageDropShadow:
                    let c = list.stage(i).color
                    let color = Color(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: Double(c.a) / 255)
                    ctx.addFilter(.shadow(color: color, radius: CGFloat(f(2)), x: CGFloat(f(0)), y: CGFloat(f(1))))
                default:
                    // GraphicsContext has no morphology or directional blur filter.
                    continue
                }
            }
        }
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

    /// Paints CSS outer drop shadows for a `border_shape` node, excluding the border-box interior.
    static func drawOuterShadows(
        _ shadows: [NvBoxShadow],
        bytes: UnsafeRawBufferPointer,
        outerPath: Path,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        guard !shadows.isEmpty else { return }
        for s in shadows.reversed() where !s.inset {
            guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let shadowPath: Path
            if s.spreadRadius != 0 {
                guard let expanded = boxShapePath(bytes, in: rect, inset: -CGFloat(s.spreadRadius)) else { continue }
                shadowPath = expanded
            } else {
                shadowPath = outerPath
            }
            let sigma = CGFloat(s.blurRadius) * CGFloat(NvBoxShadowsView.sigmaPerBlur)
            let dx = CGFloat(s.offsetX), dy = CGFloat(s.offsetY)
            ctx.drawLayer { layer in
                var cast = layer
                if sigma > 0 { cast.addFilter(.blur(radius: sigma)) }
                if dx != 0 || dy != 0 { cast.translateBy(x: dx, y: dy) }
                cast.fill(shadowPath, with: .color(col))
                layer.blendMode = .destinationOut
                layer.fill(outerPath, with: .color(.black))
            }
        }
    }

    /// Paints CSS inset shadows clipped to `innerPath` (`inset = borderWidth`).
    static func drawInsetShadows(
        _ shadows: [NvBoxShadow],
        bytes: UnsafeRawBufferPointer,
        innerPath: Path,
        borderWidth: CGFloat,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        guard !shadows.isEmpty, !innerPath.isEmpty else { return }
        for s in shadows.reversed() where s.inset {
            guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let sigma = CGFloat(s.blurRadius) * CGFloat(NvBoxShadowsView.sigmaPerBlur)
            let dx = CGFloat(s.offsetX), dy = CGFloat(s.offsetY)
            let holeInset = borderWidth + CGFloat(s.spreadRadius)
            let holePath = boxShapePath(bytes, in: rect, inset: holeInset)
            var clipped = ctx
            clipped.clip(to: innerPath)
            guard let hole = holePath else {
                clipped.fill(innerPath, with: .color(col))
                continue
            }
            let pad = abs(dx) + abs(dy) + CGFloat(s.blurRadius) * 2 + abs(CGFloat(s.spreadRadius)) + 32
            let outerBounds = rect.insetBy(dx: -pad, dy: -pad)
            var inv = Path(outerBounds)
            if dx != 0 || dy != 0 {
                inv.addPath(hole, transform: CGAffineTransform(translationX: dx, y: dy))
            } else {
                inv.addPath(hole)
            }
            clipped.drawLayer { layer in
                if sigma > 0 { layer.addFilter(.blur(radius: sigma)) }
                layer.fill(inv, with: .color(col), style: FillStyle(eoFill: true))
            }
        }
    }

    /// Builds a `StrokeStyle` honoring `NvBorderStyle` (`solid`, `dashed`, `dotted`), computing
    /// dash intervals from logical border width `dashWidth` (which differs from `lineWidth` on
    /// `2 * w` clipped strokes).
    static func strokeStyle(
        _ style: NvBorderStyle,
        width: CGFloat,
        dashWidth: CGFloat? = nil,
        lineJoin: CGLineJoin = .miter
    ) -> StrokeStyle {
        if let pat = NvResolvedBoxBorders.dashPattern(style: style, strokeWidth: Float(dashWidth ?? width)) {
            return StrokeStyle(
                lineWidth: width,
                lineCap: style == .dotted ? .round : .butt,
                lineJoin: lineJoin,
                dash: [CGFloat(pat.0), CGFloat(pat.1)]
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
                ctx.stroke(p, with: .color(col), style: strokeStyle(s.style, width: w))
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
        if !rb.isUniformBorder {
            var clipped = ctx
            clipped.clip(to: outerPath)
            drawPerSideEdges(rb, rect: rect, into: &clipped)
            return
        }
        let s = rb.top
        let width = CGFloat(s.width)
        guard width > 0, s.style != .none_, let color = NvSceneRenderer.color(NvColor(s.color)) else { return }
        func strokeSolidBand(_ p: Path, _ bw: CGFloat) {
            var borderCtx = ctx
            borderCtx.clip(to: p)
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
                ctx.stroke(midPath, with: .color(color), style: strokeStyle(s.style, width: width, lineJoin: .round))
                return
            }
            var borderCtx = ctx
            borderCtx.clip(to: outerPath)
            borderCtx.stroke(outerPath, with: .color(color), style: strokeStyle(s.style, width: width * 2, dashWidth: width, lineJoin: .round))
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
            let p = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset), style: cornerStyle) : Path(sr)
            ctx.stroke(p, with: .color(col), style: strokeStyle(s.style, width: bw))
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
                ctx.stroke(midPath, with: .color(color), style: strokeStyle(style, width: width, lineJoin: .round))
                return
            }
        }
        let outerInset = -(off + width)
        guard outerInset.isFinite,
              let outlineOuter = boxShapePath(bytes, in: rect, inset: outerInset)
        else { return }
        var outlineCtx = ctx
        outlineCtx.clip(to: outlineOuter)
        outlineCtx.stroke(outlineOuter, with: .color(color), style: strokeStyle(style, width: width * 2, dashWidth: width, lineJoin: .round))
    }
}
