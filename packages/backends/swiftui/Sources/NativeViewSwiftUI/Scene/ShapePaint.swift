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
            NvBoxShadowsView.decode($0)
        } ?? nil) ?? []
    }

    /// `Visual.filter` as `GraphicsContext` filters: `.blur(radius:)` (the deviation),
    /// `.colorMatrix` (the Rust-computed 4x5 matrix) and `.shadow`. The context applies them to
    /// each later drawing operation of the node and its subtree.
    static func addFilters(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore, into ctx: inout GraphicsContext) {
        let resId = t.filterResourceId(i)
        guard resId != 0,
              let stages = (store.withFlatResource(resId, kind: NvFilterStagesView.resourceKind, in: t.scene) {
                  NvFilterStagesView.decode($0)
              } ?? nil)
        else { return }
        for s in stages {
            switch s.kind {
            case nvFilterStageBlur:
                ctx.addFilter(.blur(radius: CGFloat(s.f[0])))
            case nvFilterStageMatrix:
                var m = ColorMatrix()
                (m.r1, m.r2, m.r3, m.r4, m.r5) = (s.f[0], s.f[1], s.f[2], s.f[3], s.f[4])
                (m.g1, m.g2, m.g3, m.g4, m.g5) = (s.f[5], s.f[6], s.f[7], s.f[8], s.f[9])
                (m.b1, m.b2, m.b3, m.b4, m.b5) = (s.f[10], s.f[11], s.f[12], s.f[13], s.f[14])
                (m.a1, m.a2, m.a3, m.a4, m.a5) = (s.f[15], s.f[16], s.f[17], s.f[18], s.f[19])
                ctx.addFilter(.colorMatrix(m))
            case nvFilterStageDropShadow:
                let c = s.color
                let color = Color(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: Double(c.a) / 255)
                ctx.addFilter(.shadow(color: color, radius: CGFloat(s.f[2]), x: CGFloat(s.f[0]), y: CGFloat(s.f[1])))
            default:
                // GraphicsContext has no morphology or directional blur filter.
                continue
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

    /// Concave-safe CSS border-box inner border: clips a nested `GraphicsContext` to `outerPath`
    /// and strokes `outerPath` at `lineWidth = 2 * width` with `.round` joins.
    static func strokeConcaveSafeBorder(
        _ outerPath: Path,
        color: Color,
        width: CGFloat,
        into ctx: inout GraphicsContext
    ) {
        guard width > 0 else { return }
        var borderCtx = ctx
        borderCtx.clip(to: outerPath)
        borderCtx.stroke(outerPath, with: .color(color), style: StrokeStyle(lineWidth: width * 2, lineJoin: .round))
    }

    /// Focus `outline` around `border_shape`: clips a nested `GraphicsContext` to the outer offset
    /// contour (`inset = -(offset + width)`) and strokes at `2 * width` with `.round` joins.
    static func drawOutline(
        bytes: UnsafeRawBufferPointer,
        in rect: CGRect,
        width: CGFloat,
        offset: CGFloat,
        color: Color,
        into ctx: inout GraphicsContext
    ) {
        guard width.isFinite, width > 0 else { return }
        let off = offset.isFinite ? offset : 0
        let outerInset = -(off + width)
        guard outerInset.isFinite,
              let outlineOuter = boxShapePath(bytes, in: rect, inset: outerInset)
        else { return }
        var outlineCtx = ctx
        outlineCtx.clip(to: outlineOuter)
        outlineCtx.stroke(outlineOuter, with: .color(color), style: StrokeStyle(lineWidth: width * 2, lineJoin: .round))
    }
}
