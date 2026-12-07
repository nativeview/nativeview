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
        if fillRes != 0,
           let bytes = t.flatResource(fillRes, kind: NvBackgroundFillView.resourceKind) ?? store?.flatResource(fillRes, kind: NvBackgroundFillView.resourceKind, in: t.scene),
           let fill = NvBackgroundFillView.decode(bytes)
        {
            switch fill {
            case let .wideSolid(wc): return wideColor(wc)
            case let .solid(rgba): return color(NvColor(rgba))
            case .linear, .radial: break
            }
        }
        return color(t.background(i))
    }

    private static func resolveFontVariations(resourceId: UInt32, scene: NvScene, store: NvSceneStore) -> [NativeViewHost.NvFontVariationAxis] {
        guard resourceId != 0,
              let bytes = store.flatResource(resourceId, kind: NvFontVariationsView.resourceKind, in: scene),
              let decoded = NvFontVariationsView.decode(bytes)
        else { return [] }
        return decoded.axes
    }

    private static func resolveFontVariations(_ style: NvTextStyle, scene: NvScene, store: NvSceneStore) -> [NativeViewHost.NvFontVariationAxis] {
        resolveFontVariations(resourceId: style.fontVariations, scene: scene, store: store)
    }

    /// Paints the published scene of `store` (backgrounds, borders, radii, opacity, visibility,
    /// `z_index` order, overflow / scroll clipping + offsets, registered paint & overlay component
    /// leaves, and inherited typography via `NvTypographyEngine`) directly from the borrowed tables.
    public static func draw(
        store: NvSceneStore, into context: inout GraphicsContext, skipOverlayIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [], displayScale: CGFloat = 1, asyncAllowed: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            if let root = tables.scene.index(of: .root) {
                drawNode(tables, root, store: store, inheritedVisible: true, skipOverlayIds: skipOverlayIds,
                         skipTextIds: skipTextIds, displayScale: scale, asyncAllowed: asyncAllowed, into: &context)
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
        let skipOverlays = layered.backgroundSkip.overlays.union(layered.topLayerSkip.overlays)
        let skipTexts = layered.backgroundSkip.texts.union(layered.topLayerSkip.texts)
        _ = store.withTables { t in
            guard let i = t.scene.index(of: nodeId), !t.isDisplayNone(i), t.opacity(i) > 0 else { return }
            let rect = t.rect(i), hasArea = rect.width > 0 && rect.height > 0
            let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
            let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
            let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
            var ctx = context; ctx.translateBy(x: -rect.origin.x, y: -rect.origin.y)
            let children = t.paintOrderedChildren(i)
            if !children.isEmpty {
                var childCtx = ctx
                if t.clipsChildren(i) && hasArea { childCtx.clip(to: shape) }
                if t.isScroll(i) { let o = store.scrollOffset(for: nodeId); if o != .zero { childCtx.translateBy(x: -o.x, y: -o.y) } }
                for c in children {
                    drawNode(t, c, store: store, inheritedVisible: true, skipOverlayIds: skipOverlays,
                             skipTextIds: skipTexts, displayScale: scale, asyncAllowed: asyncAllowed, into: &childCtx)
                }
            }
            if hasArea { strokeBorder(t, i, rect: rect, radius: radius, style: cornerStyle, into: &ctx) }
        }
    }

    private static func strokeBorder(
        _ t: NvRuntimeTables, _ i: Int, rect: CGRect, radius: CGFloat, style: RoundedCornerStyle, into ctx: inout GraphicsContext
    ) {
        let bw = t.borderWidth(i)
        guard bw > 0, let border = color(t.borderColor(i)) else { return }
        let inset = bw / 2, sr = rect.width > bw && rect.height > bw ? rect.insetBy(dx: inset, dy: inset) : rect
        ctx.stroke(radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset), style: style) : Path(sr), with: .color(border), lineWidth: bw)
    }

    private static func clipPath(_ shape: NvClipShape, in rect: CGRect) -> Path {
        let w = rect.width, h = rect.height
        switch shape {
        case .none: return Path(rect)
        case .inset:
            guard let ir = shape.resolveInsetRect(width: Float(w), height: Float(h)) else { return Path() }
            let box = CGRect(x: rect.minX + CGFloat(ir.x), y: rect.minY + CGFloat(ir.y), width: CGFloat(ir.width), height: CGFloat(ir.height))
            return ir.radius > 0 ? Path(roundedRect: box, cornerRadius: CGFloat(ir.radius)) : Path(box)
        case let .circle(cx, cy, rad):
            let px = CGFloat(NvClipShape.resolveCircleRadiusPx(rad, width: Float(w), height: Float(h)))
            return Path(ellipseIn: CGRect(x: rect.minX + CGFloat(cx) * w - px, y: rect.minY + CGFloat(cy) * h - px, width: px * 2, height: px * 2))
        case let .ellipse(cx, cy, rx, ry):
            let rxp = max(0, CGFloat(rx) * w), ryp = max(0, CGFloat(ry) * h)
            return Path(ellipseIn: CGRect(x: rect.minX + CGFloat(cx) * w - rxp, y: rect.minY + CGFloat(cy) * h - ryp, width: rxp * 2, height: ryp * 2))
        case let .polygon(pts):
            var p = Path()
            if pts.count >= 3 {
                p.move(to: CGPoint(x: rect.minX + CGFloat(pts[0].x) * w, y: rect.minY + CGFloat(pts[0].y) * h))
                for pt in pts.dropFirst() { p.addLine(to: CGPoint(x: rect.minX + CGFloat(pt.x) * w, y: rect.minY + CGFloat(pt.y) * h)) }
                p.closeSubpath()
            }
            return p
        }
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

    /// Paints node `i` and its paint-ordered descendants (shared by Pass 1 and top-layer Pass 2).
    static func drawNode(
        _ t: NvRuntimeTables,
        _ i: Int,
        store: NvSceneStore,
        inheritedVisible: Bool,
        skipOverlayIds: Set<NodeId>,
        skipTextIds: Set<NodeId>,
        displayScale: CGFloat,
        asyncAllowed: Bool,
        into context: inout GraphicsContext
    ) {
        guard !t.isDisplayNone(i) else { return }
        let opacity = t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i) else { return }
        let visible: Bool = switch t.visibility(i) { case .visible: true; case .hidden: false; case .inherit: inheritedVisible }
        var ctx = context
        if opacity < 1 { ctx.opacity *= opacity }

        let rect = t.rect(i)
        let hasArea = rect.width > 0 && rect.height > 0
        let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
        let cornerStyle: RoundedCornerStyle = t.cornerCurveContinuous(i) ? .continuous : .circular
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle) : Path(rect)
        if hasArea {
            let clipRes = t.clipPathResourceId(i)
            if clipRes != 0, let bytes = store.flatResource(clipRes, kind: NvClipShape.resourceKind, in: t.scene),
               let cs = NvClipShape.decode(bytes), cs.isActive {
                let eoFill: Bool = if case .polygon = cs { true } else { false }
                ctx.clip(to: clipPath(cs, in: rect), style: FillStyle(eoFill: eoFill))
            }
        }
        let component = t.registeredPaintComponent(at: i)
        let overlay = component == nil ? t.registeredOverlayComponent(at: i) : nil
        let overlayOwnsChildren = visible && overlay != nil && skipOverlayIds.contains(id) && overlay!.component.rendersChildrenInOverlay
        let overlayOwnsChrome = visible && overlay != nil && overlay!.component.paintsOwnChrome && !t.hasVisualChildren(i)

        if visible && hasArea {
            if !overlayOwnsChrome, let bg = resolveBackgroundColor(t, i, store: store) { ctx.fill(shape, with: .color(bg)) }
            if let comp = component {
                if comp.component.phase == .beforeBorders {
                    comp.component.paint(NvSwiftUIPaintContext(
                        tables: t, table: comp.table, rowIndex: comp.row, nodeIndex: i, nodeId: id, rect: rect,
                        cornerRadius: radius, store: store, phase: .beforeBorders, displayScale: displayScale, asyncAllowed: asyncAllowed
                    ), into: &ctx)
                }
            } else if let overlay {
                if !skipOverlayIds.contains(id) {
                    overlay.component.paintFallback(NvSwiftUIPaintContext(
                        tables: t, table: overlay.table, rowIndex: overlay.row, nodeIndex: i, nodeId: id, rect: rect,
                        cornerRadius: radius, store: store, phase: .beforeBorders, displayScale: displayScale, asyncAllowed: asyncAllowed
                    ), into: &ctx)
                }
            } else if let span = t.scene.paragraphSpan(forNode: i) {
                if !skipTextIds.contains(id) {
                    let style = t.textStyle(i)
                    let variations = resolveFontVariations(style, scene: t.scene, store: store)
                    drawParagraph(t.scene, span: span, style: style, variations: variations, store: store, in: rect, into: &ctx)
                }
            } else if let text = t.text(i), !text.isEmpty {
                if !skipTextIds.contains(id) {
                    let style = t.textStyle(i)
                    let variations = resolveFontVariations(style, scene: t.scene, store: store)
                    drawText(text, style: style, variations: variations, in: rect, into: &ctx)
                }
            }
            if !overlayOwnsChildren && !overlayOwnsChrome { strokeBorder(t, i, rect: rect, radius: radius, style: cornerStyle, into: &ctx) }
        }

        let children = overlayOwnsChildren ? [] : t.paintOrderedChildren(i)
        if !children.isEmpty {
            let isScroll = t.isScroll(i)
            let scrollOffset = isScroll ? store.scrollOffset(for: id) : .zero
            let fadeLen = isScroll && hasArea ? Float(t.scrollFadingEdgeLength(i)) : 0
            var fadeX: NvFadingEdgeStops? = nil
            var fadeY: NvFadingEdgeStops? = nil
            if fadeLen > 0 {
                var contentW = Float(rect.width), contentH = Float(rect.height)
                for c in children {
                    let cr = t.rect(c)
                    contentW = max(contentW, Float(cr.maxX - rect.minX))
                    contentH = max(contentH, Float(cr.maxY - rect.minY))
                }
                if let vw = t.scrollVirtualTotalWidth(i) { contentW = max(contentW, vw) }
                if let vh = t.scrollVirtualTotalHeight(i) { contentH = max(contentH, vh) }
                let axes = t.scrollAxes(i)
                let stops = NvScrollFadingStops.resolve(
                    scrollX: Float(scrollOffset.x), scrollY: Float(scrollOffset.y),
                    contentW: contentW, contentH: contentH,
                    viewportW: Float(rect.width), viewportH: Float(rect.height),
                    fadingEdgeLength: fadeLen,
                    allowX: axes == .horizontal || axes == .both,
                    allowY: axes == .vertical || axes == .both
                )
                fadeX = stops.x
                fadeY = stops.y
            }
            let paintChildren = { (target: inout GraphicsContext) in
                if scrollOffset != .zero { target.translateBy(x: -scrollOffset.x, y: -scrollOffset.y) }
                for c in children {
                    drawNode(t, c, store: store, inheritedVisible: visible, skipOverlayIds: skipOverlayIds,
                             skipTextIds: skipTextIds, displayScale: displayScale, asyncAllowed: asyncAllowed, into: &target)
                }
            }
            var childCtx = ctx
            if t.clipsChildren(i) && hasArea { childCtx.clip(to: shape) }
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

        if visible && hasArea, let comp = component, comp.component.phase == .foreground {
            comp.component.paint(NvSwiftUIPaintContext(
                tables: t, table: comp.table, rowIndex: comp.row, nodeIndex: i, nodeId: id, rect: rect,
                cornerRadius: radius, store: store, phase: .foreground, displayScale: displayScale, asyncAllowed: asyncAllowed
            ), into: &ctx)
        }

        // Paint CSS outline after children (and outside child clip) so inset outlines remain
        // visible above opaque child cells and outward outlines are never clipped by `clipsChildren`.
        if visible && hasArea {
            let ow = t.outlineWidth(i)
            if ow.isFinite && ow > 0, let oc = color(t.outlineColor(i)),
               rect.origin.x.isFinite && rect.origin.y.isFinite && rect.width.isFinite && rect.height.isFinite
            {
                let rawOff = t.outlineOffset(i), off = rawOff.isFinite ? rawOff : 0, outset = off + ow, mid = off + ow / 2
                let ox = rect.origin.x - mid, oy = rect.origin.y - mid, sw = rect.width + 2 * mid, sh = rect.height + 2 * mid
                if outset.isFinite && (rect.origin.x - outset).isFinite && (rect.origin.y - outset).isFinite
                    && (rect.width + 2 * outset).isFinite && (rect.height + 2 * outset).isFinite
                    && mid.isFinite && ox.isFinite && oy.isFinite && sw.isFinite && sh.isFinite && sw > 0 && sh > 0
                {
                    let oRect = CGRect(x: ox, y: oy, width: sw, height: sh)
                    let oRadius = radius > 0 ? min(max(0, radius + mid), min(sw, sh) / 2) : 0
                    if oRadius.isFinite { ctx.stroke(oRadius > 0 ? Path(roundedRect: oRect, cornerRadius: oRadius, style: cornerStyle) : Path(oRect), with: .color(oc), lineWidth: ow) }
                }
            }
        }
    }

    public static func swiftUIWeight(_ w: UInt16) -> Font.Weight {
        switch w {
        case ..<150: .ultraLight; case ..<250: .thin; case ..<350: .light; case ..<450: .regular
        case ..<550: .medium; case ..<650: .semibold; case ..<750: .bold; case ..<850: .heavy; default: .black
        }
    }

    private static func drawParagraph(
        _ scene: NvScene, span: NvParagraphSpan, style: NvTextStyle, variations: [NativeViewHost.NvFontVariationAxis],
        store: NvSceneStore, in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard rect.width > 0, rect.height > 0, span.text_len > 0 else { return }
        guard let runs = scene.paragraphRuns(for: span), !runs.isEmpty else {
            if let text = scene.paragraphTextString(for: span), !text.isEmpty {
                drawText(text, style: style, variations: variations, in: rect, into: &ctx)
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
            let runFamily = scene.runFontFamily(for: run) ?? ""
            let runVariations = resolveFontVariations(resourceId: run.font_variations, scene: scene, store: store)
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
                whiteSpace: NvWhiteSpace(rawValue: UInt32(span.white_space)) ?? style.whiteSpace,
                wordBreak: NvWordBreak(rawValue: UInt32(span.word_break)) ?? style.wordBreak,
                overflowWrap: NvOverflowWrap(rawValue: UInt32(span.overflow_wrap)) ?? style.overflowWrap,
                fontVariations: runVariations
            )
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.draw(text: piece, spec: runSpec, color: nvColor, in: rect, into: cg)
            }
            return
        }
        var attributed = AttributedString()
        for run in runs {
            guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
            var seg = AttributedString(piece)
            let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
            let italic = UInt32(run.font_style) != NV_FONT_STYLE_NORMAL
            let runFamily = scene.runFontFamily(for: run) ?? ""
            let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
            let runVariations = resolveFontVariations(resourceId: run.font_variations, scene: scene, store: store)
            if (!effectiveFamily.isEmpty || !runVariations.isEmpty),
               let ct = NvTypographyEngine.shared.font(
                   size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily, variations: runVariations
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
            if UInt32(run.text_decoration) & NvTextDecoration.underline != 0 { seg.underlineStyle = .single }
            if UInt32(run.text_decoration) & NvTextDecoration.lineThrough != 0 { seg.strikethroughStyle = .single }
            if run.letter_spacing != 0 && run.letter_spacing.isFinite { seg.kern = CGFloat(run.letter_spacing) }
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
        _ text: String, style: NvTextStyle, variations: [NativeViewHost.NvFontVariationAxis], in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard let textColor = style.color, rect.width > 0, rect.height > 0 else { return }
        let spec = NvTypographySpec(textStyle: style, fontVariations: variations)
        ctx.withCGContext { cg in
            NvTypographyEngine.shared.draw(text: text, spec: spec, color: textColor, in: rect, into: cg)
        }
    }

}

