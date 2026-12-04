import CNveAbi
import Foundation
import NveHost
import SwiftUI

// MARK: - Zero-Copy Runtime Scene Renderer

public enum NveSceneRenderer {
    public static func color(_ c: NveColor?) -> Color? {
        c.map { Color(.sRGB, red: $0.red, green: $0.green, blue: $0.blue, opacity: $0.alpha) }
    }

    /// Paints the published scene of `store` (backgrounds, borders, radii, opacity, visibility,
    /// `z_index` order, overflow / scroll clipping + offsets, `nve.canvas` draw lists, inherited
    /// typography via `NveTypographyEngine`, images with `object-fit` + tint, and passive text
    /// inputs not in `skipTextInputIds`) directly from the borrowed runtime tables.
    public static func draw(
        store: NveSceneStore,
        into context: inout GraphicsContext,
        skipTextInputIds: Set<NodeId> = [],
        skipTextIds: Set<NodeId> = [],
        displayScale: CGFloat = 1,
        asyncImages: Bool = false
    ) {
        let scale = displayScale > 0 && displayScale.isFinite ? displayScale : 1
        _ = store.withTables { tables in
            if let root = tables.scene.index(of: .root) {
                drawNode(
                    tables, root, store: store, inheritedVisible: true,
                    skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncImages: asyncImages, into: &context
                )
            }
        }
    }

    /// Paints node `i` and its paint-ordered descendants (shared by Pass 1 and top-layer Pass 2).
    static func drawNode(
        _ t: NveRuntimeTables,
        _ i: Int,
        store: NveSceneStore,
        inheritedVisible: Bool,
        skipTextInputIds: Set<NodeId>,
        skipTextIds: Set<NodeId>,
        displayScale: CGFloat,
        asyncImages: Bool,
        into context: inout GraphicsContext
    ) {
        guard !t.isDisplayNone(i) else { return }
        let opacity = t.opacity(i)
        guard opacity > 0, let id = t.scene.nodeId(at: i) else { return }
        let visible: Bool
        switch t.visibility(i) {
        case .visible: visible = true
        case .hidden: visible = false
        case .inherit: visible = inheritedVisible
        }
        var ctx = context
        if opacity < 1 { ctx.opacity *= opacity }

        let rect = t.rect(i)
        let hasArea = rect.width > 0 && rect.height > 0
        let radius = min(t.borderRadius(i), min(rect.width, rect.height) / 2)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        let component = t.registeredPaintComponent(at: i)

        if visible && hasArea {
            if let bg = color(t.background(i)) { ctx.fill(shape, with: .color(bg)) }
            if let comp = component {
                if comp.component.phase == .beforeBorders {
                    let paintCtx = NveSwiftUIPaintContext(
                        tables: t, table: comp.table, rowIndex: comp.row,
                        nodeIndex: i, nodeId: id, rect: rect, cornerRadius: radius,
                        store: store, phase: .beforeBorders
                    )
                    comp.component.paint(paintCtx, into: &ctx)
                }
            } else if let image = t.imageSource(i) {
                drawImage(
                    store: store, scene: t.scene, image, in: rect, clip: shape,
                    displayScale: displayScale, asyncImages: asyncImages, into: &ctx
                )
            } else if let input = t.textInput(i) {
                if !skipTextInputIds.contains(id) {
                    drawTextInput(input, style: t.textStyle(i), in: rect, into: &ctx)
                }
            } else if let span = t.scene.paragraphSpan(forNode: i) {
                if !skipTextIds.contains(id) {
                    drawParagraph(t.scene, span: span, style: t.textStyle(i), in: rect, into: &ctx)
                }
            } else if let text = t.text(i), !text.isEmpty {
                if !skipTextIds.contains(id) {
                    drawText(text, style: t.textStyle(i), in: rect, into: &ctx)
                }
            }
            let bw = t.borderWidth(i)
            if bw > 0, let border = color(t.borderColor(i)) {
                let inset = bw / 2
                let strokeRect = rect.width > bw && rect.height > bw ? rect.insetBy(dx: inset, dy: inset) : rect
                let path = radius > 0 ? Path(roundedRect: strokeRect, cornerRadius: max(0, radius - inset)) : Path(strokeRect)
                ctx.stroke(path, with: .color(border), lineWidth: bw)
            }
        }

        let children = t.paintOrderedChildren(i)
        if !children.isEmpty {
            var childCtx = ctx
            if t.clipsChildren(i) && hasArea { childCtx.clip(to: shape) }
            if t.isScroll(i) {
                let offset = store.scrollOffset(for: id)
                if offset != .zero { childCtx.translateBy(x: -offset.x, y: -offset.y) }
            }
            for c in children {
                drawNode(
                    t, c, store: store, inheritedVisible: visible,
                    skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: displayScale, asyncImages: asyncImages, into: &childCtx
                )
            }
        }

        if visible && hasArea, let comp = component, comp.component.phase == .foreground {
            let paintCtx = NveSwiftUIPaintContext(
                tables: t, table: comp.table, rowIndex: comp.row,
                nodeIndex: i, nodeId: id, rect: rect, cornerRadius: radius,
                store: store, phase: .foreground
            )
            comp.component.paint(paintCtx, into: &ctx)
        }
    }

