import Foundation
import NativeViewDateTextApple
import NativeViewGaugeApple
import NativeViewHost
import NativeViewProgressApple
import NativeViewSvgApple
import NativeViewToggleApple
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// Synchronous, non-escaping context passed to a module leaf adapter during eager lowering.
public struct NvWidgetAdapterContext {
    public let table: TableReader
    public let row: Int
    public let action: NvWidgetActionDescriptor?
    public let foregroundColor: NvWidgetColor?
    public let textStyle: NvWidgetTextStyle
    private let resolveTextFn: (StrSpan) -> String?
    private let resources: NvWidgetResourceLookup

    internal init(
        table: TableReader,
        row: Int,
        action: NvWidgetActionDescriptor?,
        foregroundColor: NvWidgetColor?,
        textStyle: NvWidgetTextStyle,
        resolveText: @escaping (StrSpan) -> String?,
        resources: NvWidgetResourceLookup
    ) {
        self.table = table
        self.row = row
        self.action = action
        self.foregroundColor = foregroundColor
        self.textStyle = textStyle
        self.resolveTextFn = resolveText
        self.resources = resources
    }

    public func text(_ span: StrSpan) -> String? {
        resolveTextFn(span)
    }

    /// Borrows flat resource `id` without copying via `NvWidgetResourceLookup`.
    public func withResourcePayload<R>(
        id: UInt32,
        expectedKind: Key64? = nil,
        _ consume: (UnsafeRawBufferPointer) -> R?
    ) -> R? {
        resources.withPayload(resourceId: id, expectedKind: expectedKind) { _, raw in
            consume(raw)
        }
    }
}

/// Pure `@Sendable` adapter decoding a module table row into an `NvWidgetLeaf`.
public typealias NvWidgetLeafAdapter = @Sendable (NvWidgetAdapterContext) -> NvWidgetLeaf?

/// Eager `SceneReader` -> `Sendable` `NvWidgetScene` lowerer using an immutable adapter map.
///
/// Supplied once at init with zero locks and zero global mutable state.
public struct NvWidgetSceneLowerer: Sendable {
    public let adapters: [UInt64: NvWidgetLeafAdapter]
    internal let orderedAdapterKeys: [UInt64]

    public init(adapters: [UInt64: NvWidgetLeafAdapter] = Self.defaultAdapters()) {
        self.adapters = adapters
        // Deterministic lookup order: toggle first (prunes children), then primitives, then custom keys.
        let builtIn: [UInt64] = [
            NvToggleTables.Toggle.key.value,
            NvSvgTables.Svg.key.value,
            NvGaugeTables.Gauge.key.value,
            NvProgressTables.Progress.key.value,
            NvDateTextTables.DateText.key.value,
        ]
        let extra = adapters.keys.filter { !builtIn.contains($0) }.sorted()
        self.orderedAdapterKeys = builtIn.filter { adapters[$0] != nil } + extra
    }

    /// Default immutable adapter map wiring all 5 Apple module leaves with zero-copy SVG decoding.
    public static func defaultAdapters() -> [UInt64: NvWidgetLeafAdapter] {
        [
            NvToggleTables.Toggle.key.value: { ctx in
                guard let model = NvToggleModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                var toggleAction = ctx.action
                if toggleAction != nil {
                    // WidgetKit interactive toggle always carries explicit `!checked` target polarity.
                    toggleAction?.toggleTargetValue = model.toggledTargetValue
                }
                return .toggle(model, action: toggleAction, tintOverride: ctx.foregroundColor)
            },
            NvSvgTables.Svg.key.value: { ctx in
                guard let model = NvSvgModel.decode(table: ctx.table, row: ctx.row, resourcePayload: { rid, consume in
                    ctx.withResourcePayload(id: rid, expectedKind: NvSvgTables.Svg.pictureResourceKind, consume)
                }) else {
                    return nil
                }
                return .svg(model, tintOverride: ctx.foregroundColor)
            },
            NvGaugeTables.Gauge.key.value: { ctx in
                guard let model = NvGaugeModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                return .gauge(model, tintOverride: ctx.foregroundColor)
            },
            NvProgressTables.Progress.key.value: { ctx in
                guard let model = NvProgressModel.decode(table: ctx.table, row: ctx.row) else {
                    return nil
                }
                return .progress(model, tintOverride: ctx.foregroundColor)
            },
            NvDateTextTables.DateText.key.value: { ctx in
                guard let model = NvDateTextModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                return .dateText(model, textStyle: ctx.textStyle)
            },
        ]
    }