// MARK: - SwiftUI `NvSceneCanvasView`

private struct NvOverlayComponentLayer: View {
    let controller: NvSurfaceController
    let descriptors: [NvAnyOverlayDescriptor]
    let components: NvSwiftUIComponentRegistry

    var body: some View {
        ForEach(descriptors) { desc in
            let outer = desc.visibleClip.map { desc.frame.intersection($0) } ?? desc.frame
            if !outer.isNull, outer.width > 0, outer.height > 0,
               let comp = components.overlayComponent(for: desc.tableKey)
            {
                comp.makeView(descriptor: desc, controller: controller)
                    .frame(width: outer.width, height: outer.height)
                    .position(x: outer.midX, y: outer.midY)
                    .opacity(desc.opacity)
            }
        }
    }
}

/// SwiftUI `Canvas` over a runtime surface: paints the zero-copy scene, mounts registered
/// interactive overlay components inside `.accessibilityElement(children: .contain)`, exposes
/// VoiceOver elements, and routes press / scroll / remote input through the runtime.
public struct NvSceneCanvasView: View {
    @ObservedObject public var controller: NvSurfaceController
    @ObservedObject private var store: NvSceneStore
    public let backgroundColor: Color?

    @Environment(\.displayScale) private var displayScale

    public init(controller: NvSurfaceController, backgroundColor: Color? = nil) {
        self.controller = controller; self.store = controller.store; self.backgroundColor = backgroundColor
    }