    public static func swiftUIWeight(_ w: UInt16) -> Font.Weight {
        switch w {
        case ..<150: return .ultraLight
        case ..<250: return .thin
        case ..<350: return .light
        case ..<450: return .regular
        case ..<550: return .medium
        case ..<650: return .semibold
        case ..<750: return .bold
        case ..<850: return .heavy
        default: return .black
        }
    }

    private static func drawParagraph(
        _ scene: NveScene, span: NveParagraphSpan, style: NveTextStyle, in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard rect.width > 0, rect.height > 0, span.text_len > 0 else { return }
        guard let runs = scene.paragraphRuns(for: span), !runs.isEmpty else {
            if let text = scene.paragraphTextString(for: span), !text.isEmpty {
                drawText(text, style: style, in: rect, into: &ctx)
            }
            return
        }
        if runs.count == 1, let piece = scene.runTextString(for: runs[0], in: span), !piece.isEmpty,
           (UInt32(runs[0].run_flags) & NVE_TEXT_RUN_FLAG_HIDDEN) == 0,
           (runs[0].background >> 24) == 0
        {
            // Render single-run compiled paragraphs directly from the run + span so inline-child,
            // `:hover`, decoration, letter-spacing, font-family, and RTL `base_direction` match
            // CoreText measurement 1-to-1 instead of dropping back to the root `style`.
            let run = runs[0]
            guard let nveColor = NveColor(Rgba(packed: run.color)) else { return }
            let runFamily = scene.runFontFamily(for: run) ?? ""
            let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
            case NVE_LINE_HEIGHT_POINTS: .points
            case NVE_LINE_HEIGHT_PERCENT: .percent
            default: .auto
            }
            let runSpec = NveTypographySpec(
                fontFamily: runFamily.isEmpty ? style.fontFamily : runFamily,
                fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize)),
                fontWeight: run.font_weight,
                italic: UInt32(run.font_style) != NVE_FONT_STYLE_NORMAL,
                letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                lineHeightUnit: lhUnit,
                lineHeight: run.line_height.isFinite ? run.line_height : 0,
                maxLines: span.max_lines > 0 ? Int(span.max_lines) : style.maxLines,
                align: NveTextAlign(rawValue: UInt32(span.text_align)) ?? style.align,
                baseDirection: span.base_direction,
                decoration: UInt32(run.text_decoration),
                whiteSpace: NveWhiteSpace(rawValue: UInt32(span.white_space)) ?? style.whiteSpace,
                wordBreak: NveWordBreak(rawValue: UInt32(span.word_break)) ?? style.wordBreak,
                overflowWrap: NveOverflowWrap(rawValue: UInt32(span.overflow_wrap)) ?? style.overflowWrap
            )
            ctx.withCGContext { cg in
                NveTypographyEngine.shared.draw(text: piece, spec: runSpec, color: nveColor, in: rect, into: cg)
            }
            return
        }
        var attributed = AttributedString()
        for run in runs {
            guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
            var seg = AttributedString(piece)
            let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
            let italic = UInt32(run.font_style) != NVE_FONT_STYLE_NORMAL
            let runFamily = scene.runFontFamily(for: run) ?? ""
            let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
            if !effectiveFamily.isEmpty,
               let ct = NveTypographyEngine.shared.font(
                   size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily
               )
            {
                seg.font = Font(ct)
            } else {
                var font = Font.system(size: fs, weight: swiftUIWeight(run.font_weight))
                if italic { font = font.italic() }
                seg.font = font
            }
            let hidden = (UInt32(run.run_flags) & NVE_TEXT_RUN_FLAG_HIDDEN) != 0
            seg.foregroundColor = hidden ? .clear : (color(NveColor(Rgba(packed: run.color))) ?? .clear)
            if !hidden, let bg = color(NveColor(Rgba(packed: run.background))) {
                seg.backgroundColor = bg
            }
            if UInt32(run.text_decoration) & NveTextDecoration.underline != 0 { seg.underlineStyle = .single }
            if UInt32(run.text_decoration) & NveTextDecoration.lineThrough != 0 { seg.strikethroughStyle = .single }
            if run.letter_spacing != 0 && run.letter_spacing.isFinite { seg.kern = CGFloat(run.letter_spacing) }
            attributed.append(seg)
        }
        guard !attributed.characters.isEmpty else { return }
        let resolved = ctx.resolve(Text(attributed))
        var box = rect
        let maxLines = span.max_lines > 0 ? Int(span.max_lines) : style.maxLines
        if maxLines > 0 {
            let lineH = max(style.fontSize * 1.25, NveTypographyEngine.shared.measure(
                text: "Ag", spec: NveTypographySpec(textStyle: style), maxWidth: .infinity
            ).height)
            box.size.height = min(box.height, lineH * CGFloat(maxLines))
        }
        let align = NveTextAlign(rawValue: UInt32(span.text_align)) ?? style.align
        let used = resolved.measure(in: box.size)
        box.origin.x += max(0, box.width - used.width)
            * NveTypographyEngine.alignFraction(align, baseDirection: span.base_direction)
        box.size.width = min(box.width, max(used.width, 1))
        ctx.draw(resolved, in: box)
    }

    /// Paints text through the exact `NveTypographyEngine` CoreText pipeline used by
    /// `NveCoreTextMeasurer` (honoring `fontFamily`, `letterSpacing`, `lineHeight`, `maxLines`,
    /// `textDecoration`, and CSS wrapping modes identically).
    private static func drawText(_ text: String, style: NveTextStyle, in rect: CGRect, into ctx: inout GraphicsContext) {
        guard let textColor = style.color, rect.width > 0, rect.height > 0 else { return }
        let spec = NveTypographySpec(textStyle: style)
        ctx.withCGContext { cg in
            NveTypographyEngine.shared.draw(text: text, spec: spec, color: textColor, in: rect, into: cg)
        }
    }

    /// Draws an image resource read from `scene`, the scene being drawn (never a second borrow).
    private static func drawImage(
        store: NveSceneStore, scene: NveScene, _ image: (resource: UInt32, fit: NveImageFit, tint: NveColor?),
        in rect: CGRect, clip: Path, displayScale: CGFloat, asyncImages: Bool, into ctx: inout GraphicsContext
    ) {
        let targetPx = CGSize(width: rect.width * displayScale, height: rect.height * displayScale)
        guard let decoded = store.decodedImage(
            resource: image.resource, targetSizePx: targetPx, fit: image.fit,
            asyncAllowed: asyncImages, in: scene
        ),
              let placement = NveImagePlacement.compute(
                  destination: rect, imageSize: decoded.naturalSize, fit: image.fit)
        else { return }
        var imageCtx = ctx
        imageCtx.clip(to: clip)
        var swiftImage = Image(decorative: decoded.image, scale: 1)
        if let tint = color(image.tint) {
            swiftImage = swiftImage.renderingMode(.template)
            imageCtx.draw(imageCtx.resolve(swiftImage).tinted(tint), in: placement.drawRect)
        } else {
            imageCtx.draw(swiftImage, in: placement.drawRect)
        }
    }

    private static func drawTextInput(
        _ input: NveTextInputProps, style: NveTextStyle, in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        let baseColor = style.color ?? NveColor(Rgba(packed: 0xFF00_0000))!
        let text: String
        let fill: NveColor
        if !input.value.isEmpty {
            text = input.secure ? String(repeating: "\u{2022}", count: input.value.count) : input.value
            fill = baseColor
        } else if !input.placeholder.isEmpty {
            text = input.placeholder
            fill = NveColor(Rgba(
                r: UInt8(min(255, max(0, Int((baseColor.red * 255).rounded())))),
                g: UInt8(min(255, max(0, Int((baseColor.green * 255).rounded())))),
                b: UInt8(min(255, max(0, Int((baseColor.blue * 255).rounded())))),
                a: UInt8(min(255, max(1, Int((baseColor.alpha * 0.45 * 255).rounded()))))
            )) ?? baseColor
        } else {
            return
        }
        let padX = min(8, rect.width * 0.15)
        let inner = rect.insetBy(dx: padX, dy: 0)
        guard inner.width > 0, inner.height > 0 else { return }
        var spec = NveTypographySpec(textStyle: style)
        if !input.multiline {
            spec.whiteSpace = .noWrap
            spec.maxLines = 1
        }
        let measured = NveTypographyEngine.shared.measure(
            text: text, spec: spec, maxWidth: input.multiline ? inner.width : .infinity
        )
        let dy = !input.multiline && inner.height > measured.height ? (inner.height - measured.height) / 2 : 0
        let drawBox = CGRect(x: inner.minX, y: inner.minY + dy, width: inner.width, height: max(1, inner.height - dy))
        ctx.withCGContext { cg in
            NveTypographyEngine.shared.draw(text: text, spec: spec, color: fill, in: drawBox, into: cg)
        }
    }

}