    /// Eagerly lowers `reader` into a self-contained `Sendable` `NvWidgetScene` before the next
    /// `batchRender` / `batchEnd`. Local file images are downsampled once during lowering with
    /// family-bounded dimensions so `View.body` performs zero synchronous disk I/O.
    public func lower<View: SceneViewABI>(
        reader: SceneReader<View>,
        family: NvWidgetFamily,
        resources: NvWidgetResourceLookup = .empty,
        displayScale: Double = 3.0
    ) -> NvWidgetScene {
        let rootIdx = Int(NodeId.root.index)
        guard reader.isLive(rootIdx) else {
            return NvWidgetScene(family: family, root: .empty)
        }

        let tables = ResolvedTables(reader: reader, adapterKeys: orderedAdapterKeys)
        var hoistedLinkURL: URL?
        var thumbnailCache: [String: NvWidgetDecodedThumbnail] = [:]
        let rawRoot = lowerNode(
            reader: reader,
            node: rootIdx,
            family: family,
            parentIsRow: false,
            tables: tables,
            resources: resources,
            displayScale: displayScale,
            hoistedLinkURL: &hoistedLinkURL,
            thumbnailCache: &thumbnailCache
        ) ?? .empty

        // Dynamic Island slots are rendered directly inside their slot geometry without
        // `.containerBackground(for: .widget)` or `.activityBackgroundTint(_:)`, so keep
        // root backgrounds, borders, corner radii, blur surfaces, and padding inline on the root node.
        let (rootBackground, unwrappedRoot): (NvWidgetRootBackground?, NvWidgetNode) =
            family.isDynamicIsland ? (nil, rawRoot) : hoistRootCardBackground(rawRoot)
        let inlineContent = family.isAccessoryInline ? extractInlineContent(from: unwrappedRoot) : nil

        return NvWidgetScene(
            family: family,
            rootBackground: rootBackground,
            widgetURL: family.hoistsLinkToWidgetURL ? hoistedLinkURL : nil,
            inlineContent: inlineContent,
            root: unwrappedRoot
        )
    }

    // MARK: - Recursive Node Lowering

