import Foundation
import NveAdaptivePaintApple
import NveHost
import NveImageApple
import NveMediaFit
#if canImport(CoreGraphics)
import CoreGraphics
#endif

extension NveWidgetSceneLowerer {
    internal struct ResolvedTables {
        let layout: TableReader?
        let visual: TableReader?
        let typography: TableReader?
        let text: TableReader?
        let link: TableReader?
        let image: TableReader?
        let interaction: TableReader?
        let accessibility: TableReader?
        let adaptivePaint: TableReader?
        let widgetStyle: TableReader?
        let widgetAction: TableReader?
        let adapters: [UInt64: TableReader]

        init<View: SceneViewABI>(reader: SceneReader<View>, adapterKeys: [UInt64]) {
            self.layout = reader.table(key: NveTables.Layout.key)
            self.visual = reader.table(key: NveTables.Visual.key)
            self.typography = reader.table(key: NveTables.Typography.key)
            self.text = reader.table(key: NveTables.Text.key)
            self.link = reader.table(key: NveTables.Link.key)
            self.image = reader.table(key: NveImageTables.Image.key)
            self.interaction = reader.table(key: NveTables.Interaction.key)
            self.accessibility = reader.table(key: NveTables.Accessibility.key)
            self.adaptivePaint = reader.table(key: NveAdaptivePaintTables.AdaptivePaint.key)
            self.widgetStyle = reader.table(key: NveWidgetsTables.WidgetStyle.key)
            self.widgetAction = reader.table(key: NveWidgetsTables.WidgetAction.key)
            var resolved: [UInt64: TableReader] = [:]
            for k in adapterKeys {
                if let t = reader.table(key: Key64(k)) {
                    resolved[k] = t
                }
            }
            self.adapters = resolved
        }
    }

    internal struct LayoutContainerProps {
        let isRow: Bool
        let reverse: Bool
        let rowGap: Float
        let columnGap: Float
        let justifyContent: NveJustifyContent
        let horizontalAlignment: NveWidgetHorizontalAlignment
        let verticalAlignment: NveWidgetVerticalAlignment
    }