private extension GraphicsContext.ResolvedImage {
    func tinted(_ color: Color) -> GraphicsContext.ResolvedImage {
        var copy = self
        copy.shading = .color(color)
        return copy
    }
}

// MARK: - SwiftUI `NveSceneCanvasView`

/// SwiftUI `Canvas` over a runtime surface: paints the zero-copy scene, mounts platform editable
/// text inputs inside `.accessibilityElement(children: .contain)`, exposes VoiceOver elements,
/// and routes press / scroll / remote input through the runtime (`hit_test`, `scroll_by`).
public struct NveSceneCanvasView: View {
    @ObservedObject public var controller: NveSurfaceController
    @ObservedObject private var store: NveSceneStore
    public let backgroundColor: Color?

    @Environment(\.displayScale) private var displayScale
    @State private var activeScroll: NodeId?
    @State private var lastDrag: CGPoint?
    /// The current press ran its pointer-DOWN top-layer step (`beginPress`).
    @State private var pressBegan = false
    /// A modal barrier swallowed the current press: no scroll, no activation below.
    @State private var pressSwallowed = false

    public init(controller: NveSurfaceController, backgroundColor: Color? = nil) {
        self.controller = controller
        self.store = controller.store
        self.backgroundColor = backgroundColor
    }

    public var body: some View {
        let layered = store.layeredSceneOverlays(
            includeTextInputs: NvePlatformTextInputSupport.usesNativeOverlays,
            includeSelectableText: NveSelectableTextSupport.usesNativeOverlays
        )
        ZStack(alignment: .topLeading) {
            interactiveCanvas(
                skipTextInputIds: layered.backgroundSkip.inputs,
                skipTextIds: layered.backgroundSkip.texts,
                hasTimeVarying: layered.hasTimeVaryingComponents
            )
            if !layered.hasModalOverlay {
                accessibilityLayer(layered.backgroundAccessibilityLayer)
                if !layered.backgroundSelectableTexts.isEmpty {
                    NveSelectableTextOverlayLayer(items: layered.backgroundSelectableTexts)
                }
                if !layered.backgroundInputs.isEmpty {
                    NveTextInputOverlayLayer(controller: controller, inputs: layered.backgroundInputs)
                }
            }
            if layered.overlayCount > 0 {
                topLayerCanvas(
                    skipTextInputIds: layered.topLayerSkip.inputs,
                    skipTextIds: layered.topLayerSkip.texts,
                    capturesHits: layered.capturesHits,
                    hasTimeVarying: layered.hasTimeVaryingComponents
                )
                accessibilityLayer(layered.topLayerAccessibilityLayer)
                if !layered.topLayerSelectableTexts.isEmpty {
                    NveSelectableTextOverlayLayer(items: layered.topLayerSelectableTexts)
                }
                if !layered.topLayerInputs.isEmpty {
                    NveTextInputOverlayLayer(controller: controller, inputs: layered.topLayerInputs)
                }
            }
        }
        .background(NveWindowInsetsBridge(controller: controller))
        .background(GeometryReader { geo in
            Color.clear
                .onAppear { controller.resize(geo.size, scale: displayScale) }
                .onChange(of: geo.size) { controller.resize($0, scale: displayScale) }
                .onChange(of: displayScale) { controller.resize(geo.size, scale: $0) }
        })
        .nveTvRemoteControls(
            surfaceId: controller.surfaceId,
            onCloseRequest: store.closeRequestTarget != nil ? { controller.forwardCloseKeyPress(CloseRequestKey.goBack) } : nil
        ) { controller.dispatchEvent($0) }
        .nveWatchCrownScroll { dy in
            if let target = store.scrollTarget(at: CGPoint(x: 1, y: 1)) { scroll(target, by: CGVector(dx: 0, dy: dy)) }
        }
        .nveCloseRequestKey { controller.forwardCloseKey(CloseRequestKey.escape, down: $0, repeat: $1) }
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func accessibilityLayer(_ elements: [NveSceneAccessibilityElement]) -> some View {
        ForEach(elements) { elem in
            Color.clear
                .frame(width: elem.frame.width, height: elem.frame.height)
                .position(x: elem.frame.midX, y: elem.frame.midY)
                .allowsHitTesting(false)
                .nveSpatialHoverEffect()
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
        skipTextInputIds: Set<NodeId>, skipTextIds: Set<NodeId>, capturesHits: Bool, hasTimeVarying: Bool
    ) -> some View {
        let imageRev = store.imageRevision, compRev = store.componentRevision, scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (imageRev, compRev, tick)
                NveSceneRenderer.drawTopLayers(
                    store: store, into: &context, viewportSize: size,
                    skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncImages: true
                )
            }.accessibilityHidden(true)
            if capturesHits {
                #if os(tvOS)
                canvas.contentShape(Rectangle())
                #else
                canvas.contentShape(Rectangle()).gesture(sceneDragGesture())
                #endif
            } else {
                canvas.allowsHitTesting(false)
            }
        }
    }