    public var body: some View {
        let layered = store.layeredSceneOverlays(
            includeOverlays: true,
            includeSelectableText: NvSelectableTextSupport.usesNativeOverlays
        )
        ZStack(alignment: .topLeading) {
            interactiveCanvas(skipOverlayIds: layered.backgroundSkip.overlays, skipTextIds: layered.backgroundSkip.texts, hasTimeVarying: layered.hasTimeVaryingComponents)
            if !layered.hasModalOverlay {
                accessibilityLayer(layered.backgroundAccessibilityLayer)
                if !layered.backgroundSelectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: layered.backgroundSelectableTexts) }
                if !layered.backgroundOverlays.isEmpty { NvOverlayComponentLayer(controller: controller, descriptors: layered.backgroundOverlays, components: store.components) }
            }
            if layered.overlayCount > 0 {
                topLayerCanvas(skipOverlayIds: layered.topLayerSkip.overlays, skipTextIds: layered.topLayerSkip.texts, capturesHits: layered.capturesHits, hasTimeVarying: layered.hasTimeVaryingComponents)
                accessibilityLayer(layered.topLayerAccessibilityLayer)
                if !layered.topLayerSelectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: layered.topLayerSelectableTexts) }
                if !layered.topLayerOverlays.isEmpty { NvOverlayComponentLayer(controller: controller, descriptors: layered.topLayerOverlays, components: store.components) }
            }
        }
        .background(NvWindowInsetsBridge(controller: controller))
        .background(GeometryReader { geo in
            Color.clear
                .onAppear { controller.resize(geo.size, scale: displayScale) }
                .onChange(of: geo.size) { controller.resize($0, scale: displayScale) }
                .onChange(of: displayScale) { controller.resize(geo.size, scale: $0) }
        })
        .nvTvRemoteControls(
            surfaceId: controller.surfaceId,
            resolveNodeId: { [controller] in controller.tvRemoteTargetNodeId },
            onCloseRequest: store.closeRequestTarget != nil ? { controller.forwardCloseKeyPress(CloseRequestKey.goBack) } : nil
        ) { controller.dispatchEvent($0) }
        .nvWatchCrownScroll { dy in
            if let target = store.scrollTarget(at: CGPoint(x: 1, y: 1)) { scroll(target, by: CGVector(dx: 0, dy: dy)) }
        }
        .nvCloseRequestKey { controller.forwardCloseKey(CloseRequestKey.escape, down: $0, repeat: $1) }
        .nvTabFocusKey { controller.handleTabKey(reverse: $0) }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func accessibilityLayer(_ elements: [NvSceneAccessibilityElement]) -> some View {
        ForEach(elements) { elem in
            Color.clear
                .frame(width: elem.frame.width, height: elem.frame.height)
                .position(x: elem.frame.midX, y: elem.frame.midY)
                .allowsHitTesting(false)
                .nvSpatialHoverEffect()
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(elem.label))
                .accessibilityValue(Text(elem.value ?? ""))
                .accessibilityHint(Text(elem.hint ?? ""))
                .accessibilityAddTraits(traits(for: elem))
                .accessibilityAction {
                    if elem.isInteractive { press(elem.id, at: CGPoint(x: elem.frame.midX, y: elem.frame.midY)) }
                }
        }
    }

    @ViewBuilder
    private func optionallyTicked<Content: View>(
        _ enabled: Bool, @ViewBuilder content: @escaping (Date?) -> Content
    ) -> some View {
        if enabled { TimelineView(.periodic(from: .now, by: 1.0)) { content($0.date) } } else { content(nil) }
    }

    @ViewBuilder
    private func topLayerCanvas(
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, capturesHits: Bool, hasTimeVarying: Bool
    ) -> some View {
        let rev = (store.componentRevision, store.paintRevision), scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (rev, tick)
                NvSceneRenderer.drawTopLayers(
                    store: store, into: &context, viewportSize: size,
                    skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncAllowed: true
                )
            }.accessibilityHidden(true)
            if capturesHits {
                canvas.contentShape(Rectangle()).nvScenePointerInput(controller.scenePointers)
            } else {
                canvas.allowsHitTesting(false)
            }
        }
    }

    @ViewBuilder
    private func interactiveCanvas(
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, hasTimeVarying: Bool
    ) -> some View {
        let rev = (store.componentRevision, store.paintRevision), scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (rev, tick)
                if let backgroundColor { context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(backgroundColor)) }
                NvSceneRenderer.draw(
                    store: store, into: &context, skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncAllowed: true
                )
            }.accessibilityHidden(true).contentShape(Rectangle())
            #if os(tvOS)
            canvas.onTapGesture {
                controller.dispatchTvRemoteCommand(.select)
            }
            #else
            canvas.nvScenePointerInput(controller.scenePointers)
            #endif
        }
    }

    /// Digital Crown scrolling (wheel-like input, not a pointer).
    private func scroll(_ node: NodeId, by delta: CGVector) {
        guard let offset = store.scroll(node, by: delta) else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId, nodeId: node.raw, timestampUs: NvEvent.nowUs(), kind: .scroll,
            payload: .scroll(x: Float(offset.x), y: Float(offset.y), contentWidth: 0, contentHeight: 0)))
    }

    /// VoiceOver activation (not a pointer: no slop, no arena).
    private func press(_ node: NodeId, at location: CGPoint) {
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId, nodeId: node.raw, timestampUs: NvEvent.nowUs(), kind: .press,
            payload: .point(x: Float(location.x), y: Float(location.y))))
    }

    private func traits(for element: NvSceneAccessibilityElement) -> AccessibilityTraits {
        var result: AccessibilityTraits = []
        if element.isHeading { _ = result.insert(.isHeader) }
        if element.isImage { _ = result.insert(.isImage) }
        if element.role == .link { _ = result.insert(.isLink) }
        if element.isSelected || element.current != nil { _ = result.insert(.isSelected) }
        if element.isInteractive && !element.isTextField && element.role != .link { _ = result.insert(.isButton) }
        if !element.isInteractive && !element.isImage { _ = result.insert(.isStaticText) }
        return result
    }
}
