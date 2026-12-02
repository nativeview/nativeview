import Foundation
import NveDateTextApple
import NveGaugeApple
import NveHost
import NveProgressApple
import NveSvgApple
import NveToggleApple

/// Synchronous, non-escaping context passed to a module leaf adapter during eager lowering.
public struct NveWidgetAdapterContext {
    public let table: TableReader
    public let row: Int
    public let action: NveWidgetActionDescriptor?
    public let foregroundColor: NveWidgetColor?
    public let textStyle: NveWidgetTextStyle
    private let resolveTextFn: (StrSpan) -> String?
    private let resources: NveWidgetResourceLookup

    internal init(
        table: TableReader,
        row: Int,
        action: NveWidgetActionDescriptor?,
        foregroundColor: NveWidgetColor?,
        textStyle: NveWidgetTextStyle,
        resolveText: @escaping (StrSpan) -> String?,
        resources: NveWidgetResourceLookup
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

    /// Borrows flat resource `id` without copying via `NveWidgetResourceLookup`.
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

/// Pure `@Sendable` adapter decoding a module table row into an `NveWidgetLeaf`.
public typealias NveWidgetLeafAdapter = @Sendable (NveWidgetAdapterContext) -> NveWidgetLeaf?

/// Eager `SceneReader` -> `Sendable` `NveWidgetScene` lowerer using an immutable adapter map.
///
/// Supplied once at init with zero locks and zero global mutable state.
public struct NveWidgetSceneLowerer: Sendable {
    public let adapters: [UInt64: NveWidgetLeafAdapter]
    internal let orderedAdapterKeys: [UInt64]

    public init(adapters: [UInt64: NveWidgetLeafAdapter] = Self.defaultAdapters()) {
        self.adapters = adapters
        // Deterministic lookup order: toggle first (prunes children), then primitives, then custom keys.
        let builtIn: [UInt64] = [
            NveModuleTables.Toggle.key.value,
            NveModuleTables.Svg.key.value,
            NveModuleTables.Gauge.key.value,
            NveModuleTables.Progress.key.value,
            NveModuleTables.DateText.key.value,
        ]
        let extra = adapters.keys.filter { !builtIn.contains($0) }.sorted()
        self.orderedAdapterKeys = builtIn.filter { adapters[$0] != nil } + extra
    }

    /// Default immutable adapter map wiring all 5 Apple module leaves with zero-copy SVG decoding.
    public static func defaultAdapters() -> [UInt64: NveWidgetLeafAdapter] {
        [
            NveModuleTables.Toggle.key.value: { ctx in
                guard let model = NveToggleModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                var toggleAction = ctx.action
                if toggleAction != nil {
                    // WidgetKit interactive toggle always carries explicit `!checked` target polarity.
                    toggleAction?.toggleTargetValue = model.toggledTargetValue
                }
                return .toggle(model, action: toggleAction, tintOverride: ctx.foregroundColor)
            },
            NveModuleTables.Svg.key.value: { ctx in
                guard let model = NveSvgModel.decode(table: ctx.table, row: ctx.row, resourcePayload: { rid, consume in
                    ctx.withResourcePayload(id: rid, expectedKind: NveModuleTables.Svg.pictureResourceKind, consume)
                }) else {
                    return nil
                }
                return .svg(model, tintOverride: ctx.foregroundColor)
            },
            NveModuleTables.Gauge.key.value: { ctx in
                guard let model = NveGaugeModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                return .gauge(model, tintOverride: ctx.foregroundColor)
            },
            NveModuleTables.Progress.key.value: { ctx in
                guard let model = NveProgressModel.decode(table: ctx.table, row: ctx.row) else {
                    return nil
                }
                return .progress(model, tintOverride: ctx.foregroundColor)
            },
            NveModuleTables.DateText.key.value: { ctx in
                guard let model = NveDateTextModel.decode(table: ctx.table, row: ctx.row, resolveText: ctx.text) else {
                    return nil
                }
                return .dateText(model, textStyle: ctx.textStyle)
            },
        ]
    }

    /// Eagerly lowers `reader` into a self-contained `Sendable` `NveWidgetScene` before the next
    /// `batchRender` / `batchEnd`.
    public func lower<View: SceneViewABI>(
        reader: SceneReader<View>,
        family: NveWidgetFamily,
        resources: NveWidgetResourceLookup = .empty
    ) -> NveWidgetScene {
        let rootIdx = Int(NodeId.root.index)
        guard reader.isLive(rootIdx) else {
            return NveWidgetScene(family: family, root: .empty)
        }

        let tables = ResolvedTables(reader: reader, adapterKeys: orderedAdapterKeys)
        var hoistedLinkURL: URL?
        let rawRoot = lowerNode(
            reader: reader,
            node: rootIdx,
            family: family,
            tables: tables,
            resources: resources,
            hoistedLinkURL: &hoistedLinkURL
        ) ?? .empty

        let (rootBackground, unwrappedRoot) = hoistRootCardBackground(rawRoot)
        let inlineContent = family.isAccessoryInline ? extractInlineContent(from: unwrappedRoot) : nil

        return NveWidgetScene(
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
        family: NveWidgetFamily,
        tables: ResolvedTables,
        resources: NveWidgetResourceLookup,
        hoistedLinkURL: inout URL?
    ) -> NveWidgetNode? {
        guard reader.isLive(node), !isDisplayNone(reader: reader, node: node, layoutTable: tables.layout) else {
            return nil
        }

        let style = readNodeStyle(reader: reader, node: node, tables: tables)
        let action = readAction(reader: reader, node: node, tables: tables, resources: resources)
        let linkUrl = readLinkUrl(reader: reader, node: node, linkTable: tables.link)
        if family.hoistsLinkToWidgetURL, hoistedLinkURL == nil, let linkUrl {
            hoistedLinkURL = linkUrl
        }
        let disabled = readDisabled(reader: reader, node: node, interactionTable: tables.interaction)
        let fgColor = resolveForegroundColor(reader: reader, node: node, tables: tables)
        let textStyle = readTextStyle(reader: reader, node: node, tables: tables, fgColor: fgColor)

        // 1. Module leaf adapters (`nve.toggle` prunes 100% of fallback descendants unconditionally).
        for key in orderedAdapterKeys {
            guard let table = tables.adapters[key],
                  let row = reader.tableRow(table, forNode: node),
                  let adapter = adapters[key]
            else { continue }
            let ctx = NveWidgetAdapterContext(
                table: table,
                row: row,
                action: action,
                foregroundColor: fgColor,
                textStyle: textStyle,
                resolveText: { reader.text($0) },
                resources: resources
            )
            if let leaf = adapter(ctx) {
                let leafNode = NveWidgetNode.leaf(leaf, style: style)
                return wrapLinkIfAllowed(leafNode, url: linkUrl, family: family)
            }
        }

        // 2. Core `nve.text` leaf.
        if let textTable = tables.text,
           let row = reader.tableRow(textTable, forNode: node),
           let span = textTable.str(row, NveTables.Text.text),
           let content = reader.text(span)
        {
            let leafNode = NveWidgetNode.text(content, textStyle: textStyle, style: style)
            return wrapActionAndLink(
                leafNode,
                action: action,
                disabled: disabled,
                url: linkUrl,
                family: family
            )
        }

        // 3. Core `nve.image` leaf (pre-downsampled URL/file path only).
        if let imageNode = readImageNode(
            reader: reader,
            node: node,
            tables: tables,
            resources: resources,
            style: style
        ) {
            return wrapActionAndLink(
                imageNode,
                action: action,
                disabled: disabled,
                url: linkUrl,
                family: family
            )
        }

        // 4. Collect lowered flow vs `Position::Absolute` children.
        let childRawIds = reader.children(of: node)
        if (childRawIds?.count ?? 0) == 0 {
            if isSeparatorNode(reader: reader, node: node, a11yTable: tables.accessibility) {
                let vertical = isVerticalSeparator(reader: reader, node: node, a11yTable: tables.accessibility)
                let thickness = vertical ? (style.size.width ?? 1) : (style.size.height ?? 1)
                return .separator(
                    color: style.background ?? style.borderColor,
                    thickness: max(thickness, 0.5),
                    vertical: vertical,
                    style: style
                )
            }
            if isSpacerNode(style: style, action: action, linkUrl: linkUrl) {
                return .spacer(minLength: style.size.minWidth ?? style.size.minHeight)
            }
            if style.isTransparentWrapper && action == nil && linkUrl == nil {
                return nil
            }
            let box = NveWidgetNode.vStack(alignment: .center, spacing: 0, children: [], style: style)
            return wrapActionAndLink(box, action: action, disabled: disabled, url: linkUrl, family: family)
        }

        var flowChildren: [NveWidgetNode] = []
        var absoluteOverlays: [NveWidgetOverlayItem] = []
        var firstChildIsAbsolute = false
        var allAfterFirstAreAbsolute = true
        var liveIndex = 0

        if let childRawIds {
            for rawId in childRawIds {
                guard let childIdx = reader.index(of: NodeId(raw: rawId)) else { continue }
                let isAbs = isAbsolutePositioned(reader: reader, node: childIdx, layoutTable: tables.layout)
                guard let loweredChild = lowerNode(
                    reader: reader,
                    node: childIdx,
                    family: family,
                    tables: tables,
                    resources: resources,
                    hoistedLinkURL: &hoistedLinkURL
                ) else { continue }

                if liveIndex == 0 {
                    firstChildIsAbsolute = isAbs
                } else if !isAbs {
                    allAfterFirstAreAbsolute = false
                }
                liveIndex += 1

                if isAbs {
                    let align = inferAbsoluteAlignment(reader: reader, node: childIdx, layoutTable: tables.layout)
                    absoluteOverlays.append(NveWidgetOverlayItem(alignment: align, node: loweredChild))
                } else {
                    flowChildren.append(loweredChild)
                }
            }
        }

        let containerNode = buildContainer(
            reader: reader,
            node: node,
            layoutTable: tables.layout,
            flowChildren: flowChildren,
            absoluteOverlays: absoluteOverlays,
            firstChildIsAbsolute: firstChildIsAbsolute,
            allAfterFirstAreAbsolute: allAfterFirstAreAbsolute,
            style: style,
            hasActionOrLink: action != nil || (!family.hoistsLinkToWidgetURL && linkUrl != nil)
        )
        return wrapActionAndLink(
            containerNode,
            action: action,
            disabled: disabled,
            url: linkUrl,
            family: family
        )
    }

    private func buildContainer<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?,
        flowChildren: [NveWidgetNode],
        absoluteOverlays: [NveWidgetOverlayItem],
        firstChildIsAbsolute: Bool,
        allAfterFirstAreAbsolute: Bool,
        style: NveWidgetNodeStyle,
        hasActionOrLink: Bool
    ) -> NveWidgetNode {
        let totalChildren = flowChildren.count + absoluteOverlays.count

        // Elide redundant single-child layout wrappers (no overlays, no visual/layout/action/link props).
        if totalChildren == 1 && absoluteOverlays.isEmpty && style.isTransparentWrapper && !hasActionOrLink {
            return flowChildren[0]
        }

        // Pure ZStack: `>= 2` children where all children after index 0 are `Position::Absolute`
        // (or all children are `Position::Absolute`).
        if !absoluteOverlays.isEmpty && (allAfterFirstAreAbsolute || (firstChildIsAbsolute && flowChildren.isEmpty)) {
            let zChildren: [NveWidgetNode] = flowChildren + absoluteOverlays.map(\.node)
            let zAlign = inferZStackAlignment(reader: reader, node: node, layoutTable: layoutTable)
            return .zStack(alignment: zAlign, children: zChildren, style: style)
        }

        let layout = readLayoutContainerProps(reader: reader, node: node, layoutTable: layoutTable)
        let spacedFlow = applyJustifyContent(
            children: layout.reverse ? Array(flowChildren.reversed()) : flowChildren,
            justify: layout.justifyContent
        )

        let primaryStyle = absoluteOverlays.isEmpty ? style : .empty
        let baseStack: NveWidgetNode
        if layout.isRow {
            baseStack = .hStack(
                alignment: layout.verticalAlignment,
                spacing: layout.columnGap,
                children: spacedFlow,
                style: primaryStyle
            )
        } else {
            baseStack = .vStack(
                alignment: layout.horizontalAlignment,
                spacing: layout.rowGap,
                children: spacedFlow,
                style: primaryStyle
            )
        }

        // Mixed flow + `Position::Absolute` corner badges -> `.overlay(alignment:)` on primary stack.
        if !absoluteOverlays.isEmpty {
            return .overlay(base: baseStack, overlays: absoluteOverlays, style: style)
        }
        return baseStack
    }

    private func wrapActionAndLink(
        _ node: NveWidgetNode,
        action: NveWidgetActionDescriptor?,
        disabled: Bool,
        url: URL?,
        family: NveWidgetFamily
    ) -> NveWidgetNode {
        var result = node
        if let action {
            result = .button(action: action, disabled: disabled, child: result, style: .empty)
        }
        return wrapLinkIfAllowed(result, url: url, family: family)
    }

    private func wrapLinkIfAllowed(
        _ node: NveWidgetNode,
        url: URL?,
        family: NveWidgetFamily
    ) -> NveWidgetNode {
        guard !family.hoistsLinkToWidgetURL, let url else { return node }
        return .link(url: url, child: node, style: .empty)
    }

    // MARK: - Root Card Hoisting & AccessoryInline Extraction

    private func hoistRootCardBackground(_ root: NveWidgetNode) -> (NveWidgetRootBackground?, NveWidgetNode) {
        switch root {
        case let .vStack(alignment, spacing, children, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .vStack(alignment: alignment, spacing: spacing, children: children, style: stripped))
        case let .hStack(alignment, spacing, children, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .hStack(alignment: alignment, spacing: spacing, children: children, style: stripped))
        case let .zStack(alignment, children, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .zStack(alignment: alignment, children: children, style: stripped))
        case let .overlay(base, overlays, style) where shouldHoistRootStyle(style):
            let (bg, stripped) = extractRootBackground(from: style)
            return (bg, .overlay(base: base, overlays: overlays, style: stripped))
        default:
            return (nil, root)
        }
    }

    private func shouldHoistRootStyle(_ style: NveWidgetNodeStyle) -> Bool {
        style.background != nil || !style.padding.isZero || style.borderWidth > 0 || style.cornerRadius > 0
    }

    private func extractRootBackground(from style: NveWidgetNodeStyle) -> (NveWidgetRootBackground, NveWidgetNodeStyle) {
        let bg = NveWidgetRootBackground(
            background: style.background,
            padding: style.padding,
            borderColor: style.borderColor,
            borderWidth: style.borderWidth,
            cornerRadius: style.cornerRadius,
            containerRelativeShape: style.containerRelativeShape
        )
        var stripped = style
        stripped.background = nil
        stripped.padding = .zero
        stripped.borderColor = nil
        stripped.borderWidth = 0
        stripped.cornerRadius = 0
        stripped.containerRelativeShape = false
        return (bg, stripped)
    }

    private func extractInlineContent(from root: NveWidgetNode) -> NveWidgetInlineContent {
        var icon: NveSvgModel?
        var iconTint: NveWidgetColor?
        var text = ""
        var dateText: NveDateTextModel?

        func walk(_ node: NveWidgetNode) {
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
            case .vStack(_, _, let children, _), .hStack(_, _, let children, _), .zStack(_, let children, _):
                for child in children { walk(child) }
            case .overlay(let base, let overlays, _):
                walk(base)
                for ov in overlays { walk(ov.node) }
            case .link(_, let child, _), .button(_, _, let child, _):
                walk(child)
            }
        }
        walk(root)
        return NveWidgetInlineContent(icon: icon, iconTint: iconTint, text: text, dateText: dateText)
    }
}
