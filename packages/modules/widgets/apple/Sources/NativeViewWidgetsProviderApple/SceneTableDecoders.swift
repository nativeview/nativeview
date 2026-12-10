import Foundation
import NativeViewAdaptivePaintApple
import NativeViewBlurApple
import NativeViewHost
import NativeViewImageApple
import NativeViewLinkingTables
import NativeViewMediaFit
#if canImport(CoreGraphics)
import CoreGraphics
#endif

extension NvWidgetSceneLowerer {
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
        let transform: TableReader?
        let blurSurface: TableReader?
        let widgetStyle: TableReader?
        let widgetAction: TableReader?
        let adapters: [UInt64: TableReader]

        init<View: SceneViewABI>(reader: SceneReader<View>, adapterKeys: [UInt64]) {
            self.layout = reader.table(key: NvTables.Layout.key)
            self.visual = reader.table(key: NvTables.Visual.key)
            self.typography = reader.table(key: NvTables.Typography.key)
            self.text = reader.table(key: NvTables.Text.key)
            self.link = reader.table(key: NvLinkingTables.Link.key)
            self.image = reader.table(key: NvImageTables.Image.key)
            self.interaction = reader.table(key: NvTables.Interaction.key)
            self.accessibility = reader.table(key: NvTables.Accessibility.key)
            self.adaptivePaint = reader.table(key: NvAdaptivePaintTables.AdaptivePaint.key)
            self.transform = reader.table(key: NvTables.Transform.key)
            self.blurSurface = reader.table(key: NvBlurTables.BlurSurface.key)
            self.widgetStyle = reader.table(key: NvWidgetsTables.WidgetStyle.key)
            self.widgetAction = reader.table(key: NvWidgetsTables.WidgetAction.key)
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
        let justifyContent: NvJustifyContent
        let horizontalAlignment: NvWidgetHorizontalAlignment
        let verticalAlignment: NvWidgetVerticalAlignment
    }