    private func lowerNode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        family: NvWidgetFamily,
        parentIsRow: Bool,
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup,
        displayScale: Double,
        hoistedLinkURL: inout URL?,
        thumbnailCache: inout [String: NvWidgetDecodedThumbnail]
    ) -> NvWidgetNode? {
        guard reader.isLive(node), !isDisplayNone(reader: reader, node: node, layoutTable: tables.layout) else {
            return nil
        }

        var style = readNodeStyle(reader: reader, node: node, tables: tables, resources: resources)
        let action = readAction(reader: reader, node: node, tables: tables, resources: resources)
        let linkUrl = readLinkUrl(reader: reader, node: node, linkTable: tables.link)
        if family.hoistsLinkToWidgetURL, hoistedLinkURL == nil, let linkUrl {
            hoistedLinkURL = linkUrl
        }
        let disabled = readDisabled(reader: reader, node: node, interactionTable: tables.interaction)
        let fgColor = resolveForegroundColor(reader: reader, node: node, tables: tables)
        let textStyle = readTextStyle(reader: reader, node: node, tables: tables, fgColor: fgColor)

        if !family.hoistsLinkToWidgetURL {
            style.linkURL = linkUrl
        }
        style.disabled = disabled

        // 1. Module leaf adapters (`nv.toggle` prunes 100% of fallback descendants unconditionally).
        for key in orderedAdapterKeys {
            guard let table = tables.adapters[key],
                  let row = reader.tableRow(table, forNode: node),
                  let adapter = adapters[key]
            else { continue }
            let ctx = NvWidgetAdapterContext(
                table: table,
                row: row,
                action: action,
                foregroundColor: fgColor,
                textStyle: textStyle,
                resolveText: { reader.text($0) },
                resources: resources
            )
            if let leaf = adapter(ctx) {
                if case .toggle = leaf {
                    // Toggle leaf owns its interactive intent directly.
                    style.action = nil
                } else {
                    style.action = action
                }
                return .leaf(leaf, style: style)
            }
        }

        style.action = action

        // 2. Core `nv.text` leaf (flattening text elements whose literal lives in child `#text` nodes).
        if let textTable = tables.text,
           let row = reader.tableRow(textTable, forNode: node),
           let span = textTable.str(row, NvTables.Text.text),
           let own = reader.text(span)
        {
            var resolved = own
            if resolved.isEmpty {
                collectNestedText(reader: reader, node: node, textTable: textTable, layoutTable: tables.layout, out: &resolved)
            }
            return .text(resolved, textStyle: textStyle, style: style)
        }

        // 3. Core `nv.image` leaf (family-bounded thumbnail pre-decoded during lowering).
        if let imageNode = readImageNode(
            reader: reader,
            node: node,
            family: family,
            tables: tables,
            resources: resources,
            style: style,
            displayScale: displayScale,
            thumbnailCache: &thumbnailCache
        ) {
            return imageNode
        }

        // 4. Collect lowered flow vs `Position::Absolute` children (splicing `Display::Contents`).
        let childRawIds = reader.children(of: node)
        if (childRawIds?.count ?? 0) == 0 {
            if isSeparatorNode(reader: reader, node: node, a11yTable: tables.accessibility) {
                let vertical = isVerticalSeparator(
                    reader: reader,
                    node: node,
                    a11yTable: tables.accessibility,
                    style: style,
                    parentIsRow: parentIsRow
                )
                let thickness = vertical ? (style.size.width ?? 1) : (style.size.height ?? 1)
                return .separator(
                    color: style.background ?? style.borderColor,
                    thickness: max(thickness, 0.5),
                    vertical: vertical,
                    style: style
                )
            }
            if isSpacerNode(style: style, action: action, linkUrl: linkUrl) {
                return .spacer(minLength: style.size.flexBasis ?? style.size.minWidth ?? style.size.minHeight)
            }
            if style.isTransparentWrapper {
                return nil
            }
            return .vStack(alignment: .center, spacing: 0, children: [], overlays: [], style: style)
        }

        let containerLayout = readLayoutContainerProps(reader: reader, node: node, layoutTable: tables.layout)
        var flowChildren: [NvWidgetNode] = []
        var absoluteOverlays: [NvWidgetOverlayItem] = []
        var firstChildIsAbsolute = false
        var liveIndex = 0

        if let childRawIds {
            collectChildren(
                rawIds: childRawIds,
                reader: reader,
                family: family,
                parentIsRow: containerLayout.isRow,
                tables: tables,
                resources: resources,
                displayScale: displayScale,
                hoistedLinkURL: &hoistedLinkURL,
                thumbnailCache: &thumbnailCache,
                flowChildren: &flowChildren,
                absoluteOverlays: &absoluteOverlays,
                firstChildIsAbsolute: &firstChildIsAbsolute,
                liveIndex: &liveIndex
            )
        }

        return buildContainer(
            reader: reader,
            node: node,
            layoutTable: tables.layout,
            layout: containerLayout,
            flowChildren: flowChildren,
            absoluteOverlays: absoluteOverlays,
            firstChildIsAbsolute: firstChildIsAbsolute,
            style: style
        )
    }

    private func collectChildren<View: SceneViewABI>(
        rawIds: UnsafeBufferPointer<UInt32>,
        reader: SceneReader<View>,
        family: NvWidgetFamily,
        parentIsRow: Bool,
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup,
        displayScale: Double,
        hoistedLinkURL: inout URL?,
        thumbnailCache: inout [String: NvWidgetDecodedThumbnail],
        flowChildren: inout [NvWidgetNode],
        absoluteOverlays: inout [NvWidgetOverlayItem],
        firstChildIsAbsolute: inout Bool,
        liveIndex: inout Int
    ) {
        for rawId in rawIds {
            guard let childIdx = reader.index(of: NodeId(raw: rawId)),
                  reader.isLive(childIdx),
                  !isDisplayNone(reader: reader, node: childIdx, layoutTable: tables.layout)
            else { continue }

            // Splice `Display::Contents` fragments directly into the parent stack (matches Rust publisher).
            if isDisplayContents(reader: reader, node: childIdx, layoutTable: tables.layout) {
                if family.hoistsLinkToWidgetURL, hoistedLinkURL == nil,
                   let linkUrl = readLinkUrl(reader: reader, node: childIdx, linkTable: tables.link)
                {
                    hoistedLinkURL = linkUrl
                }
                if let grandChildren = reader.children(of: childIdx) {
                    collectChildren(
                        rawIds: grandChildren,
                        reader: reader,
                        family: family,
                        parentIsRow: parentIsRow,
                        tables: tables,
                        resources: resources,
                        displayScale: displayScale,
                        hoistedLinkURL: &hoistedLinkURL,
                        thumbnailCache: &thumbnailCache,
                        flowChildren: &flowChildren,
                        absoluteOverlays: &absoluteOverlays,
                        firstChildIsAbsolute: &firstChildIsAbsolute,
                        liveIndex: &liveIndex
                    )
                }
                continue
            }

            let isAbs = isAbsolutePositioned(reader: reader, node: childIdx, layoutTable: tables.layout)
            guard let loweredChild = lowerNode(
                reader: reader,
                node: childIdx,
                family: family,
                parentIsRow: parentIsRow,
                tables: tables,
                resources: resources,
                displayScale: displayScale,
                hoistedLinkURL: &hoistedLinkURL,
                thumbnailCache: &thumbnailCache
            ) else { continue }

            if liveIndex == 0 {
                firstChildIsAbsolute = isAbs
            }
            liveIndex += 1

            if isAbs {
                let align = inferAbsoluteAlignment(reader: reader, node: childIdx, layoutTable: tables.layout)
                let insets = readAbsoluteInsets(reader: reader, node: childIdx, layoutTable: tables.layout)
                absoluteOverlays.append(NvWidgetOverlayItem(
                    alignment: align,
                    insets: insets,
                    node: loweredChild
                ))
            } else {
                flowChildren.append(loweredChild)
            }
        }
    }

    private func buildContainer<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?,
        layout: LayoutContainerProps,
        flowChildren: [NvWidgetNode],
        absoluteOverlays: [NvWidgetOverlayItem],
        firstChildIsAbsolute: Bool,
        style: NvWidgetNodeStyle
    ) -> NvWidgetNode {
        let totalChildren = flowChildren.count + absoluteOverlays.count

        // Elide redundant single-child layout wrappers (no overlays, no visual/layout/action/link props).
        if totalChildren == 1 && absoluteOverlays.isEmpty && style.isTransparentWrapper {
            return flowChildren[0]
        }

        // Pure ZStack ONLY when all children are `Position::Absolute` (zero flow children).
        // Containers with `>= 1` flow child + `Position::Absolute` corner badges use `.overlay`
        // so per-badge alignment (`topTrailing`, etc.) and `inset*` offsets are preserved.
        if firstChildIsAbsolute && flowChildren.isEmpty && !absoluteOverlays.isEmpty {
            let zChildren: [NvWidgetNode] = absoluteOverlays.map(\.node)
            let zAlign = inferZStackAlignment(reader: reader, node: node, layoutTable: layoutTable)
            return .zStack(alignment: zAlign, children: zChildren, overlays: [], style: style)
        }

        let spacedFlow = applyJustifyContent(
            children: layout.reverse ? Array(flowChildren.reversed()) : flowChildren,
            justify: layout.justifyContent
        )

        if layout.isRow {
            return .hStack(
                alignment: layout.verticalAlignment,
                spacing: layout.columnGap,
                children: spacedFlow,
                overlays: absoluteOverlays,
                style: style
            )
        }
        return .vStack(
            alignment: layout.horizontalAlignment,
            spacing: layout.rowGap,
            children: spacedFlow,
            overlays: absoluteOverlays,
            style: style
        )
    }

    // MARK: - Root Card Hoisting & AccessoryInline Extraction

    private func hoistRootCardBackground(_ root: NvWidgetNode) -> (NvWidgetRootBackground?, NvWidgetNode) {
        switch root {
        case let .vStack(alignment, spacing, children, overlays, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .vStack(alignment: alignment, spacing: spacing, children: children, overlays: overlays, style: stripped))
        case let .hStack(alignment, spacing, children, overlays, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .hStack(alignment: alignment, spacing: spacing, children: children, overlays: overlays, style: stripped))
        case let .zStack(alignment, children, overlays, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .zStack(alignment: alignment, children: children, overlays: overlays, style: stripped))
        default:
            return (nil, root)
        }
    }

    private func shouldHoistRootStyle(_ style: NvWidgetNodeStyle) -> Bool {
        style.background != nil
            || style.backgroundFill != nil
            || style.glassSurface != nil
            || !style.padding.isZero
            || style.borderWidth > 0
            || style.cornerRadius > 0
    }

    private func extractRootBackground(from style: NvWidgetNodeStyle) -> (NvWidgetRootBackground, NvWidgetNodeStyle) {
        let bg = NvWidgetRootBackground(
            background: style.background,
            backgroundFill: style.backgroundFill,
            glassSurface: style.glassSurface,
            padding: style.padding,
            borderColor: style.borderColor,
            borderWidth: style.borderWidth,
            cornerRadius: style.cornerRadius,
            containerRelativeShape: style.containerRelativeShape
        )
        var stripped = style
        stripped.background = nil
        stripped.backgroundFill = nil
        stripped.glassSurface = nil
        stripped.boxShadows = []
        stripped.padding = .zero
        stripped.borderColor = nil
        stripped.borderWidth = 0
        stripped.cornerRadius = 0
        stripped.containerRelativeShape = false
        return (bg, stripped)
    }

    private func extractInlineContent(from root: NvWidgetNode) -> NvWidgetInlineContent {
        var icon: NvSvgModel?
        var iconTint: NvWidgetColor?
        var text = ""
        var dateText: NvDateTextModel?

        func walk(_ node: NvWidgetNode) {
            if icon != nil && (!text.isEmpty || dateText != nil) { return }
            switch node {
            case .empty, .spacer, .separator, .image:
                break
            case .text(let s, _, _):
                if text.isEmpty && dateText == nil && !s.isEmpty {
                    text = s
                }
            case .leaf(let leaf, _):
                switch leaf {
                case let .svg(model, tintOverride):
                    if icon == nil {
                        icon = model
                        iconTint = tintOverride
                    }
                case let .dateText(model, _):
                    if dateText == nil && text.isEmpty {
                        dateText = model
                    }
                case let .gauge(model, _):
                    if text.isEmpty && dateText == nil {
                        text = !model.valueText.isEmpty ? model.valueText : model.label
                    }
                case let .toggle(model, _, _):
                    if text.isEmpty && dateText == nil {
                        text = model.label
                    }
                case .progress:
                    break
                }
            case let .vStack(_, _, children, overlays, _),
                 let .hStack(_, _, children, overlays, _),
                 let .zStack(_, children, overlays, _):
                for child in children { walk(child) }
                for ov in overlays { walk(ov.node) }
            }
        }
        walk(root)
        return NvWidgetInlineContent(icon: icon, iconTint: iconTint, text: text, dateText: dateText)
    }

    private func collectNestedText<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        textTable: TableReader,
        layoutTable: TableReader?,
        out: inout String,
        depth: Int = 0
    ) {
        guard depth < 8, let kids = reader.children(of: node) else { return }
        for rawId in kids {
            let child = Int(rawId)
            guard reader.isLive(child), !isDisplayNone(reader: reader, node: child, layoutTable: layoutTable) else {
                continue
            }
            if let row = reader.tableRow(textTable, forNode: child),
               let span = textTable.str(row, NvTables.Text.text),
               let s = reader.text(span), !s.isEmpty
            {
                out.append(s)
            }
            collectNestedText(
                reader: reader,
                node: child,
                textTable: textTable,
                layoutTable: layoutTable,
                out: &out,
                depth: depth + 1
            )
        }
    }
}