    @ViewBuilder
    private func interactiveCanvas(
        skipTextInputIds: Set<NodeId>, skipTextIds: Set<NodeId>, hasTimeVarying: Bool
    ) -> some View {
        let imageRev = store.imageRevision, compRev = store.componentRevision, scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (imageRev, compRev, tick)
                if let backgroundColor { context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(backgroundColor)) }
                NveSceneRenderer.draw(
                    store: store, into: &context, skipTextInputIds: skipTextInputIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncImages: true
                )
            }.accessibilityHidden(true).contentShape(Rectangle())
            #if os(tvOS)
            canvas.onTapGesture {
                controller.dispatchEvent(NveTvRemoteCommand.select.makeKeyDownEvent(surfaceId: controller.surfaceId))
            }
            #else
            canvas.gesture(sceneDragGesture())
            #endif
        }
    }

    #if !os(tvOS)
    private func sceneDragGesture() -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                if !pressBegan { beginPress(at: value.startLocation) }
                guard !pressSwallowed else { return }
                let dx = value.location.x - value.startLocation.x
                let dy = value.location.y - value.startLocation.y
                if activeScroll == nil && dx * dx + dy * dy >= 16 {
                    activeScroll = store.scrollTarget(at: value.startLocation)
                    lastDrag = value.startLocation
                }
                if let target = activeScroll {
                    let prev = lastDrag ?? value.startLocation
                    lastDrag = value.location
                    scroll(target, by: CGVector(dx: prev.x - value.location.x, dy: prev.y - value.location.y))
                }
            }
            .onEnded { value in
                if !pressBegan { beginPress(at: value.startLocation) }
                defer {
                    activeScroll = nil
                    lastDrag = nil
                    pressBegan = false
                    pressSwallowed = false
                }
                guard activeScroll == nil, !pressSwallowed else { return }
                guard let hit = store.hitTest(at: value.location) else { return }
                press(hit, at: value.location)
            }
    }

    /// Pointer DOWN against the top layer (`TopLayerPolicy.pressOutcome`): every light-dismissed
    /// overlay closes in one batch; a modal barrier swallows the whole press, a non-modal dismiss
    /// lets it through.
    private func beginPress(at point: CGPoint) {
        pressBegan = true
        var dismissed: [NodeId] = []
        let outcome = store.topLayerPress(at: point) { dismissed.append($0) }
        pressSwallowed = outcome.modalBarrier
        if outcome.outcome == .lightDismiss { controller.dispatchClose(nodeIds: dismissed) }
    }
    #endif

    private func scroll(_ node: NodeId, by delta: CGVector) {
        guard let offset = store.scroll(node, by: delta) else { return }
        controller.dispatchEvent(NveEvent(
            surfaceId: controller.surfaceId, nodeId: node.raw, timestampUs: NveEvent.nowUs(), kind: .scroll,
            payload: .scroll(x: Float(offset.x), y: Float(offset.y), contentWidth: 0, contentHeight: 0)))
    }

    private func press(_ node: NodeId, at location: CGPoint) {
        controller.dispatchEvent(NveEvent(
            surfaceId: controller.surfaceId, nodeId: node.raw, timestampUs: NveEvent.nowUs(), kind: .press,
            payload: .point(x: Float(location.x), y: Float(location.y))))
    }

    private func traits(for element: NveSceneAccessibilityElement) -> AccessibilityTraits {
        var result: AccessibilityTraits = []
        if element.isHeading { _ = result.insert(.isHeader) }
        if element.isImage { _ = result.insert(.isImage) }
        if element.role == .link { _ = result.insert(.isLink) }
        if element.isInteractive && !element.isTextField && element.role != .link { _ = result.insert(.isButton) }
        if !element.isInteractive && !element.isImage { _ = result.insert(.isStaticText) }
        return result
    }
}