    internal func isDisplayNone<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        if UInt32(reader.facts.boxKindsAt(UInt32(node))) == nvBoxKindNone {
            return true
        }
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NvTables.Layout.display),
              let disp = NvDisplay(rawValue: raw)
        else { return false }
        return disp == .none_
    }

    internal func isDisplayContents<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        if UInt32(reader.facts.boxKindsAt(UInt32(node))) == nvBoxKindContents {
            return true
        }
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NvTables.Layout.display),
              let disp = NvDisplay(rawValue: raw)
        else { return false }
        return disp == .contents
    }

    internal func isAbsolutePositioned<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> Bool {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node),
              let raw = layoutTable.enumValue(row, NvTables.Layout.position),
              let pos = NvPosition(rawValue: raw)
        else { return false }
        return pos == .absolute
    }

    internal func inferAbsoluteAlignment<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> NvWidgetAlignment {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .topTrailing
        }
        let hasTop = layoutTable.length(row, NvTables.Layout.insetTop).map { $0.unit != .auto } ?? false
        let hasBottom = layoutTable.length(row, NvTables.Layout.insetBottom).map { $0.unit != .auto } ?? false
        let hasLeft = layoutTable.length(row, NvTables.Layout.insetLeft).map { $0.unit != .auto } ?? false
        let hasRight = layoutTable.length(row, NvTables.Layout.insetRight).map { $0.unit != .auto } ?? false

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
    ) -> NvWidgetEdgeInsets {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .zero
        }
        return NvWidgetEdgeInsets(
            top: max(0, pointsValue(layoutTable.length(row, NvTables.Layout.insetTop)) ?? 0),
            leading: max(0, pointsValue(layoutTable.length(row, NvTables.Layout.insetLeft)) ?? 0),
            bottom: max(0, pointsValue(layoutTable.length(row, NvTables.Layout.insetBottom)) ?? 0),
            trailing: max(0, pointsValue(layoutTable.length(row, NvTables.Layout.insetRight)) ?? 0)
        )
    }

    internal func inferZStackAlignment<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        layoutTable: TableReader?
    ) -> NvWidgetAlignment {
        guard let layoutTable, let row = reader.tableRow(layoutTable, forNode: node) else {
            return .center
        }
        let justify = layoutTable.enumValue(row, NvTables.Layout.justifyContent)
            .flatMap(NvJustifyContent.init(rawValue:)) ?? .flexStart
        let align = layoutTable.enumValue(row, NvTables.Layout.alignItems)
            .flatMap(NvAlignItems.init(rawValue:)) ?? .stretch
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
        let dir = layoutTable.enumValue(row, NvTables.Layout.flexDirection)
            .flatMap(NvFlexDirection.init(rawValue:)) ?? .column
        let isRow = (dir == .row || dir == .rowReverse)
        let reverse = (dir == .rowReverse || dir == .columnReverse)
        let rowGap = pointsValue(layoutTable.length(row, NvTables.Layout.rowGap)) ?? 0
        let colGap = pointsValue(layoutTable.length(row, NvTables.Layout.columnGap)) ?? 0
        let justify = layoutTable.enumValue(row, NvTables.Layout.justifyContent)
            .flatMap(NvJustifyContent.init(rawValue:)) ?? .flexStart
        let alignItems = layoutTable.enumValue(row, NvTables.Layout.alignItems)
            .flatMap(NvAlignItems.init(rawValue:)) ?? .stretch

        let hAlign: NvWidgetHorizontalAlignment
        switch alignItems {
        case .center: hAlign = .center
        case .flexEnd: hAlign = .trailing
        default: hAlign = .leading
        }
        let vAlign: NvWidgetVerticalAlignment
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
        children: [NvWidgetNode],
        justify: NvJustifyContent
    ) -> [NvWidgetNode] {
        guard !children.isEmpty else { return [] }
        switch justify {
        case .spaceBetween where children.count >= 2:
            var out: [NvWidgetNode] = []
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
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup
    ) -> NvWidgetNodeStyle {
        var style = NvWidgetNodeStyle()

        let adaptiveRow = tables.adaptivePaint.flatMap { reader.tableRow($0, forNode: node) }
        let hasAdaptiveRow = adaptiveRow != nil
        let bgSys = adaptiveRow.flatMap { tables.adaptivePaint?.enumValue($0, NvAdaptivePaintTables.AdaptivePaint.bgSystem) }
            .flatMap(NvSystemColor.init(rawValue:))
        let borderSys = adaptiveRow.flatMap { tables.adaptivePaint?.enumValue($0, NvAdaptivePaintTables.AdaptivePaint.borderSystem) }
            .flatMap(NvSystemColor.init(rawValue:))
        let darkBg = adaptiveRow.flatMap { tables.adaptivePaint?.color($0, NvAdaptivePaintTables.AdaptivePaint.darkBg) }
        let darkBorder = adaptiveRow.flatMap { tables.adaptivePaint?.color($0, NvAdaptivePaintTables.AdaptivePaint.darkBorder) }

        if let visual = tables.visual, let row = reader.tableRow(visual, forNode: node) {
            let lightBg = visual.color(row, NvTables.Visual.background).flatMap { $0.a > 0 ? $0 : nil }
            let lightBorder = visual.color(row, NvTables.Visual.borderColor).flatMap { $0.a > 0 ? $0 : nil }
            style.background = NvWidgetColor.resolve(
                system: bgSys,
                light: lightBg,
                dark: darkBg,
                allowStockLightFallback: !hasAdaptiveRow
            )
            style.borderColor = NvWidgetColor.resolve(
                system: borderSys,
                light: lightBorder,
                dark: darkBorder,
                allowStockLightFallback: !hasAdaptiveRow
            )
            style.borderWidth = max(0, visual.f32(row, NvTables.Visual.borderWidth) ?? 0)
            style.cornerRadius = max(0, visual.f32(row, NvTables.Visual.borderRadius) ?? 0)
            let rawOpacity = visual.f32(row, NvTables.Visual.opacity) ?? 1
            style.opacity = rawOpacity.isFinite ? min(max(rawOpacity, 0), 1) : 1
            if let rawVis = visual.enumValue(row, NvTables.Visual.visibility),
               NvVisibility(rawValue: rawVis) == .hidden
            {
                style.opacity = 0
            }
        } else if hasAdaptiveRow {
            style.background = NvWidgetColor.resolve(system: bgSys, light: nil, dark: darkBg)
            style.borderColor = NvWidgetColor.resolve(system: borderSys, light: nil, dark: darkBorder)
        }

        if let layout = tables.layout, let row = reader.tableRow(layout, forNode: node) {
            style.padding = NvWidgetEdgeInsets(
                top: max(0, pointsValue(layout.length(row, NvTables.Layout.paddingTop)) ?? 0),
                leading: max(0, pointsValue(layout.length(row, NvTables.Layout.paddingLeft)) ?? 0),
                bottom: max(0, pointsValue(layout.length(row, NvTables.Layout.paddingBottom)) ?? 0),
                trailing: max(0, pointsValue(layout.length(row, NvTables.Layout.paddingRight)) ?? 0)
            )
            style.margin = NvWidgetEdgeInsets(
                top: pointsValue(layout.length(row, NvTables.Layout.marginTop)) ?? 0,
                leading: pointsValue(layout.length(row, NvTables.Layout.marginLeft)) ?? 0,
                bottom: pointsValue(layout.length(row, NvTables.Layout.marginBottom)) ?? 0,
                trailing: pointsValue(layout.length(row, NvTables.Layout.marginRight)) ?? 0
            )
            let wLen = layout.length(row, NvTables.Layout.width)
            let hLen = layout.length(row, NvTables.Layout.height)
            style.size = NvWidgetSizeConstraint(
                width: pointsValue(wLen),
                height: pointsValue(hLen),
                minWidth: pointsValue(layout.length(row, NvTables.Layout.minWidth)),
                minHeight: pointsValue(layout.length(row, NvTables.Layout.minHeight)),
                maxWidth: pointsValue(layout.length(row, NvTables.Layout.maxWidth)),
                maxHeight: pointsValue(layout.length(row, NvTables.Layout.maxHeight)),
                fillWidth: isFullPercent(wLen),
                fillHeight: isFullPercent(hLen),
                flexGrow: max(0, layout.f32(row, NvTables.Layout.flexGrow) ?? 0),
                flexBasis: pointsValue(layout.length(row, NvTables.Layout.flexBasis)),
                aspectRatio: layout.f32(row, NvTables.Layout.aspectRatio).flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
            )
        }

        if let ws = tables.widgetStyle, let row = reader.tableRow(ws, forNode: node) {
            let flags = ws.u32(row, NvWidgetsTables.WidgetStyle.styleFlags) ?? 0
            style.accentable = (flags & NvWidgetStyleFlags.accentable) != 0
            style.privacySensitive = (flags & NvWidgetStyleFlags.privacySensitive) != 0
            style.containerRelativeShape = (flags & NvWidgetStyleFlags.containerRelativeShape) != 0
            if let rawMode = ws.enumValue(row, NvWidgetsTables.WidgetStyle.imageAccentMode),
               let mode = NvWidgetsTables.Values.ImageAccentMode(rawValue: rawMode)
            {
                style.imageAccentMode = mode
            }
            style.nodeKey = ws.u64(row, NvWidgetsTables.WidgetStyle.nodeKey) ?? 0
        }

        if let a11y = tables.accessibility, let row = reader.tableRow(a11y, forNode: node),
           let span = a11y.str(row, NvTables.Accessibility.label),
           let label = reader.text(span), !label.isEmpty
        {
            style.accessibilityLabel = label
        }

        decodeRichVisualsAndMotion(
            reader: reader,
            node: node,
            tables: tables,
            resources: resources,
            into: &style
        )

        return style
    }

    internal func resolveForegroundColor<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables
    ) -> NvWidgetColor? {
        var lightColor: Rgba?
        var colorOwnerNode: Int = node
        if let typo = tables.typography,
           let colorRow = reader.inheritedRow(typo, forNode: node, field: NvTables.Typography.color)
        {
            lightColor = typo.color(colorRow, NvTables.Typography.color)
            if let rawOwner = typo.owner(colorRow), let ownerIdx = reader.index(of: NodeId(raw: rawOwner)) {
                colorOwnerNode = ownerIdx
            }
        }

        // Check `AdaptivePaint` on `node` first; when absent or lacking foreground overrides,
        // inspect the exact ancestor node owning the inherited `Typography.color` row so
        // parent `SystemColor::OnAccent` and `AdaptiveColor::Dynamic` flow into child text.
        let ownRow = tables.adaptivePaint.flatMap { reader.tableRow($0, forNode: node) }
        var fgSys = ownRow.flatMap { tables.adaptivePaint?.enumValue($0, NvAdaptivePaintTables.AdaptivePaint.fgSystem) }
            .flatMap(NvSystemColor.init(rawValue:))
        var darkFg = ownRow.flatMap { tables.adaptivePaint?.color($0, NvAdaptivePaintTables.AdaptivePaint.darkFg) }
        var hasAdaptiveFgRow = ownRow != nil

        let ownHasExplicitFg = (fgSys != nil && fgSys != .none_) || darkFg != nil
        if !ownHasExplicitFg && colorOwnerNode != node,
           let ownerRow = tables.adaptivePaint.flatMap({ reader.tableRow($0, forNode: colorOwnerNode) })
        {
            fgSys = tables.adaptivePaint?.enumValue(ownerRow, NvAdaptivePaintTables.AdaptivePaint.fgSystem)
                .flatMap(NvSystemColor.init(rawValue:))
            darkFg = tables.adaptivePaint?.color(ownerRow, NvAdaptivePaintTables.AdaptivePaint.darkFg)
            hasAdaptiveFgRow = true
        }

        return NvWidgetColor.resolve(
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
        fgColor: NvWidgetColor?
    ) -> NvWidgetTextStyle {
        var out = NvWidgetTextStyle(color: fgColor)
        guard let typo = tables.typography else { return out }
        reader.forEachInheritedRow(typo, fromNode: node) { row, freshMask in
            if (freshMask & NvTables.Typography.fontSize.explicitMask) != 0,
               let size = typo.f32(row, NvTables.Typography.fontSize), size.isFinite, size > 0
            {
                out.fontSize = size
            }
            if (freshMask & NvTables.Typography.fontWeight.explicitMask) != 0,
               let weight = typo.u32(row, NvTables.Typography.fontWeight)
            {
                out.fontWeight = UInt16(min(weight, 1000))
            }
            if (freshMask & NvTables.Typography.fontStyle.explicitMask) != 0,
               let rawStyle = typo.enumValue(row, NvTables.Typography.fontStyle),
               let fs = NvFontStyle(rawValue: rawStyle)
            {
                out.italic = (fs == .italic || fs == .oblique)
            }
            if (freshMask & NvTables.Typography.maxLines.explicitMask) != 0,
               let lines = typo.u32(row, NvTables.Typography.maxLines), lines > 0
            {
                out.maxLines = Int(lines)
            }
            if (freshMask & NvTables.Typography.textAlign.explicitMask) != 0,
               let rawAlign = typo.enumValue(row, NvTables.Typography.textAlign),
               let align = NvTextAlign(rawValue: rawAlign)
            {
                out.textAlign = align
            }
            if (freshMask & NvTables.Typography.textDecoration.explicitMask) != 0,
               let dec = typo.u32(row, NvTables.Typography.textDecoration)
            {
                out.underline = (dec & NvTextDecoration.underline) != 0
                out.strikethrough = (dec & NvTextDecoration.lineThrough) != 0
            }
        }
        return out
    }

    internal func readAction<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup
    ) -> NvWidgetActionDescriptor? {
        guard let actionTable = tables.widgetAction,
              let row = reader.tableRow(actionTable, forNode: node),
              let actionId = actionTable.u64(row, NvWidgetsTables.WidgetAction.actionId),
              let schemaHash = actionTable.u64(row, NvWidgetsTables.WidgetAction.actionSchemaHash)
        else { return nil }
        guard let rawCodec = actionTable.enumValue(row, NvWidgetsTables.WidgetAction.codec),
              let codec = NvWidgetsTables.Values.WidgetActionCodec(rawValue: rawCodec)
        else { return nil }
        let flags = actionTable.u32(row, NvWidgetsTables.WidgetAction.actionFlags) ?? 0
        let route = actionTable.str(row, NvWidgetsTables.WidgetAction.route).flatMap { reader.text($0) } ?? ""
        let payloadId = actionTable.resource(row, NvWidgetsTables.WidgetAction.payload) ?? 0
        let payloadB64: String
        if payloadId != 0 {
            guard let encoded = resources.withPayload(
                resourceId: payloadId,
                expectedKind: NvWidgetsTables.WidgetAction.payloadResourceKind,
                { _, raw in NvWidgetActionPayloadCodec.decodeCanonicalBase64(raw) }
            ) else {
                return nil
            }
            payloadB64 = encoded
        } else {
            payloadB64 = ""
        }
        return NvWidgetActionDescriptor(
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
              let span = linkTable.str(row, NvLinkingTables.Link.href),
              let href = reader.text(span), !href.isEmpty
        else { return nil }
        return URL(string: href)
    }

    internal func readImageNode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        family: NvWidgetFamily,
        tables: ResolvedTables,
        resources: NvWidgetResourceLookup,
        style: NvWidgetNodeStyle,
        displayScale: Double,
        thumbnailCache: inout [String: NvWidgetDecodedThumbnail]
    ) -> NvWidgetNode? {
        guard let imgTable = tables.image, let row = reader.tableRow(imgTable, forNode: node),
              let srcId = imgTable.resource(row, NvImageTables.Image.src), srcId != 0
        else { return nil }
        guard let url = resources.withPayload(
            resourceId: srcId,
            expectedKind: NvImageTables.Image.srcResourceKind,
            { _, raw in NvImageSource.decodeNonDataUrl(raw) }
        ), !url.isEmpty else {
            return nil
        }
        let alt = imgTable.str(row, NvImageTables.Image.alt).flatMap { reader.text($0) } ?? ""
        let fit = imgTable.enumValue(row, NvImageTables.Image.fit)
            .flatMap(NativeViewMediaFit.NvImageFit.init(rawValue:)) ?? .cover
        let tint = imgTable.color(row, NvImageTables.Image.tint).map { NvWidgetColor.fixed($0) }
        let iw = imgTable.u32(row, NvImageTables.Image.intrinsicWidth).map(Int.init)
        let ih = imgTable.u32(row, NvImageTables.Image.intrinsicHeight).map(Int.init)

        var thumbnail: NvWidgetDecodedThumbnail?
        #if canImport(SwiftUI) && canImport(ImageIO) && canImport(CoreGraphics)
        if let fileURL = NvWidgetImageDownsampler.resolveLocalFileURL(url) {
            let targetSize = NvWidgetImageDownsampler.resolveTargetSizePt(
                size: style.size,
                intrinsicWidth: iw,
                intrinsicHeight: ih,
                family: family
            )
            let scale = CGFloat(displayScale.isFinite && displayScale >= 1 ? min(displayScale, 4) : 1)
            let maxPx = NvWidgetImageDownsampler.boundedMaxPixel(targetSizePt: targetSize, scale: scale)
            let cacheKey = "\(fileURL.path)#\(maxPx)"
            if let cached = thumbnailCache[cacheKey] {
                thumbnail = cached
            } else if let cgImage = NvWidgetImageDownsampler.downsample(
                fileURL: fileURL,
                targetSizePt: targetSize,
                scale: scale
            ) {
                let decoded = NvWidgetDecodedThumbnail(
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
            NvWidgetImageModel(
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
        return interactionTable.bool(row, NvTables.Interaction.disabled) ?? false
    }

    internal func isSeparatorNode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        a11yTable: TableReader?
    ) -> Bool {
        guard let a11yTable, let row = reader.tableRow(a11yTable, forNode: node),
              let raw = a11yTable.enumValue(row, NvTables.Accessibility.role)
        else { return false }
        return NvAriaRole(rawValue: raw) == .separator
    }

    internal func isVerticalSeparator<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        a11yTable: TableReader?,
        style: NvWidgetNodeStyle,
        parentIsRow: Bool
    ) -> Bool {
        if let a11yTable, let row = reader.tableRow(a11yTable, forNode: node),
           let raw = a11yTable.enumValue(row, NvTables.Accessibility.orientation),
           let orientation = NvAriaOrientation(rawValue: raw)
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
        style: NvWidgetNodeStyle,
        action: NvWidgetActionDescriptor?,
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
