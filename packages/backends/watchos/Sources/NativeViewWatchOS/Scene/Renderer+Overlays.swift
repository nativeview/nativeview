import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Overlay children, fading-edge gradient, 3D path projection, and silhouette rasterization
/// helpers for [`NvSceneRenderer`].
extension NvSceneRenderer {
    /// Paints the children and border of a mounted backdrop overlay (`rendersChildrenInOverlay == true`)
    /// in the node's local border-box coordinates so children render sharp above native blur views.
    public static func drawOverlayChildren(
        of nodeId: NodeId, store: NvSceneStore, displayScale: CGFloat = 1, asyncAllowed: Bool = false,
        into context: inout GraphicsContext
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        let layered = store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: NvSelectableTextSupport.usesNativeOverlays)
        let skip = layered.backgroundSkip.union(layered.topLayerSkip)
        let (skipOverlays, skipTexts) = (skip.overlays, skip.texts)
        _ = store.withTables { t in
            guard let i = t.scene.index(of: nodeId), !t.isDisplayNone(i), t.opacity(i) > 0 else { return }
            let rect = t.rect(i), hasArea = rect.width > 0 && rect.height > 0
            let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
            let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
            let rb = t.resolvedBoxBorders(i)
            let bw = CGFloat(rb.uniformWidth())
            let borderShapeRes = hasArea ? t.borderShapeResourceId(i) : 0
            let resolvedBox: (outer: Path, inner: Path, fillStyle: FillStyle)? = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw -> (Path, Path, FillStyle)? in
                guard let outer = NvShapePaint.boxShapePath(raw, in: rect, inset: 0) else { return nil }
                return (outer, NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: bw), FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(raw)))
            } ?? nil
            let boxShapeOuter = resolvedBox?.outer
            let boxShapeInner = resolvedBox?.inner
            let boxShapeFillStyle = resolvedBox?.fillStyle ?? FillStyle()
            let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
            var ctx = context; ctx.translateBy(x: -rect.origin.x, y: -rect.origin.y)
            if hasArea {
                _ = NvShapePaint.withBoxShape(t.clipPathResourceId(i), t, store: store) { clipRaw in
                    let clipPath = NvShapePaint.boxShapePath(clipRaw, in: rect) ?? Path()
                    ctx.clip(to: clipPath, style: FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(clipRaw)))
                }
                if rb.hasVisibleStripe {
                    if let outerPath = boxShapeOuter {
                        _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                            NvShapePaint.drawEdgeStripe(rb, rect: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: raw, outerPath: outerPath, into: &ctx)
                        }
                    } else {
                        NvShapePaint.drawEdgeStripe(rb, rect: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: nil, outerPath: nil, into: &ctx)
                    }
                }
            }
            let children = t.paintOrderedChildren(i)
            if !children.isEmpty {
                var childCtx = ctx
                if t.clipsChildren(i) && hasArea {
                    childCtx.clip(to: boxShapeInner ?? shape, style: boxShapeInner != nil ? boxShapeFillStyle : FillStyle())
                }
                if t.isScroll(i) { let o = store.scrollOffset(for: nodeId); if o != .zero { childCtx.translateBy(x: -o.x, y: -o.y) } }
                for c in children {
                    drawNode(t, c, store: store, inheritedVisible: true, skipOverlayIds: skipOverlays,
                             skipTextIds: skipTexts, displayScale: scale, asyncAllowed: asyncAllowed, into: &childCtx)
                }
            }
            if hasArea {
                if let outerPath = boxShapeOuter {
                    if rb.hasVisibleBorder {
                        _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                            NvShapePaint.strokeBoxShapeBorders(raw, outerPath: outerPath, rb: rb, in: rect, into: &ctx)
                        }
                    }
                } else {
                    NvShapePaint.strokeResolvedBorders(rb, rect: rect, radius: radius, cornerStyle: cornerStyle, into: &ctx)
                }
            }
        }
    }

    static func fillFadingGradient(_ s: NvFadingEdgeStops, horizontal: Bool, rect: CGRect, into ctx: inout GraphicsContext) {
        let stops: [Gradient.Stop] = [
            .init(color: Color.black.opacity(Double(s.a0)), location: CGFloat(s.p0)),
            .init(color: Color.black.opacity(Double(s.a1)), location: CGFloat(s.p1)),
            .init(color: Color.black.opacity(Double(s.a2)), location: CGFloat(s.p2)),
            .init(color: Color.black.opacity(Double(s.a3)), location: CGFloat(s.p3)),
        ]
        let start = CGPoint(x: rect.minX, y: rect.minY)
        let end = horizontal ? CGPoint(x: rect.maxX, y: rect.minY) : CGPoint(x: rect.minX, y: rect.maxY)
        ctx.fill(Path(rect), with: .linearGradient(Gradient(stops: stops), startPoint: start, endPoint: end))
    }

    /// The x, y and w rows and columns of `mat`: a canvas is flat, so z drops out. Built field by field
    /// because watchOS has no `CATransform3D`.
    static func projectionTransform(of mat: NvMat4) -> ProjectionTransform {
        var p = ProjectionTransform()
        p.m11 = CGFloat(mat.m.0);  p.m12 = CGFloat(mat.m.1);  p.m13 = CGFloat(mat.m.3)
        p.m21 = CGFloat(mat.m.4);  p.m22 = CGFloat(mat.m.5);  p.m23 = CGFloat(mat.m.7)
        p.m31 = CGFloat(mat.m.12); p.m32 = CGFloat(mat.m.13); p.m33 = CGFloat(mat.m.15)
        return p
    }

    /// Projects a 2D clip/cutout path through `mat` so 3D-transformed descendants share the same clip.
    static func projectPath(_ path: Path, by mat: NvMat4) -> Path {
        if mat == .identity { return path }
        if abs(mat.m.3) < 1e-8 && abs(mat.m.7) < 1e-8 {
            guard mat.m.15.isFinite && abs(mat.m.15) > 1e-8 else { return path }
            let invW = CGFloat(1 / mat.m.15)
            return path.applying(CGAffineTransform(
                a: CGFloat(mat.m.0) * invW, b: CGFloat(mat.m.1) * invW,
                c: CGFloat(mat.m.4) * invW, d: CGFloat(mat.m.5) * invW,
                tx: CGFloat(mat.m.12) * invW, ty: CGFloat(mat.m.13) * invW
            ))
        }
        @inline(__always)
        func project(_ pt: CGPoint) -> CGPoint {
            let x = Float(pt.x), y = Float(pt.y)
            let w = mat.m.3 * x + mat.m.7 * y + mat.m.15
            guard w.isFinite && abs(w) > 1e-6 else { return pt }
            let px = (mat.m.0 * x + mat.m.4 * y + mat.m.12) / w
            let py = (mat.m.1 * x + mat.m.5 * y + mat.m.13) / w
            return (px.isFinite && py.isFinite) ? CGPoint(x: CGFloat(px), y: CGFloat(py)) : pt
        }
        var out = Path()
        path.cgPath.applyWithBlock { ptr in
            let el = ptr.pointee
            let pts = el.points
            switch el.type {
            case .moveToPoint:
                out.move(to: project(pts[0]))
            case .addLineToPoint:
                out.addLine(to: project(pts[0]))
            case .addQuadCurveToPoint:
                out.addQuadCurve(to: project(pts[1]), control: project(pts[0]))
            case .addCurveToPoint:
                out.addCurve(to: project(pts[2]), control1: project(pts[0]), control2: project(pts[1]))
            case .closeSubpath:
                out.closeSubpath()
            @unknown default:
                break
            }
        }
        return out
    }

    /// Rasterizes node `i` and its subtree (without spread shadows) into a padded CGImage.
    @MainActor
    static func rasterizeFilterSilhouette(
        _ t: NvRuntimeTables, _ i: Int, store: NvSceneStore, rect: CGRect, displayScale: CGFloat,
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, skipNodeIds: Set<NodeId>, asyncAllowed: Bool
    ) -> (image: CGImage, dest: CGRect, scale: CGFloat)? {
        let outset = max(NvShapePaint.filterSpreadOutset(t, i, store: store), 1)
        let dest = rect.insetBy(dx: -outset, dy: -outset)
        guard dest.width > 0, dest.height > 0, dest.width.isFinite, dest.height.isFinite else { return nil }
        let capped = min(displayScale, min(4096 / dest.width, 4096 / dest.height))
        guard capped >= 0.25 else { return nil }
        let effectiveScale = capped
        let view = Canvas { ctx, _ in
            var local = ctx
            local.translateBy(x: -dest.minX, y: -dest.minY)
            drawNode(t, i, store: store, inheritedVisible: true, skipOverlayIds: skipOverlayIds,
                     skipTextIds: skipTextIds, skipNodeIds: skipNodeIds, displayScale: effectiveScale,
                     asyncAllowed: asyncAllowed, skipFilterSpreadShadows: true, captureSilhouette: true, into: &local)
        }.frame(width: dest.width, height: dest.height)
        let renderer = ImageRenderer(content: view)
        renderer.scale = effectiveScale
        guard let image = renderer.cgImage else { return nil }
        return (image, dest, effectiveScale)
    }
}
