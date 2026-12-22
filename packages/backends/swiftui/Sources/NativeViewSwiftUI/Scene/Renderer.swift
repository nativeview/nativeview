import CNvAbi
import Foundation
import NativeViewHost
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

    /// Decodes an `nv.res.text` resource (`""` when unset, unavailable, or malformed).
    private static func resolveTextRes(
        _ resourceId: UInt32, scene: NvScene, store: NvSceneStore
    ) -> String {
        guard resourceId != 0 else { return "" }
        return (store.withFlatResource(resourceId, kind: NvTextRes.kind, in: scene) {
            NvTextRes.decode($0)
        } ?? nil) ?? ""
    }

    /// Decodes the `nv.res.font_variations` (`features == false`) or `nv.res.font_features`
    /// resource `resourceId` (`[]` when none or malformed).
    private static func resolveFontSettings(
        _ resourceId: UInt32, features: Bool, scene: NvScene, store: NvSceneStore
    ) -> [NvOpenTypeSetting] {
        let kind = features ? NvFontSettingsView.featuresKind : NvFontSettingsView.variationsKind
        guard resourceId != 0 else { return [] }
        return (store.withFlatResource(resourceId, kind: kind, in: scene) {
            NvFontSettingsView.decodeSettings($0, features: features)
        } ?? nil) ?? []
    }

    /// `style`'s decoded `(variations, features)`.
    private static func resolveFontSettings(
        _ style: NvTextStyle, scene: NvScene, store: NvSceneStore
    ) -> (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]) {
        (resolveFontSettings(style.fontVariations, features: false, scene: scene, store: store),
         resolveFontSettings(style.fontFeatures, features: true, scene: scene, store: store))
    }

    /// Paints the published scene of `store` (backgrounds, borders, radii, opacity, visibility,
    /// `z_index` order, overflow / scroll clipping + offsets, registered paint & overlay component
    /// leaves, and inherited typography via `NvTypographyEngine`) directly from the borrowed tables.
    public static func draw(
        store: NvSceneStore, into context: inout GraphicsContext, skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [], skipNodeIds: Set<NodeId> = [], displayScale: CGFloat = 1, asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            if let root = tables.scene.index(of: .root) {
                drawNode(tables, root, store: store, inheritedVisible: true, skipOverlayIds: skipOverlayIds,
                         skipTextIds: skipTextIds, skipNodeIds: skipNodeIds, displayScale: scale, asyncAllowed: asyncAllowed, into: &context)
            }
        }
    }

    /// Paints the children and border of a mounted backdrop overlay (`rendersChildrenInOverlay == true`)
    /// in the node's local border-box coordinates so children render sharp above native blur views.
    public static func drawOverlayChildren(
        of nodeId: NodeId, store: NvSceneStore, displayScale: CGFloat = 1, asyncAllowed: Bool = false,
        into context: inout GraphicsContext
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        let layered = store.layeredSceneOverlays(includeOverlays: true, includeSelectableText: NvSelectableTextSupport.usesNativeOverlays)
        let skip = layered.nativePopovers.reduce(layered.backgroundSkip.union(layered.topLayerSkip)) { $0.union($1.skip) }
        let (skipOverlays, skipTexts) = (skip.overlays, skip.texts)
        _ = store.withTables { t in
            guard let i = t.scene.index(of: nodeId), !t.isDisplayNone(i), t.opacity(i) > 0 else { return }
            let rect = t.rect(i), hasArea = rect.width > 0 && rect.height > 0
            let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
            let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
            let bw = t.borderWidth(i)
            let borderShapeRes = hasArea ? t.borderShapeResourceId(i) : 0
            let resolvedBox: (outer: Path, inner: Path)? = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw -> (Path, Path)? in
                guard let outer = NvShapePaint.boxShapePath(raw, in: rect, inset: 0) else { return nil }
                return (outer, NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: bw))
            } ?? nil
            let boxShapeOuter = resolvedBox?.outer
            let boxShapeInner = resolvedBox?.inner
            let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
            var ctx = context; ctx.translateBy(x: -rect.origin.x, y: -rect.origin.y)
            let children = t.paintOrderedChildren(i)
            if !children.isEmpty {
                var childCtx = ctx
                if t.clipsChildren(i) && hasArea { childCtx.clip(to: boxShapeInner ?? shape) }
                if t.isScroll(i) { let o = store.scrollOffset(for: nodeId); if o != .zero { childCtx.translateBy(x: -o.x, y: -o.y) } }
                for c in children {
                    drawNode(t, c, store: store, inheritedVisible: true, skipOverlayIds: skipOverlays,
                             skipTextIds: skipTexts, displayScale: scale, asyncAllowed: asyncAllowed, into: &childCtx)
                }
            }
            if hasArea {
                if let outerPath = boxShapeOuter {
                    let rb = t.resolvedBoxBorders(i)
                    if rb.hasVisibleBorder {
                        _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                            NvShapePaint.strokeBoxShapeBorders(raw, outerPath: outerPath, rb: rb, in: rect, into: &ctx)
                        }
                    }
                } else {
                    strokeBorder(t, i, rect: rect, radius: radius, style: cornerStyle, into: &ctx)
                }
            }
        }
    }

    private static func strokeBorder(
        _ t: NvRuntimeTables, _ i: Int, rect: CGRect, radius: CGFloat, style: RoundedCornerStyle, into ctx: inout GraphicsContext
    ) {
        NvShapePaint.strokeResolvedBorders(t.resolvedBoxBorders(i), rect: rect, radius: radius, cornerStyle: style, into: &ctx)
    }

    private static func fillFadingGradient(_ s: NvFadingEdgeStops, horizontal: Bool, rect: CGRect, into ctx: inout GraphicsContext) {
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

    private static func projectionTransform(of mat: NvMat4) -> ProjectionTransform {
        var ca = CATransform3DIdentity
        ca.m11 = CGFloat(mat.m.0);  ca.m12 = CGFloat(mat.m.1);  ca.m13 = CGFloat(mat.m.2);  ca.m14 = CGFloat(mat.m.3)
        ca.m21 = CGFloat(mat.m.4);  ca.m22 = CGFloat(mat.m.5);  ca.m23 = CGFloat(mat.m.6);  ca.m24 = CGFloat(mat.m.7)
        ca.m31 = CGFloat(mat.m.8);  ca.m32 = CGFloat(mat.m.9);  ca.m33 = CGFloat(mat.m.10); ca.m34 = CGFloat(mat.m.11)
        ca.m41 = CGFloat(mat.m.12); ca.m42 = CGFloat(mat.m.13); ca.m43 = CGFloat(mat.m.14); ca.m44 = CGFloat(mat.m.15)
        return ProjectionTransform(ca)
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
        into context: inout GraphicsContext
    ) {
        guard !t.isDisplayNone(i) else { return }
        let opacity = t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i), !skipNodeIds.contains(id) else { return }
        let visible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        var ctx = context
        if opacity < 1 { ctx.opacity *= opacity }

        let rect = t.rect(i)
        let transform = t.transform2D(i)
        let scopeHas3D = parentHas3D || transform.has3D
        var ownMat3D = parentMat3D
        var childMat3D = parentMat3D
        var ownBackfaceCulled = false
        var baseCtxForChildren = ctx

        if scopeHas3D {
            let ownLocal = transform.hasTransformOps
                ? transform.matrix3D(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height))
                : .identity
            ownMat3D = parentMat3D * ownLocal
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
            ctx.concatenate(CGAffineTransform(a: CGFloat(m.a), b: CGFloat(m.b), c: CGFloat(m.c), d: CGFloat(m.d), tx: CGFloat(m.tx), ty: CGFloat(m.ty)))
            baseCtxForChildren = ctx
        }
        let ownVisible = visible && !ownBackfaceCulled
        let blendMode = t.mixBlendMode(i)
        let hasArea = rect.width > 0 && rect.height > 0
        let maskImage = hasArea ? NvBlendMask.resolveMaskImage(t, i, store: store) : nil
        let needsIsolationLayer = blendMode != .normal || maskImage != nil
        let paintBody: (inout GraphicsContext) -> Void = { bodyCtx in
            var ctx = bodyCtx
            let baseCtxForChildren = bodyCtx
            if scopeHas3D && ownMat3D != .identity {
                ctx.addFilter(.projectionTransform(projectionTransform(of: ownMat3D)))
            }
            NvShapePaint.addFilters(t, i, store: store, into: &ctx)
            let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
            let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
            let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
            let bw = t.borderWidth(i)
            let borderShapeRes = hasArea ? t.borderShapeResourceId(i) : 0
            let resolvedBox: (outer: Path, inner: Path)? = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw -> (Path, Path)? in
                guard let outer = NvShapePaint.boxShapePath(raw, in: rect, inset: 0) else { return nil }
                return (outer, NvShapePaint.boxShapeInnerPath(raw, outer: outer, in: rect, borderWidth: bw))
            } ?? nil
            let boxShapeOuter = resolvedBox?.outer
            let boxShapeInner = resolvedBox?.inner
            if hasArea {
                _ = NvShapePaint.withBoxShape(t.clipPathResourceId(i), t, store: store) { clipRaw in
                    ctx.clip(to: NvShapePaint.boxShapePath(clipRaw, in: rect) ?? Path(), style: FillStyle(eoFill: true))
                }
            }
            let component = t.registeredPaintComponent(at: i)
            let overlay = component == nil ? t.registeredOverlayComponent(at: i) : nil
            let overlayOwnsChildren = visible && overlay != nil && skipOverlayIds.contains(id) && overlay!.component.rendersChildrenInOverlay
            let overlayOwnsChrome = visible && overlay != nil && overlay!.component.paintsOwnChrome && !t.hasVisualChildren(i)

        if ownVisible && hasArea {
            let shadows = (boxShapeOuter != nil && !overlayOwnsChrome) ? NvShapePaint.resolveBoxShadows(t, i, store: store) : []
            if let outerPath = boxShapeOuter, !overlayOwnsChrome {
                _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                    NvShapePaint.drawOuterShadows(shadows, bytes: raw, outerPath: outerPath, in: rect, into: &ctx)
                    if let bg = NvShapePaint.resolveBackgroundShading(t, i, in: rect, store: store) {
                        ctx.fill(outerPath, with: bg)
                    }
                    NvShapePaint.drawInsetShadows(shadows, bytes: raw, innerPath: boxShapeInner ?? outerPath, borderWidth: bw, in: rect, into: &ctx)
                }
            } else if !overlayOwnsChrome, let bg = NvShapePaint.resolveBackgroundShading(t, i, in: rect, store: store) {
                ctx.fill(shape, with: bg)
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
                    let rb = t.resolvedBoxBorders(i)
                    if rb.hasVisibleBorder {
                        _ = NvShapePaint.withBoxShape(borderShapeRes, t, store: store) { raw in
                            NvShapePaint.strokeBoxShapeBorders(raw, outerPath: outerPath, rb: rb, in: rect, into: &ctx)
                        }
                    }
                } else {
                    strokeBorder(t, i, rect: rect, radius: radius, style: cornerStyle, into: &ctx)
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
                    allowY: axes == .vertical || axes == .both
                )
                fadeX = stops.x
                fadeY = stops.y
            }
            let paintChildren = { (target: inout GraphicsContext) in
                let nextMat3D = (scopeHas3D && scrollOffset != .zero)
                    ? childMat3D * .translation(Float(-scrollOffset.x), Float(-scrollOffset.y))
                    : childMat3D
                if !scopeHas3D && scrollOffset != .zero { target.translateBy(x: -scrollOffset.x, y: -scrollOffset.y) }
                for c in children {
                    drawNode(t, c, store: store, inheritedVisible: visible, skipOverlayIds: skipOverlayIds,
                             skipTextIds: skipTextIds, displayScale: displayScale, asyncAllowed: asyncAllowed,
                             parentMat3D: nextMat3D, parentHas3D: scopeHas3D, into: &target)
                }
            }
            var childCtx = scopeHas3D ? baseCtxForChildren : ctx
            if t.clipsChildren(i) && hasArea && !scopeHas3D { childCtx.clip(to: boxShapeInner ?? shape) }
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
            let rb = t.resolvedBoxBorders(i)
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
                } else if os == .double && ow >= 3 {
                    let band = max(1, floor(ow / 3))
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
                            ctx.stroke(
                                oRadius > 0 ? Path(roundedRect: oRect, cornerRadius: oRadius, style: cornerStyle) : Path(oRect),
                                with: .color(oc),
                                style: NvShapePaint.strokeStyle(os, width: ow)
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
                if let mask = maskImage {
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

    public static func swiftUIWeight(_ w: UInt16) -> Font.Weight {
        switch w {
        case ..<150: .ultraLight; case ..<250: .thin; case ..<350: .light; case ..<450: .regular
        case ..<550: .medium; case ..<650: .semibold; case ..<750: .bold; case ..<850: .heavy; default: .black
        }
    }

    private static func drawParagraph(
        _ scene: NvScene, span: NvParagraphSpan, style: NvTextStyle,
        settings: (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]),
        store: NvSceneStore, in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard rect.width > 0, rect.height > 0, span.text_len > 0 else { return }
        guard let runs = scene.paragraphRuns(for: span), !runs.isEmpty else {
            if let text = scene.paragraphTextString(for: span), !text.isEmpty {
                drawText(text, style: style, settings: settings, in: rect, into: &ctx)
            }
            return
        }
        if runs.count == 1, let piece = scene.runTextString(for: runs[0], in: span), !piece.isEmpty,
           (UInt32(runs[0].run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) == 0,
           (runs[0].background >> 24) == 0
        {
            // Render single-run compiled paragraphs directly from the run + span so inline-child,
            // `:hover`, decoration, letter-spacing, font-family, and RTL `base_direction` match
            // CoreText measurement 1-to-1 instead of dropping back to the root `style`.
            let run = runs[0]
            guard let nvColor = NvColor(Rgba(packed: run.color)) else { return }
            let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
            let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
            let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
            let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
            case NV_LINE_HEIGHT_POINTS: .points
            case NV_LINE_HEIGHT_PERCENT: .percent
            default: .auto
            }
            let runSpec = NvTypographySpec(
                fontFamily: runFamily.isEmpty ? style.fontFamily : runFamily,
                fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize)),
                fontWeight: run.font_weight,
                italic: UInt32(run.font_style) != NV_FONT_STYLE_NORMAL,
                letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                lineHeightUnit: lhUnit,
                lineHeight: run.line_height.isFinite ? run.line_height : 0,
                maxLines: span.max_lines > 0 ? Int(span.max_lines) : style.maxLines,
                align: NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align,
                baseDirection: span.base_direction,
                decoration: UInt32(run.text_decoration),
                decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? style.decorationStyle,
                whiteSpace: NvWhiteSpace(rawValue: UInt32(span.white_space)) ?? style.whiteSpace,
                wordBreak: NvWordBreak(rawValue: UInt32(span.word_break)) ?? style.wordBreak,
                overflowWrap: NvOverflowWrap(rawValue: UInt32(span.overflow_wrap)) ?? style.overflowWrap,
                fontVariations: runVariations,
                fontFeatures: runFeatures,
                baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
            )
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.draw(text: piece, spec: runSpec, color: nvColor, in: rect, into: cg)
            }
            return
        }
        let needsCoreTextDeco = runs.contains { run in
            let d = UInt32(run.text_decoration)
            let st = NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid
            return d != 0 && ((d & NvTextDecoration.overline) != 0 || st == .double || st == .wavy)
        }
        if needsCoreTextDeco {
            var ctRuns: [NvTypographyEngine.StyledParagraphRun] = []
            ctRuns.reserveCapacity(runs.count)
            let cs = CGColorSpaceCreateDeviceRGB()
            let cgCol: (NvColor?) -> CGColor = { c in
                guard let c else { return CGColor(red: 0, green: 0, blue: 0, alpha: 0) }
                return CGColor(colorSpace: cs, components: [CGFloat(c.red), CGFloat(c.green), CGFloat(c.blue), CGFloat(c.alpha)])
                    ?? CGColor(red: 0, green: 0, blue: 0, alpha: 0)
            }
            for run in runs {
                guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
                let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
                let italic = UInt32(run.font_style) != NV_FONT_STYLE_NORMAL
                let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
                let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
                let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
                let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
                let font = NvTypographyEngine.shared.font(
                    size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily,
                    variations: runVariations, features: runFeatures
                ) ?? CTFontCreateUIFontForLanguage(.system, fs, nil)!
                let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
                let fg = hidden ? CGColor(red: 0, green: 0, blue: 0, alpha: 0) : cgCol(NvColor(Rgba(packed: run.color)))
                let bgNv = NvColor(Rgba(packed: run.background))
                let bg: CGColor? = (!hidden && bgNv != nil) ? cgCol(bgNv) : nil
                ctRuns.append(NvTypographyEngine.StyledParagraphRun(
                    text: piece, font: font, color: fg, background: bg,
                    decoration: UInt32(run.text_decoration),
                    decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid,
                    letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                    baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
                ))
            }
            let align = NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align
            let maxLines = span.max_lines > 0 ? Int(span.max_lines) : style.maxLines
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.drawStyledParagraph(
                    runs: ctRuns, align: align, baseDirection: span.base_direction, maxLines: maxLines, in: rect, into: cg
                )
            }
            return
        }
        var attributed = AttributedString()
        for run in runs {
            guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
            var seg = AttributedString(piece)
            let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
            let italic = UInt32(run.font_style) != NV_FONT_STYLE_NORMAL
            let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
            let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
            let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
            let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
            if (!effectiveFamily.isEmpty || !runVariations.isEmpty || !runFeatures.isEmpty),
               let ct = NvTypographyEngine.shared.font(
                   size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily,
                   variations: runVariations, features: runFeatures
               )
            {
                seg.font = Font(ct)
            } else {
                var font = Font.system(size: fs, weight: swiftUIWeight(run.font_weight))
                if italic { font = font.italic() }
                seg.font = font
            }
            let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
            seg.foregroundColor = hidden ? .clear : (color(NvColor(Rgba(packed: run.color))) ?? .clear)
            if !hidden, let bg = color(NvColor(Rgba(packed: run.background))) {
                seg.backgroundColor = bg
            }
            let lineStyle: Text.LineStyle = switch NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid {
            case .dotted: Text.LineStyle(pattern: .dot)
            case .dashed: Text.LineStyle(pattern: .dash)
            case .wavy: Text.LineStyle(pattern: .dashDot)
            case .solid, .double: .single
            }
            if UInt32(run.text_decoration) & NvTextDecoration.underline != 0 { seg.underlineStyle = lineStyle }
            if UInt32(run.text_decoration) & NvTextDecoration.lineThrough != 0 { seg.strikethroughStyle = lineStyle }
            if run.letter_spacing != 0 && run.letter_spacing.isFinite { seg.kern = CGFloat(run.letter_spacing) }
            if run.baseline_shift != 0 && run.baseline_shift.isFinite { seg.baselineOffset = CGFloat(run.baseline_shift) }
            attributed.append(seg)
        }
        guard !attributed.characters.isEmpty else { return }
        let resolved = ctx.resolve(Text(attributed))
        var box = rect
        let maxLines = span.max_lines > 0 ? Int(span.max_lines) : style.maxLines
        if maxLines > 0 {
            let lineH = max(style.fontSize * 1.25, NvTypographyEngine.shared.measure(
                text: "Ag", spec: NvTypographySpec(textStyle: style), maxWidth: .infinity
            ).height)
            box.size.height = min(box.height, lineH * CGFloat(maxLines))
        }
        let align = NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align
        let used = resolved.measure(in: box.size)
        box.origin.x += max(0, box.width - used.width)
            * NvTypographyEngine.alignFraction(align, baseDirection: span.base_direction)
        box.size.width = min(box.width, max(used.width, 1))
        ctx.draw(resolved, in: box)
    }

    /// Paints text through the exact `NvTypographyEngine` CoreText pipeline used by
    /// `NvCoreTextMeasurer` (honoring `fontFamily`, `letterSpacing`, `lineHeight`, `maxLines`,
    /// `textDecoration`, and CSS wrapping modes identically).
    private static func drawText(
        _ text: String, style: NvTextStyle, settings: (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]),
        in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard let textColor = style.color, rect.width > 0, rect.height > 0 else { return }
        let spec = NvTypographySpec(textStyle: style, fontVariations: settings.variations, fontFeatures: settings.features)
        ctx.withCGContext { cg in
            NvTypographyEngine.shared.draw(text: text, spec: spec, color: textColor, in: rect, into: cg)
        }
    }
}