    internal func isDisplayNone<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        if UInt32(reader.facts.boxKindsAt(UInt32(node))) == nveBoxKindNone {
            return true
        }
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NveTables.Layout.display),
              let disp = NveDisplay(rawValue: raw)
        else { return false }
        return disp == .none_
    }

    internal func isDisplayContents<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        if UInt32(reader.facts.boxKindsAt(UInt32(node))) == nveBoxKindContents {
            return true
        }
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NveTables.Layout.display),
              let disp = NveDisplay(rawValue: raw)
        else { return false }
        return disp == .contents
    }

    internal func isAbsolutePositioned<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NveTables.Layout.position),
              let pos = NvePosition(rawValue: raw)
        else { return false }
        return pos == .absolute
    }

    internal func inferAbsoluteAlignment<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> NveWidgetAlignment {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .topTrailing
        }
        let hasTop = layoutTable.length(row, NveTables.Layout.insetTop).map { $0.unit != .auto } ?? false
        let hasBottom = layoutTable.length(row, NveTables.Layout.insetBottom).map { $0.unit != .auto } ?? false
        let hasLeft = layoutTable.length(row, NveTables.Layout.insetLeft).map { $0.unit != .auto } ?? false
        let hasRight = layoutTable.length(row, NveTables.Layout.insetRight).map { $0.unit != .auto } ?? false

        switch (hasTop, hasBottom, hasLeft, hasRight) {
        case (true, false, true, false): return .topLeading
        case (true, false, false, true): return .topTrailing
        case (false, true, true, false): return .bottomLeading
        case (false, true, false, true): return .bottomTrailing
        case (true, false, false, false): return .top
        case (false, true, false, false): return .bottom
        case (false, false, true, false): return .leading
        case (false, false, false, true): return .trailing
        case (false, false, false, false): return .center
        default: return .topTrailing
        }
    }

    internal func readAbsoluteInsets<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> NveWidgetEdgeInsets {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .zero
        }
        return NveWidgetEdgeInsets(
            top: max(0, pointsValue(layoutTable.length(row, NveTables.Layout.insetTop)) ?? 0),
            leading: max(0, pointsValue(layoutTable.length(row, NveTables.Layout.insetLeft)) ?? 0),
            bottom: max(0, pointsValue(layoutTable.length(row, NveTables.Layout.insetBottom)) ?? 0),
            trailing: max(0, pointsValue(layoutTable.length(row, NveTables.Layout.insetRight)) ?? 0)
        )
    }

    internal func inferZStackAlignment<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> NveWidgetAlignment {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .center
        }
        let justify = layoutTable.enumValue(row, NveTables.Layout.justifyContent)
            .flatMap(NveJustifyContent.init(rawValue:)) ?? .flexStart
        let align = layoutTable.enumValue(row, NveTables.Layout.alignItems)
            .flatMap(NveAlignItems.init(rawValue:)) ?? .stretch
        if justify == .center && align == .center { return .center }
        if justify == .flexStart && align == .flexStart { return .topLeading }
        if justify == .flexEnd && align == .flexEnd { return .bottomTrailing }
        return .center
    }

    internal func readLayoutContainerProps<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> LayoutContainerProps {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return LayoutContainerProps(
                isRow: false,
                reverse: false,
                rowGap: 0,
                columnGap: 0,
                justifyContent: .flexStart,
                horizontalAlignment: .leading,
                verticalAlignment: .center
            )
        }
        let dir = layoutTable.enumValue(row, NveTables.Layout.flexDirection)
            .flatMap(NveFlexDirection.init(rawValue:)) ?? .column
        let isRow = (dir == .row || dir == .rowReverse)
        let reverse = (dir == .rowReverse || dir == .columnReverse)
        let rowGap = pointsValue(layoutTable.length(row, NveTables.Layout.rowGap)) ?? 0
        let colGap = pointsValue(layoutTable.length(row, NveTables.Layout.columnGap)) ?? 0
        let justify = layoutTable.enumValue(row, NveTables.Layout.justifyContent)
            .flatMap(NveJustifyContent.init(rawValue:)) ?? .flexStart
        let alignItems = layoutTable.enumValue(row, NveTables.Layout.alignItems)
            .flatMap(NveAlignItems.init(rawValue:)) ?? .stretch

        let hAlign: NveWidgetHorizontalAlignment
        switch alignItems {
        case .center: hAlign = .center
        case .flexEnd: hAlign = .trailing
        default: hAlign = .leading
        }
        let vAlign: NveWidgetVerticalAlignment
        switch alignItems {
        case .flexStart: vAlign = .top
        case .flexEnd: vAlign = .bottom
        case .baseline: vAlign = .firstTextBaseline
        default: vAlign = .center
        }
        return LayoutContainerProps(
            isRow: isRow,
            reverse: reverse,
            rowGap: max(0, rowGap),
            columnGap: max(0, colGap),
            justifyContent: justify,
            horizontalAlignment: hAlign,
            verticalAlignment: vAlign
        )
    }

    internal func applyJustifyContent(
        children: [NveWidgetNode],
        justify: NveJustifyContent
    ) -> [NveWidgetNode] {
        guard !children.isEmpty else { return [] }
        switch justify {
        case .spaceBetween where children.count >= 2:
            var out: [NveWidgetNode] = []
            out.reserveCapacity(children.count * 2 - 1)
            for (idx, child) in children.enumerated() {
                if idx > 0 { out.append(.spacer(minLength: nil)) }
                out.append(child)
            }
            return out
        case .center:
            return [.spacer(minLength: 0)] + children + [.spacer(minLength: 0)]
        case .flexEnd:
            return [.spacer(minLength: 0)] + children
        default:
            return children
        }
    }

    internal func readNodeStyle<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables
    ) -> NveWidgetNodeStyle {
        var style = NveWidgetNodeStyle()

        let adaptiveRow = tables.adaptivePaint.flatMap { reader.tableRow($0, forNode: node) }
        let hasAdaptiveRow = adaptiveRow != nil
        let bgSys = adaptiveRow.flatMap { tables.adaptivePaint?.enumValue($0, NveAdaptivePaintTables.AdaptivePaint.bgSystem) }
            .flatMap(NveSystemColor.init(rawValue:))
        let borderSys = adaptiveRow.flatMap { tables.adaptivePaint?.enumValue($0, NveAdaptivePaintTables.AdaptivePaint.borderSystem) }
            .flatMap(NveSystemColor.init(rawValue:))
        let darkBg = adaptiveRow.flatMap { tables.adaptivePaint?.color($0, NveAdaptivePaintTables.AdaptivePaint.darkBg) }
        let darkBorder = adaptiveRow.flatMap { tables.adaptivePaint?.color($0, NveAdaptivePaintTables.AdaptivePaint.darkBorder) }

        if let visual = tables.visual, let row = reader.tableRow(visual, forNode: node) {
            let lightBg = visual.color(row, NveTables.Visual.background).flatMap { $0.a > 0 ? $0 : nil }
            let lightBorder = visual.color(row, NveTables.Visual.borderColor).flatMap { $0.a > 0 ? $0 : nil }
            style.background = NveWidgetColor.resolve(
                system: bgSys,
                light: lightBg,
                dark: darkBg,
                allowStockLightFallback: !hasAdaptiveRow
            )
            style.borderColor = NveWidgetColor.resolve(
                system: borderSys,
                light: lightBorder,
                dark: darkBorder,
                allowStockLightFallback: !hasAdaptiveRow
            )
            style.borderWidth = max(0, visual.f32(row, NveTables.Visual.borderWidth) ?? 0)
            style.cornerRadius = max(0, visual.f32(row, NveTables.Visual.borderRadius) ?? 0)
            let rawOpacity = visual.f32(row, NveTables.Visual.opacity) ?? 1
            style.opacity = rawOpacity.isFinite ? min(max(rawOpacity, 0), 1) : 1
            if let rawVis = visual.enumValue(row, NveTables.Visual.visibility),
               NveVisibility(rawValue: rawVis) == .hidden
            {
                style.opacity = 0
            }
        } else if hasAdaptiveRow {
            style.background = NveWidgetColor.resolve(system: bgSys, light: nil, dark: darkBg)
            style.borderColor = NveWidgetColor.resolve(system: borderSys, light: nil, dark: darkBorder)
        }

        if let layout = tables.layout, let row = reader.tableRow(layout, forNode: node) {
            style.padding = NveWidgetEdgeInsets(
                top: max(0, pointsValue(layout.length(row, NveTables.Layout.paddingTop)) ?? 0),
                leading: max(0, pointsValue(layout.length(row, NveTables.Layout.paddingLeft)) ?? 0),
                bottom: max(0, pointsValue(layout.length(row, NveTables.Layout.paddingBottom)) ?? 0),
                trailing: max(0, pointsValue(layout.length(row, NveTables.Layout.paddingRight)) ?? 0)
            )
            style.margin = NveWidgetEdgeInsets(
                top: pointsValue(layout.length(row, NveTables.Layout.marginTop)) ?? 0,
                leading: pointsValue(layout.length(row, NveTables.Layout.marginLeft)) ?? 0,
                bottom: pointsValue(layout.length(row, NveTables.Layout.marginBottom)) ?? 0,
                trailing: pointsValue(layout.length(row, NveTables.Layout.marginRight)) ?? 0
            )
            let wLen = layout.length(row, NveTables.Layout.width)
            let hLen = layout.length(row, NveTables.Layout.height)
            style.size = NveWidgetSizeConstraint(
                width: pointsValue(wLen),
                height: pointsValue(hLen),
                minWidth: pointsValue(layout.length(row, NveTables.Layout.minWidth)),
                minHeight: pointsValue(layout.length(row, NveTables.Layout.minHeight)),
                maxWidth: pointsValue(layout.length(row, NveTables.Layout.maxWidth)),
                maxHeight: pointsValue(layout.length(row, NveTables.Layout.maxHeight)),
                fillWidth: isFullPercent(wLen),
                fillHeight: isFullPercent(hLen),
                flexGrow: max(0, layout.f32(row, NveTables.Layout.flexGrow) ?? 0),
                flexBasis: pointsValue(layout.length(row, NveTables.Layout.flexBasis)),
                aspectRatio: layout.f32(row, NveTables.Layout.aspectRatio).flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
            )
        }

        if let ws = tables.widgetStyle, let row = reader.tableRow(ws, forNode: node) {
            let flags = ws.u32(row, NveWidgetsTables.WidgetStyle.styleFlags) ?? 0
            style.accentable = (flags & NveWidgetStyleFlags.accentable) != 0
            style.privacySensitive = (flags & NveWidgetStyleFlags.privacySensitive) != 0
            style.containerRelativeShape = (flags & NveWidgetStyleFlags.containerRelativeShape) != 0
            if let rawMode = ws.enumValue(row, NveWidgetsTables.WidgetStyle.imageAccentMode),
               let mode = NveWidgetsTables.Values.ImageAccentMode(rawValue: rawMode)
            {
                style.imageAccentMode = mode
            }
        }

        if let a11y = tables.accessibility, let row = reader.tableRow(a11y, forNode: node),
           let span = a11y.str(row, NveTables.Accessibility.label),
           let label = reader.text(span), !label.isEmpty
        {
            style.accessibilityLabel = label
        }

        return style
    }

    internal func resolveForegroundColor<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables
    ) -> NveWidgetColor? {
        var lightColor: Rgba?
        var colorOwnerNode: Int = node
        if let typo = tables.typography,
           let colorRow = reader.inheritedRow(typo, forNode: node, field: NveTables.Typography.color)
        {
            lightColor = typo.color(colorRow, NveTables.Typography.color)
            if let rawOwner = typo.owner(colorRow), let ownerIdx = reader.index(of: NodeId(raw: rawOwner)) {
                colorOwnerNode = ownerIdx
            }
        }

        // Check `AdaptivePaint` on `node` first; when absent or lacking foreground overrides,
        // inspect the exact ancestor node owning the inherited `Typography.color` row so
        // parent `SystemColor::OnAccent` and `AdaptiveColor::Dynamic` flow into child text.
        let ownRow = tables.adaptivePaint.flatMap { reader.tableRow($0, forNode: node) }
        var fgSys = ownRow.flatMap { tables.adaptivePaint?.enumValue($0, NveAdaptivePaintTables.AdaptivePaint.fgSystem) }
            .flatMap(NveSystemColor.init(rawValue:))
        var darkFg = ownRow.flatMap { tables.adaptivePaint?.color($0, NveAdaptivePaintTables.AdaptivePaint.darkFg) }
        var hasAdaptiveFgRow = ownRow != nil

        let ownHasExplicitFg = (fgSys != nil && fgSys != .none_) || darkFg != nil
        if !ownHasExplicitFg && colorOwnerNode != node,
           let ownerRow = tables.adaptivePaint.flatMap({ reader.tableRow($0, forNode: colorOwnerNode) })
        {
            fgSys = tables.adaptivePaint?.enumValue(ownerRow, NveAdaptivePaintTables.AdaptivePaint.fgSystem)
                .flatMap(NveSystemColor.init(rawValue:))
            darkFg = tables.adaptivePaint?.color(ownerRow, NveAdaptivePaintTables.AdaptivePaint.darkFg)
            hasAdaptiveFgRow = true
        }

        return NveWidgetColor.resolve(
            system: fgSys,
            light: lightColor,
            dark: darkFg,
            allowStockLightFallback: !hasAdaptiveFgRow,
            isForeground: true
        )
    }

    internal func readTextStyle<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables,
        fgColor: NveWidgetColor?
    ) -> NveWidgetTextStyle {
        var out = NveWidgetTextStyle(color: fgColor)
        guard let typo = tables.typography else { return out }
        reader.forEachInheritedRow(typo, fromNode: node) { row, freshMask in
            if (freshMask & NveTables.Typography.fontSize.explicitMask) != 0,
               let size = typo.f32(row, NveTables.Typography.fontSize), size.isFinite, size > 0
            {
                out.fontSize = size
            }
            if (freshMask & NveTables.Typography.fontWeight.explicitMask) != 0,
               let weight = typo.u32(row, NveTables.Typography.fontWeight)
            {
                out.fontWeight = UInt16(min(weight, 1000))
            }
            if (freshMask & NveTables.Typography.fontStyle.explicitMask) != 0,
               let rawStyle = typo.enumValue(row, NveTables.Typography.fontStyle),
               let fs = NveFontStyle(rawValue: rawStyle)
            {
                out.italic = (fs == .italic || fs == .oblique)
            }
            if (freshMask & NveTables.Typography.maxLines.explicitMask) != 0,
               let lines = typo.u32(row, NveTables.Typography.maxLines), lines > 0
            {
                out.maxLines = Int(lines)
            }
            if (freshMask & NveTables.Typography.textAlign.explicitMask) != 0,
               let rawAlign = typo.enumValue(row, NveTables.Typography.textAlign),
               let align = NveTextAlign(rawValue: rawAlign)
            {
                out.textAlign = align
            }
            if (freshMask & NveTables.Typography.textDecoration.explicitMask) != 0,
               let dec = typo.u32(row, NveTables.Typography.textDecoration)
            {
                out.underline = (dec & NveTextDecoration.underline) != 0
                out.strikethrough = (dec & NveTextDecoration.lineThrough) != 0
            }
        }
        return out
    }

    internal func readAction<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables,
        resources: NveWidgetResourceLookup
    ) -> NveWidgetActionDescriptor? {
        guard let actionTable = tables.widgetAction,
              let row = reader.tableRow(actionTable, forNode: node),
              let actionId = actionTable.u64(row, NveWidgetsTables.WidgetAction.actionId),
              let schemaHash = actionTable.u64(row, NveWidgetsTables.WidgetAction.actionSchemaHash)
        else { return nil }
        guard let rawCodec = actionTable.enumValue(row, NveWidgetsTables.WidgetAction.codec),
              let codec = NveWidgetsTables.Values.WidgetActionCodec(rawValue: rawCodec)
        else { return nil }
        let flags = actionTable.u32(row, NveWidgetsTables.WidgetAction.actionFlags) ?? 0
        let route = actionTable.str(row, NveWidgetsTables.WidgetAction.route).flatMap { reader.text($0) } ?? ""
        let payloadId = actionTable.resource(row, NveWidgetsTables.WidgetAction.payload) ?? 0
        let payloadB64: String
        if payloadId != 0 {
            guard let encoded = resources.withPayload(
                resourceId: payloadId,
                expectedKind: NveWidgetsTables.WidgetAction.payloadResourceKind,
                { _, raw in NveWidgetActionPayloadCodec.decodeCanonicalBase64(raw) }
            ) else {
                return nil
            }
            payloadB64 = encoded
        } else {
            payloadB64 = ""
        }
        return NveWidgetActionDescriptor(
            actionId: actionId,
            schemaHash: schemaHash,
            flags: flags,
            codec: codec,
            route: route,
            payloadB64: payloadB64
        )
    }

    internal func readLinkUrl<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        linkTable: TableReader?
    ) -> URL? {
        guard let linkTable, let row = reader.tableRow(linkTable, forNode: node),
              let span = linkTable.str(row, NveTables.Link.href),
              let href = reader.text(span), !href.isEmpty
        else { return nil }
        return URL(string: href)
    }

    internal func readImageNode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        family: NveWidgetFamily,
        tables: ResolvedTables,
        resources: NveWidgetResourceLookup,
        style: NveWidgetNodeStyle,
        displayScale: Double,
        thumbnailCache: inout [String: NveWidgetDecodedThumbnail]
    ) -> NveWidgetNode? {
        guard let imgTable = tables.image, let row = reader.tableRow(imgTable, forNode: node),
              let srcId = imgTable.resource(row, NveImageTables.Image.src), srcId != 0
        else { return nil }
        guard let url = resources.withPayload(
            resourceId: srcId,
            expectedKind: NveImageTables.Image.srcResourceKind,
            { _, raw in NveImageSource.decodeNonDataUrl(raw) }
        ), !url.isEmpty else {
            return nil
        }
        let alt = imgTable.str(row, NveImageTables.Image.alt).flatMap { reader.text($0) } ?? ""
        let fit = imgTable.enumValue(row, NveImageTables.Image.fit)
            .flatMap(NveMediaFit.NveImageFit.init(rawValue:)) ?? .cover
        let tint = imgTable.color(row, NveImageTables.Image.tint).map { NveWidgetColor.fixed($0) }
        let iw = imgTable.u32(row, NveImageTables.Image.intrinsicWidth).map(Int.init)
        let ih = imgTable.u32(row, NveImageTables.Image.intrinsicHeight).map(Int.init)

        var thumbnail: NveWidgetDecodedThumbnail?
        #if canImport(SwiftUI) && canImport(ImageIO) && canImport(CoreGraphics)
        if let fileURL = NveWidgetImageDownsampler.resolveLocalFileURL(url) {
            let targetSize = NveWidgetImageDownsampler.resolveTargetSizePt(
                size: style.size,
                intrinsicWidth: iw,
                intrinsicHeight: ih,
                family: family
            )
            let scale = CGFloat(displayScale.isFinite && displayScale >= 1 ? min(displayScale, 4) : 1)
            let maxPx = NveWidgetImageDownsampler.boundedMaxPixel(targetSizePt: targetSize, scale: scale)
            let cacheKey = "\(fileURL.path)#\(maxPx)"
            if let cached = thumbnailCache[cacheKey] {
                thumbnail = cached
            } else if let cgImage = NveWidgetImageDownsampler.downsample(
                fileURL: fileURL,
                targetSizePt: targetSize,
                scale: scale
            ) {
                let decoded = NveWidgetDecodedThumbnail(
                    cgImage: cgImage,
                    scale: Double(scale),
                    maxPixel: maxPx
                )
                thumbnailCache[cacheKey] = decoded
                thumbnail = decoded
            }
        }
        #endif

        return .image(
            NveWidgetImageModel(
                sourceUrl: url,
                alt: alt,
                fit: fit,
                tint: tint,
                intrinsicWidth: iw,
                intrinsicHeight: ih,
                predecodedThumbnail: thumbnail
            ),
            style: style
        )
    }

    internal func readDisabled<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        interactionTable: TableReader?
    ) -> Bool {
        guard let interactionTable, let row = reader.tableRow(interactionTable, forNode: node) else {
            return false
        }
        return interactionTable.bool(row, NveTables.Interaction.disabled) ?? false
    }

    internal func isSeparatorNode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        a11yTable: TableReader?
    ) -> Bool {
        guard let a11yTable, let row = reader.tableRow(a11yTable, forNode: node),
              let raw = a11yTable.enumValue(row, NveTables.Accessibility.role)
        else { return false }
        return NveAriaRole(rawValue: raw) == .separator
    }

    internal func isVerticalSeparator<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        a11yTable: TableReader?,
        style: NveWidgetNodeStyle,
        parentIsRow: Bool
    ) -> Bool {
        if let a11yTable, let row = reader.tableRow(a11yTable, forNode: node),
           let raw = a11yTable.enumValue(row, NveTables.Accessibility.orientation),
           let orientation = NveAriaOrientation(rawValue: raw)
        {
            return orientation == .vertical
        }
        if let w = style.size.width, w <= 4, style.size.height == nil {
            return true
        }
        if let h = style.size.height, h <= 4, style.size.width == nil {
            return false
        }
        return parentIsRow
    }

    internal func isSpacerNode(
        style: NveWidgetNodeStyle,
        action: NveWidgetActionDescriptor?,
        linkUrl: URL?
    ) -> Bool {
        style.size.flexGrow > 0
            && style.background == nil
            && style.borderWidth <= 0
            && action == nil
            && linkUrl == nil
    }

    private func pointsValue(_ len: LengthValue?) -> Float? {
        guard let len, len.unit == .points, len.value.isFinite else { return nil }
        return len.value
    }

    private func isFullPercent(_ len: LengthValue?) -> Bool {
        guard let len, len.unit == .percent, len.value.isFinite else { return false }
        return len.value >= 99.5
    }
}
