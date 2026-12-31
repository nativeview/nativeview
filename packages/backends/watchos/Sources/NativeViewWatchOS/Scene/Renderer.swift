import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

// MARK: - Zero-Copy Runtime Scene Renderer

public enum NvSceneRenderer {
    public static func color(_ c: NvColor?) -> Color? {
        c.map { Color(.sRGB, red: $0.red, green: $0.green, blue: $0.blue, opacity: $0.alpha) }
    }

    public static func wideColor(_ c: NvWideColor) -> Color? {
        guard c.isVisible else { return nil }
        switch c.space {
        case .srgb:
            return Color(.sRGB, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
        case .displayP3:
            return Color(.displayP3, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
        case .linearSrgb:
            return Color(.sRGBLinear, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
        case .rec2020, .linearDisplayP3:
            if let cg = NvTypographyEngine.cgColor(from: c) {
                return Color(cgColor: cg)
            }
            return Color(.displayP3, red: Double(c.r), green: Double(c.g), blue: Double(c.b), opacity: Double(c.a))
        }
    }

    public static func resolveBackgroundColor(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore? = nil) -> Color? {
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
            case let .wideSolid(wc): return wideColor(wc)
            case let .solid(rgba): return color(NvColor(rgba))
            case .linear, .radial, .conic: break
            }
        }
        return color(t.background(i))
    }

    /// Paints the published scene of `store` (backgrounds, borders, radii, opacity, visibility,
    /// `z_index` order, overflow / scroll clipping + offsets, registered paint & overlay component
    /// leaves, and inherited typography via `NvTypographyEngine`) directly from the borrowed tables.
    public static func draw(
        store: NvSceneStore, into context: inout GraphicsContext, skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [], skipNodeIds: Set<NodeId> = [], displayScale: CGFloat = 1, asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        let rootCtx = context
        _ = store.withTables { tables in
            if let root = tables.scene.index(of: .root) {
                drawNode(tables, root, store: store, inheritedVisible: true, skipOverlayIds: skipOverlayIds,
                         skipTextIds: skipTextIds, skipNodeIds: skipNodeIds, displayScale: scale,
                         asyncAllowed: asyncAllowed, rootContext: rootCtx, into: &context)
            }
        }
    }

    /// Paints node `i` and its paint-ordered descendants (shared by Pass 1 and top-layer Pass 2).
    static func drawNode(
        _ t: NvRuntimeTables,
        _ i: Int,
        store: NvSceneStore,
        inheritedVisible: Bool,
        skipOverlayIds: Set<NodeId>,
        skipTextIds: Set<NodeId>,
        skipNodeIds: Set<NodeId> = [],
        displayScale: CGFloat,
        asyncAllowed: Bool,
        parentMat3D: NvMat4 = .identity,
        parentHas3D: Bool = false,
        rootContext: GraphicsContext? = nil,
        accTransform: CGAffineTransform = .identity,
        stopBeforeId: NodeId? = nil,
        stopped: UnsafeMutablePointer<Bool>? = nil,
        backdropDepth: Int = 0,
        skipFilterSpreadShadows: Bool = false,
        captureSilhouette: Bool = false,
        into context: inout GraphicsContext
    ) {
        if stopped?.pointee == true { return }
        guard !t.isDisplayNone(i) else { return }
        let opacity = t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i), !skipNodeIds.contains(id) else { return }
        if let stopId = stopBeforeId, id == stopId {
            stopped?.pointee = true
            return
        }
        let visible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        var ctx = context
        if opacity < 1 && !captureSilhouette { ctx.opacity *= opacity }
        let sticky = captureSilhouette ? .zero : t.stickyOffset(i, store: store)
        let rect = t.rect(i)
        let transform = t.transform2D(i)
        let scopeHas3D = !captureSilhouette && (parentHas3D || transform.has3D)
        var localAccTransform = accTransform
        if sticky != .zero && !scopeHas3D {
            ctx.translateBy(x: sticky.x, y: sticky.y)
            localAccTransform = CGAffineTransform(translationX: sticky.x, y: sticky.y).concatenating(localAccTransform)
        }
        let stickyBaseMat3D = sticky != .zero && scopeHas3D
            ? parentMat3D * NvMat4.translation(Float(sticky.x), Float(sticky.y), 0)
            : parentMat3D
        var ownMat3D = stickyBaseMat3D
        var childMat3D = parentMat3D
        var ownBackfaceCulled = false
        var baseCtxForChildren = ctx

        if captureSilhouette {
            // Local untransformed silhouette: skip the node's own transform.
        } else if scopeHas3D {
            let ownLocal = transform.hasTransformOps
                ? transform.matrix3D(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height))
                : .identity
            ownMat3D = stickyBaseMat3D * ownLocal
            let isPreserve3D = transform.transformStyle == .preserve3d
            ownBackfaceCulled = transform.backfaceVisibility == .hidden
                && ownMat3D.isBackface(cx: Float(rect.midX), cy: Float(rect.midY))
            if ownBackfaceCulled && !isPreserve3D { return }
            if !ownMat3D.isInvertible2D && !isPreserve3D { return }
            var cm = isPreserve3D ? ownMat3D : ownMat3D.flattenZ()
            if let p = transform.childPerspectiveMatrix(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height)) {
                cm = cm * p
            }
            childMat3D = cm
            baseCtxForChildren = ctx
        } else if !transform.isIdentity {
            // Pure 2D fast path: concatenate directly onto the GraphicsContext CTM.
            let m = transform.matrix(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height))
            guard m.isInvertible else { return }
            let affine = CGAffineTransform(a: CGFloat(m.a), b: CGFloat(m.b), c: CGFloat(m.c), d: CGFloat(m.d), tx: CGFloat(m.tx), ty: CGFloat(m.ty))
            ctx.concatenate(affine)
            localAccTransform = affine.concatenating(localAccTransform)
            baseCtxForChildren = ctx
        }
        let ownVisible = visible && !ownBackfaceCulled
        let blendMode = t.mixBlendMode(i)
        let hasArea = rect.width > 0 && rect.height > 0
        let maskImage = hasArea ? NvBlendMask.resolveMaskImage(t, i, rect: rect, store: store) : nil
        let hasNonCutoutMask: Bool = if let mask = maskImage { !mask.isCutout } else { false }
        let needsIsolationLayer = blendMode != .normal || hasNonCutoutMask
        let paintBody: (inout GraphicsContext) -> Void = { bodyCtx in
            var ctx = bodyCtx
            var baseCtxForChildren = bodyCtx
            if scopeHas3D && ownMat3D != .identity {
                ctx.addFilter(.projectionTransform(projectionTransform(of: ownMat3D)))
            }
            let overlayEarly = t.registeredPaintComponent(at: i) == nil ? t.registeredOverlayComponent(at: i) : nil
            let overlayOwnsChromeEarly = visible && (overlayEarly?.component.paintsOwnChrome == true) && !t.hasVisualChildren(i)
            if !captureSilhouette && !overlayOwnsChromeEarly && !skipFilterSpreadShadows,
               NvShapePaint.hasFilterSpreadShadow(t, i, store: store),
               let silhouette = MainActor.assumeIsolated({
                rasterizeFilterSilhouette(
                  t, i, store: store, rect: rect, displayScale: displayScale,
                  skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds, skipNodeIds: skipNodeIds,
                  asyncAllowed: asyncAllowed
                )
               }) {
                NvShapePaint.drawFilterSpreadShadows(
                    silhouette: silhouette.image, in: silhouette.dest, t, i, store: store,
                    scale: silhouette.scale, into: &ctx
                )
            }
            if !captureSilhouette { NvShapePaint.addFilters(t, i, store: store, into: &ctx) }
            let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
            let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
            let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
            let rb = t.resolvedBoxBorders(i)
            let uniformBw = CGFloat(rb.uniformWidth())
            let borderShapeRes = hasArea ? t.borderShapeResourceId(i) : 0
            let resolvedBox: (outer: Path, inner: Path, fillStyle: FillStyle)? = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw -> (Path, Path, FillStyle)? in
                guard let outer = NvShapePaint.boxShapePath(raw, in: rect, inset: 0) else { return nil }
                return (outer, NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: uniformBw), FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(raw)))
            } ?? nil
            let boxShapeOuter = resolvedBox?.outer
            let boxShapeInner = resolvedBox?.inner
            let boxShapeFillStyle = resolvedBox?.fillStyle ?? FillStyle()
            var nodeClip: (path: Path, style: FillStyle)? = nil
            if hasArea {
                _ = NvShapePaint.withBoxShape(t.clipPathResourceId(i), t, store: store) { clipRaw in
                    let clipPath = NvShapePaint.boxShapePath(clipRaw, in: rect) ?? Path()
                    let clipStyle = FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(clipRaw))
                    nodeClip = (clipPath, clipStyle)
                    ctx.clip(to: clipPath, style: clipStyle)
                    if scopeHas3D {
                        baseCtxForChildren.clip(to: projectPath(clipPath, by: ownMat3D), style: clipStyle)
                    }
                }
                if case let .cutout(cutoutPaths, clipToBox) = maskImage {
                    if clipToBox {
                        let boxPath = Path(rect)
                        ctx.clip(to: boxPath)
                        if scopeHas3D {
                            baseCtxForChildren.clip(to: projectPath(boxPath, by: ownMat3D))
                        }
                    }
                    for cutoutPath in cutoutPaths {
                        ctx.clip(to: cutoutPath, style: FillStyle(eoFill: true), options: .inverse)
                        if scopeHas3D {
                            baseCtxForChildren.clip(
                                to: projectPath(cutoutPath, by: ownMat3D),
                                style: FillStyle(eoFill: true),
                                options: .inverse
                            )
                        }
                    }
                }
            }
            let component = t.registeredPaintComponent(at: i)
            let overlay = component == nil ? t.registeredOverlayComponent(at: i) : nil
            let overlayOwnsChildren = visible && skipOverlayIds.contains(id) && (overlay?.component.rendersChildrenInOverlay == true)
            let overlayOwnsChrome = visible && (overlay?.component.paintsOwnChrome == true) && !t.hasVisualChildren(i)

        if ownVisible && hasArea {
            if !captureSilhouette && backdropDepth < 4,
               let rootIdx = t.scene.index(of: .root),
               NvShapePaint.hasBackdropFilter(t, i, store: store)
            {
                let clipPath = boxShapeOuter ?? shape
                let bdClipStyle = boxShapeOuter != nil ? boxShapeFillStyle : FillStyle()
                var bdHost = rootContext ?? ctx
                bdHost.opacity = ctx.opacity
                if rootContext != nil {
                    if let nc = nodeClip {
                        bdHost.clip(to: scopeHas3D ? projectPath(nc.path, by: ownMat3D) : nc.path.applying(localAccTransform), style: nc.style)
                    }
                    bdHost.clip(to: scopeHas3D ? projectPath(clipPath, by: ownMat3D) : clipPath.applying(localAccTransform), style: bdClipStyle)
                } else {
                    bdHost.clip(to: clipPath, style: bdClipStyle)
                }
                NvShapePaint.addBackdropFilters(t, i, store: store, into: &bdHost)
                bdHost.drawLayer { layer in
                    let layerRoot = layer
                    var didStop = false
                    drawNode(
                        t, rootIdx, store: store, inheritedVisible: true,
                        skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                        skipNodeIds: skipNodeIds, displayScale: displayScale,
                        asyncAllowed: asyncAllowed, rootContext: layerRoot,
                        stopBeforeId: id, stopped: &didStop, backdropDepth: backdropDepth + 1,
                        skipFilterSpreadShadows: skipFilterSpreadShadows,
                        into: &layer
                    )
                }
            }
            let shadows = !overlayOwnsChrome ? NvShapePaint.resolveBoxShadows(t, i, store: store) : []
            if let outerPath = boxShapeOuter, !overlayOwnsChrome {
                _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                    NvShapePaint.drawOuterShadows(shadows, bytes: raw, outerPath: outerPath, in: rect, into: &ctx)
                    if let bg = NvShapePaint.resolveBackgroundShading(t, i, in: rect, store: store) {
                        ctx.fill(outerPath, with: bg, style: FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(raw)))
                    }
                    NvShapePaint.drawInsetShadows(shadows, bytes: raw, innerPath: boxShapeInner ?? outerPath, borderWidth: uniformBw, in: rect, into: &ctx)
                }
            } else if !overlayOwnsChrome {
                if !shadows.isEmpty {
                    NvShapePaint.drawRRectOuterShadows(shadows, in: rect, radius: radius, cornerStyle: cornerStyle, outerPath: shape, into: &ctx)
                }
                if let bg = NvShapePaint.resolveBackgroundShading(t, i, in: rect, store: store) {
                    ctx.fill(shape, with: bg)
                }
                if !shadows.isEmpty {
                    NvShapePaint.drawRRectInsetShadows(shadows, in: rect, radius: radius, cornerStyle: cornerStyle, borderWidth: uniformBw, into: &ctx)
                }
            }
            if !overlayOwnsChrome && rb.hasVisibleStripe {
                if let outerPath = boxShapeOuter {
                    _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                        NvShapePaint.drawEdgeStripe(rb, rect: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: raw, outerPath: outerPath, into: &ctx)
                    }
                } else {
                    NvShapePaint.drawEdgeStripe(rb, rect: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: nil, outerPath: nil, into: &ctx)
                }
            }
            if let comp = component {
                if comp.component.phase == .beforeBorders {
                    comp.component.paint(NvSwiftUIPaintContext(
                        tables: t, table: comp.table, rowIndex: comp.row, nodeIndex: i, nodeId: id, rect: rect,
                        cornerRadius: radius, store: store, phase: .beforeBorders, displayScale: displayScale, asyncAllowed: asyncAllowed
                    ), into: &ctx)
                }
            } else {
                if let overlay, !skipOverlayIds.contains(id) {
                    overlay.component.paintFallback(NvSwiftUIPaintContext(
                        tables: t, table: overlay.table, rowIndex: overlay.row, nodeIndex: i, nodeId: id, rect: rect,
                        cornerRadius: radius, store: store, phase: .beforeBorders, displayScale: displayScale, asyncAllowed: asyncAllowed
                    ), into: &ctx)
                }
                if !overlayOwnsChrome && !overlayOwnsChildren {
                    if let span = t.scene.paragraphSpan(forNode: i) {
                        if !skipTextIds.contains(id) {
                            let style = t.textStyle(i)
                            let settings = resolveFontSettings(style, scene: t.scene, store: store)
                            drawParagraph(t.scene, span: span, style: style, settings: settings, store: store, in: rect, into: &ctx)
                        }
                    } else if let text = t.text(i), !text.isEmpty {
                        if !skipTextIds.contains(id) {
                            let style = t.textStyle(i)
                            let settings = resolveFontSettings(style, scene: t.scene, store: store)
                            drawText(style.applyTextTransform(text), style: style, settings: settings, in: rect, into: &ctx)
                        }
                    }
                }
            }
            if !overlayOwnsChildren && !overlayOwnsChrome {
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

        let children = overlayOwnsChildren ? [] : t.paintOrderedChildren(i)
        if !children.isEmpty {
            let isScroll = t.isScroll(i)
            let scrollOffset = isScroll ? store.scrollOffset(for: id) : .zero
            let fadeLen = isScroll && hasArea ? Float(t.scrollFadingEdgeLength(i)) : 0
            var fadeX: NvFadingEdgeStops? = nil
            var fadeY: NvFadingEdgeStops? = nil
            if fadeLen > 0 {
                let content = t.scrollContentSize(i)
                let axes = t.scrollAxes(i)
                let stops = NvScrollFadingStops.resolve(
                    scrollX: Float(scrollOffset.x), scrollY: Float(scrollOffset.y),
                    contentW: Float(content.width), contentH: Float(content.height),
                    viewportW: Float(rect.width), viewportH: Float(rect.height),
                    fadingEdgeLength: fadeLen,
                    allowX: axes == .horizontal || axes == .both,
                    allowY: axes == .vertical || axes == .both,
                    isRtl: t.effectiveIsRtl(i)
                )
                fadeX = stops.x
                fadeY = stops.y
            }
            let paintChildren = { (target: inout GraphicsContext) in
                let nextMat3D = (scopeHas3D && scrollOffset != .zero)
                    ? childMat3D * .translation(Float(-scrollOffset.x), Float(-scrollOffset.y))
                    : childMat3D
                var childAcc = localAccTransform
                if !scopeHas3D && scrollOffset != .zero {
                    target.translateBy(x: -scrollOffset.x, y: -scrollOffset.y)
                    childAcc = CGAffineTransform(translationX: -scrollOffset.x, y: -scrollOffset.y).concatenating(childAcc)
                }
                for c in children {
                    if stopped?.pointee == true { break }
                    drawNode(t, c, store: store, inheritedVisible: visible, skipOverlayIds: skipOverlayIds,
                             skipTextIds: skipTextIds, skipNodeIds: skipNodeIds, displayScale: displayScale,
                             asyncAllowed: asyncAllowed, parentMat3D: nextMat3D, parentHas3D: scopeHas3D,
                             rootContext: rootContext, accTransform: childAcc,
                             stopBeforeId: stopBeforeId, stopped: stopped, backdropDepth: backdropDepth,
                             skipFilterSpreadShadows: skipFilterSpreadShadows,
                             into: &target)
                }
            }
            var childCtx = scopeHas3D ? baseCtxForChildren : ctx
            if t.clipsChildren(i) && hasArea && !scopeHas3D {
                childCtx.clip(to: boxShapeInner ?? shape, style: boxShapeInner != nil ? boxShapeFillStyle : FillStyle())
            }
            if fadeX != nil || fadeY != nil {
                childCtx.drawLayer { layer in
                    var inner = layer
                    paintChildren(&inner)
                    layer.blendMode = .destinationIn
                    if let fy = fadeY { fillFadingGradient(fy, horizontal: false, rect: rect, into: &layer) }
                    if let fx = fadeX { fillFadingGradient(fx, horizontal: true, rect: rect, into: &layer) }
                }
            } else {
                paintChildren(&childCtx)
            }
        }

        if ownVisible && hasArea, let comp = component, comp.component.phase == .foreground {
            comp.component.paint(NvSwiftUIPaintContext(
                tables: t, table: comp.table, rowIndex: comp.row, nodeIndex: i, nodeId: id, rect: rect,
                cornerRadius: radius, store: store, phase: .foreground, displayScale: displayScale, asyncAllowed: asyncAllowed
            ), into: &ctx)
        }

        // Paint decoupled focus ring then CSS outline after children (and outside child clip) so
        // inset rings/outlines remain visible above opaque child cells and outward rings/outlines
        // are never clipped by `clipsChildren` and never collide with each other.
        if ownVisible && hasArea {
            if let ring = rb.ring, ring.isVisible {
                if boxShapeOuter != nil {
                    _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                        NvShapePaint.drawFocusRing(ring, in: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: raw, into: &ctx)
                    }
                } else {
                    NvShapePaint.drawFocusRing(ring, in: rect, radius: radius, cornerStyle: cornerStyle, borderShapeBytes: nil, into: &ctx)
                }
            }
            let ow = t.outlineWidth(i)
            let os = t.outlineStyle(i)
            if os != .none_, ow.isFinite && ow > 0, let oc = color(t.outlineColor(i)),
               rect.origin.x.isFinite && rect.origin.y.isFinite && rect.width.isFinite && rect.height.isFinite
            {
                let rawOff = t.outlineOffset(i), off = rawOff.isFinite ? rawOff : 0
                if boxShapeOuter != nil {
                    _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                        NvShapePaint.drawOutline(bytes: raw, in: rect, width: ow, offset: off, color: oc, style: os, into: &ctx)
                    }
                } else if os == .double && ow >= CGFloat(NvResolvedBoxBorders.doubleBorderMinWidth) {
                    let band = ow / 3
                    for subOff in [off, off + ow - band] {
                        let mid = subOff + band * 0.5
                        let sw = rect.width + 2 * mid, sh = rect.height + 2 * mid
                        guard sw > 0, sh > 0 else { continue }
                        let oRect = CGRect(x: rect.minX - mid, y: rect.minY - mid, width: sw, height: sh)
                        let oRadius = radius > 0 ? min(max(0, radius + mid), min(sw, sh) * 0.5) : 0
                        ctx.stroke(oRadius > 0 ? Path(roundedRect: oRect, cornerRadius: oRadius, style: cornerStyle) : Path(oRect), with: .color(oc), lineWidth: band)
                    }
                } else {
                    let outset = off + ow, mid = off + ow / 2
                    let ox = rect.origin.x - mid, oy = rect.origin.y - mid, sw = rect.width + 2 * mid, sh = rect.height + 2 * mid
                    if outset.isFinite && (rect.origin.x - outset).isFinite && (rect.origin.y - outset).isFinite
                        && (rect.width + 2 * outset).isFinite && (rect.height + 2 * outset).isFinite
                        && mid.isFinite && ox.isFinite && oy.isFinite && sw.isFinite && sh.isFinite && sw > 0 && sh > 0
                    {
                        let oRect = CGRect(x: ox, y: oy, width: sw, height: sh)
                        let oRadius = radius > 0 ? min(max(0, radius + mid), min(sw, sh) / 2) : 0
                        if oRadius.isFinite {
                            let perim = NvResolvedBoxBorders.rrectPerimeter(
                                width: Float(sw), height: Float(sh),
                                radius: Float(oRadius), continuous: cornerStyle == .continuous
                            )
                            ctx.stroke(
                                oRadius > 0 ? Path(roundedRect: oRect, cornerRadius: oRadius, style: cornerStyle) : Path(oRect),
                                with: .color(oc),
                                style: NvShapePaint.strokeStyle(os, width: ow, perimeter: perim)
                            )
                        }
                    }
                }
            }
        }
        } // end paintBody
        if needsIsolationLayer {
            var isoCtx = baseCtxForChildren
            if blendMode != .normal { isoCtx.blendMode = NvBlendMask.graphicsBlendMode(blendMode) }
            isoCtx.drawLayer { layer in
                var inner = layer
                inner.blendMode = .normal
                paintBody(&inner)
                if let mask = maskImage, !mask.isCutout {
                    var maskCtx = layer
                    if scopeHas3D && ownMat3D != .identity {
                        maskCtx.addFilter(.projectionTransform(projectionTransform(of: ownMat3D)))
                    }
                    NvBlendMask.drawMask(mask, in: rect, into: &maskCtx)
                }
            }
        } else {
            paintBody(&baseCtxForChildren)
        }
    }
}
