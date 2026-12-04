import CoreGraphics
import Foundation
import NveHost

/// Packed `RGBA8888` (`r | g<<8 | b<<16 | a<<24`) as a `CGColor`-ready tuple; `nil` when transparent.
public struct NveColor: Equatable, Sendable {
    public let red: Double, green: Double, blue: Double, alpha: Double

    public init?(_ rgba: Rgba?) {
        guard let rgba, rgba.a > 0 else { return nil }
        red = Double(rgba.r) / 255
        green = Double(rgba.g) / 255
        blue = Double(rgba.b) / 255
        alpha = Double(rgba.a) / 255
    }
}

/// Inherited text style resolved from `nve.typography` rows along the parent chain.
public struct NveTextStyle: Equatable, Sendable {
    public var color: NveColor?
    public var fontSize: CGFloat
    public var fontWeight: UInt16
    public var italic: Bool
    public var align: NveTextAlign
    public var maxLines: Int
    public var decoration: UInt32
    public var fontFamily: String
    public var letterSpacing: CGFloat
    public var lineHeight: LengthValue
    public var whiteSpace: NveWhiteSpace
    public var wordBreak: NveWordBreak
    public var overflowWrap: NveOverflowWrap
    public var userSelect: NveUserSelect

    public init(
        color: NveColor?,
        fontSize: CGFloat,
        fontWeight: UInt16,
        italic: Bool,
        align: NveTextAlign,
        maxLines: Int,
        decoration: UInt32,
        fontFamily: String = "",
        letterSpacing: CGFloat = 0,
        lineHeight: LengthValue = LengthValue(unit: .auto, value: 0),
        whiteSpace: NveWhiteSpace = .normal,
        wordBreak: NveWordBreak = .normal,
        overflowWrap: NveOverflowWrap = .normal,
        userSelect: NveUserSelect = .auto
    ) {
        self.color = color
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.align = align
        self.maxLines = maxLines
        self.decoration = decoration
        self.fontFamily = fontFamily
        self.letterSpacing = letterSpacing
        self.lineHeight = lineHeight
        self.whiteSpace = whiteSpace
        self.wordBreak = wordBreak
        self.overflowWrap = overflowWrap
        self.userSelect = userSelect
    }
}

/// Decoded `nve.text_input` row with interaction disabled state.
public struct NveTextInputProps: Equatable, Sendable {
    public let value: String
    public let placeholder: String
    public let secure: Bool
    public let multiline: Bool
    public let readOnly: Bool
    public let disabled: Bool
    public let inputKind: NveInputKind
    public let inputMode: NveInputMode
    public let autofill: NveAutofillHint?
    public let maxLength: Int

    public init(
        value: String,
        placeholder: String,
        secure: Bool,
        multiline: Bool,
        readOnly: Bool,
        disabled: Bool,
        inputKind: NveInputKind,
        inputMode: NveInputMode = .text,
        autofill: NveAutofillHint? = nil,
        maxLength: Int = 0
    ) {
        self.value = value
        self.placeholder = placeholder
        self.secure = secure
        self.multiline = multiline
        self.readOnly = readOnly
        self.disabled = disabled
        self.inputKind = inputKind
        self.inputMode = inputMode
        self.autofill = autofill
        self.maxLength = maxLength
    }
}

/// The published core tables of one borrowed scene, read through `NveTables`, plus an optional
/// immutable per-scene `BoundComponentSlots` snapshot for modular `PaintComponent` leaves.
public struct NveRuntimeTables {
    public let scene: NveScene
    public let layout, visual, typography, text, image, scroll, accessibility, textInput, link, interaction: TableReader?
    public let boundComponents: BoundComponentSlots?

    public init(scene: NveScene, boundComponents: BoundComponentSlots? = nil) {
        self.scene = scene
        self.boundComponents = boundComponents
        layout = scene.table(key: NveTables.Layout.key)
        visual = scene.table(key: NveTables.Visual.key)
        typography = scene.table(key: NveTables.Typography.key)
        text = scene.table(key: NveTables.Text.key)
        image = scene.table(key: NveTables.Image.key)
        scroll = scene.table(key: NveTables.Scroll.key)
        accessibility = scene.table(key: NveTables.Accessibility.key)
        textInput = scene.table(key: NveTables.TextInput.key)
        link = scene.table(key: NveTables.Link.key)
        interaction = scene.table(key: NveTables.Interaction.key)
    }

    public init(scene: NveScene, components: NveSwiftUIComponentRegistry?) {
        self.init(scene: scene, boundComponents: components?.bind(scene: scene))
    }

    /// Single bitmask check whether node `index` is realized by a registered `PaintComponent`.
    @inline(__always)
    public func hasRegisteredPaintComponent(_ index: Int) -> Bool {
        guard let boundComponents, let row = scene.row(index) else { return false }
        return boundComponents.hasSlot(row.primary_slot)
    }

    /// O(1) `primary_slot` lookup returning the registered `PaintComponent`, its `TableReader`,
    /// and its row index for node `index` (1 bitmask test on plain nodes, zero linear scans).
    @inline(__always)
    public func registeredPaintComponent(
        at index: Int
    ) -> (component: any NveSwiftUIPaintComponent, table: TableReader, row: Int)? {
        guard let boundComponents, let nodeRow = scene.row(index) else { return nil }
        let slot = nodeRow.primary_slot
        guard boundComponents.hasSlot(slot),
              let entry = boundComponents.entry(forSlot: slot),
              let table = scene.table(entry.tableIndex),
              let row = scene.tableRow(table, forNode: index)
        else { return nil }
        return (entry.component, table, row)
    }

    /// Row of node slot `index` in `table`, O(1): only when the node's `table_set` holds the table
    /// (unattached dense rows are zeros, not defaults); sparse rows via the published row index.
    public func row(_ table: TableReader?, _ index: Int) -> Int? {
        table.flatMap { scene.tableRow($0, forNode: index) }
    }

    public func string(_ table: TableReader?, _ index: Int, _ field: FieldSpec) -> String? {
        guard let r = row(table, index), let span = table?.str(r, field) else { return nil }
        return scene.text(span)
    }

    public func rect(_ index: Int) -> CGRect {
        guard let r = scene.rect(index) else { return .zero }
        return CGRect(x: CGFloat(r.x), y: CGFloat(r.y), width: CGFloat(r.width), height: CGFloat(r.height))
    }

    /// Border + layout padding content box inside border-box `rect` for node slot `index`.
    public func contentRect(_ index: Int, borderBox rect: CGRect) -> CGRect {
        let bw = borderWidth(index)
        var top = bw, right = bw, bottom = bw, left = bw
        if let layout, let r = row(layout, index) {
            func resolve(_ field: FieldSpec, basis: CGFloat) -> CGFloat {
                guard let len = layout.length(r, field), len.value.isFinite, len.value > 0 else { return 0 }
                switch len.unit {
                case .points: return CGFloat(len.value)
                case .percent: return CGFloat(len.value) / 100.0 * basis
                case .auto: return 0
                }
            }
            top += resolve(NveTables.Layout.paddingTop, basis: rect.width)
            right += resolve(NveTables.Layout.paddingRight, basis: rect.width)
            bottom += resolve(NveTables.Layout.paddingBottom, basis: rect.width)
            left += resolve(NveTables.Layout.paddingLeft, basis: rect.width)
        }
        let w = max(0, rect.width - left - right)
        let h = max(0, rect.height - top - bottom)
        return CGRect(x: rect.minX + left, y: rect.minY + top, width: w, height: h)
    }

    // MARK: Visual

    public func background(_ i: Int) -> NveColor? { NveColor(visualField(i) { $0.color($1, NveTables.Visual.background) }) }
    public func borderColor(_ i: Int) -> NveColor? { NveColor(visualField(i) { $0.color($1, NveTables.Visual.borderColor) }) }
    public func borderWidth(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NveTables.Visual.borderWidth) } ?? 0)) }
    public func borderRadius(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NveTables.Visual.borderRadius) } ?? 0)) }
    public func opacity(_ i: Int) -> Double { Double(min(1, max(0, visualField(i) { $0.f32($1, NveTables.Visual.opacity) } ?? 1))) }
    public func zIndex(_ i: Int) -> Int32 { visualField(i) { $0.i32($1, NveTables.Visual.zIndex) } ?? 0 }

    /// True when the node is effectively `display: none` (the runtime's `box_kinds` fact: the full
    /// cascade incl. `show_on`, `@media`, `@container`, state rules, a closed `nve.overlay`), never
    /// the raw `nve.layout.display` base row.
    public func isDisplayNone(_ i: Int) -> Bool {
        i >= 0 && UInt32(scene.facts.boxKindsAt(UInt32(i))) == nveBoxKindNone
    }

    public func visibility(_ i: Int) -> NveVisibility {
        if isDisplayNone(i) { return .hidden }
        return NveVisibility(rawValue: visualField(i) { $0.enumValue($1, NveTables.Visual.visibility) } ?? 0) ?? .inherit
    }

    /// `overflow != visible` on either axis, or a scroll container.
    public func clipsChildren(_ i: Int) -> Bool {
        if isScroll(i) { return true }
        let x = visualField(i) { $0.enumValue($1, NveTables.Visual.overflowX) } ?? 0
        let y = visualField(i) { $0.enumValue($1, NveTables.Visual.overflowY) } ?? 0
        return x != NveOverflow.visible.rawValue || y != NveOverflow.visible.rawValue
    }

    private func visualField<T>(_ i: Int, _ read: (TableReader, Int) -> T?) -> T? {
        guard let visual, let r = row(visual, i) else { return nil }
        return read(visual, r)
    }

    // MARK: Content

    public func text(_ i: Int) -> String? {
        if let span = scene.paragraphSpan(forNode: i) {
            return scene.paragraphTextString(for: span)
        }
        return string(text, i, NveTables.Text.text)
    }
    public func isScroll(_ i: Int) -> Bool { row(scroll, i) != nil }
    public func isTextInput(_ i: Int) -> Bool { row(textInput, i) != nil }
    public func isImage(_ i: Int) -> Bool { row(image, i) != nil }
    public func isLink(_ i: Int) -> Bool { row(link, i) != nil }
    /// In the top layer this frame (`top_layer_states == HOISTED`): the portal paints it, so it
    /// leaves its parent's children. A closed or non-hoisted overlay root stays nested (hidden
    /// through `box_kinds`); the runtime dirties the node and its parent when hoisting flips.
    public func isHoisted(_ i: Int) -> Bool {
        scene.nodeId(at: i).map { scene.topLayerState(for: $0) == .hoisted } ?? false
    }
    public func isInteractive(_ i: Int) -> Bool { row(interaction, i) != nil || isLink(i) }

    public func isDisabled(_ i: Int) -> Bool {
        guard let interaction, let r = row(interaction, i) else { return false }
        return interaction.bool(r, NveTables.Interaction.disabled) == true
    }

    public func interactionEvents(_ i: Int) -> UInt32 {
        interaction.map { scene.eventSet($0, forNode: i, eventsWord: NveTables.Interaction.eventsWord) } ?? 0
    }

    public func hasInteractionEvent(_ i: Int, bit: UInt32) -> Bool {
        interaction.map { scene.hasEvent($0, forNode: i, eventsWord: NveTables.Interaction.eventsWord, bit: bit) } ?? false
    }

    public func imageSource(_ i: Int) -> (resource: UInt32, fit: NveImageFit, tint: NveColor?)? {
        guard let image, let r = row(image, i), let src = image.resource(r, NveTables.Image.src), src != 0 else { return nil }
        let fit = NveImageFit(rawValue: image.enumValue(r, NveTables.Image.fit) ?? 0) ?? .cover
        let tint = NveColor(image.color(r, NveTables.Image.tint))
        return (src, fit, tint)
    }

    public func textInput(_ i: Int) -> NveTextInputProps? {
        guard let textInput, let r = row(textInput, i) else { return nil }
        return NveTextInputProps(
            value: string(textInput, i, NveTables.TextInput.value) ?? "",
            placeholder: string(textInput, i, NveTables.TextInput.placeholder) ?? "",
            secure: textInput.bool(r, NveTables.TextInput.secure) == true,
            multiline: textInput.bool(r, NveTables.TextInput.multiline) == true,
            readOnly: textInput.bool(r, NveTables.TextInput.readOnly) == true,
            disabled: isDisabled(i),
            inputKind: NveInputKind(rawValue: textInput.enumValue(r, NveTables.TextInput.inputKind) ?? 0) ?? .text,
            inputMode: NveInputMode(rawValue: textInput.enumValue(r, NveTables.TextInput.inputMode) ?? 0) ?? .text,
            autofill: textInput.enumValue(r, NveTables.TextInput.autofill).flatMap(NveAutofillHint.init(rawValue:)),
            maxLength: Int(textInput.u32(r, NveTables.TextInput.maxLength) ?? 0)
        )
    }

    // MARK: Typography (inherited)

    /// Resolves every typography field from the nearest ancestor that sets a valid value explicitly.
    public func textStyle(_ i: Int) -> NveTextStyle {
        let defaults = NveTables.Typography.defaults
        let fallback = { (f: FieldSpec) in f.decodeBits(from: defaults) ?? 0 }
        var style = NveTextStyle(
            color: NveColor(Rgba(packed: fallback(NveTables.Typography.color))),
            fontSize: CGFloat(Float(bitPattern: fallback(NveTables.Typography.fontSize))),
            fontWeight: UInt16(truncatingIfNeeded: fallback(NveTables.Typography.fontWeight)),
            italic: false, align: .start, maxLines: 0, decoration: 0)
        guard let typography else { return style }
        var resolved: UInt32 = 0
        var current = i
        var depth = 0
        while scene.isLive(current), depth < scene.nodeCapacity {
            if let r = scene.tableRow(typography, forNode: current) {
                let fresh = typography.explicitMask(r) & ~resolved
                if fresh != 0 {
                    func take(_ field: FieldSpec, _ apply: () -> Bool) {
                        guard fresh & field.explicitMask != 0 else { return }
                        if apply() { resolved |= field.explicitMask }
                    }
                    take(NveTables.Typography.color) {
                        style.color = NveColor(typography.color(r, NveTables.Typography.color))
                        return true
                    }
                    take(NveTables.Typography.fontSize) {
                        guard let s = typography.f32(r, NveTables.Typography.fontSize), s.isFinite, s > 0 else { return false }
                        style.fontSize = CGFloat(s)
                        return true
                    }
                    take(NveTables.Typography.lineHeight) {
                        guard let lh = typography.length(r, NveTables.Typography.lineHeight) else { return false }
                        if lh.unit == .auto {
                            style.lineHeight = LengthValue(unit: .auto, value: 0)
                            return true
                        }
                        guard lh.value.isFinite, lh.value >= 0 else { return false }
                        style.lineHeight = lh
                        return true
                    }
                    take(NveTables.Typography.letterSpacing) {
                        guard let ls = typography.f32(r, NveTables.Typography.letterSpacing), ls.isFinite else { return false }
                        style.letterSpacing = CGFloat(ls)
                        return true
                    }
                    take(NveTables.Typography.fontFamily) {
                        guard let span = typography.str(r, NveTables.Typography.fontFamily) else { return false }
                        style.fontFamily = scene.text(span) ?? ""
                        return true
                    }
                    take(NveTables.Typography.fontWeight) {
                        style.fontWeight = UInt16(truncatingIfNeeded: typography.u32(r, NveTables.Typography.fontWeight) ?? 400)
                        return true
                    }
                    take(NveTables.Typography.fontStyle) {
                        style.italic = (typography.enumValue(r, NveTables.Typography.fontStyle) ?? 0) != NveFontStyle.normal.rawValue
                        return true
                    }
                    take(NveTables.Typography.whiteSpace) {
                        style.whiteSpace = NveWhiteSpace(rawValue: typography.enumValue(r, NveTables.Typography.whiteSpace) ?? 0) ?? .normal
                        return true
                    }
                    take(NveTables.Typography.wordBreak) {
                        style.wordBreak = NveWordBreak(rawValue: typography.enumValue(r, NveTables.Typography.wordBreak) ?? 0) ?? .normal
                        return true
                    }
                    take(NveTables.Typography.overflowWrap) {
                        style.overflowWrap = NveOverflowWrap(rawValue: typography.enumValue(r, NveTables.Typography.overflowWrap) ?? 0) ?? .normal
                        return true
                    }
                    take(NveTables.Typography.textAlign) {
                        style.align = NveTextAlign(rawValue: typography.enumValue(r, NveTables.Typography.textAlign) ?? 0) ?? .start
                        return true
                    }
                    take(NveTables.Typography.maxLines) {
                        style.maxLines = Int(typography.u32(r, NveTables.Typography.maxLines) ?? 0)
                        return true
                    }
                    take(NveTables.Typography.textDecoration) {
                        style.decoration = typography.u32(r, NveTables.Typography.textDecoration) ?? 0
                        return true
                    }
                    take(NveTables.Typography.userSelect) {
                        style.userSelect = NveUserSelect(rawValue: typography.enumValue(r, NveTables.Typography.userSelect) ?? 0) ?? .auto
                        return true
                    }
                }
            }
            guard let parent = scene.row(current)?.parentId, let next = scene.index(of: parent), next != current else {
                break
            }
            current = next
            depth += 1
        }
        return style
    }

    // MARK: Accessibility

    public func accessibility(_ i: Int) -> (role: NveAriaRole?, level: Int, label: String?, hint: String?, value: String?, hidden: Bool)? {
        guard let accessibility, let r = row(accessibility, i) else { return nil }
        return (
            accessibility.enumValue(r, NveTables.Accessibility.role).flatMap(NveAriaRole.init(rawValue:)),
            Int(accessibility.u32(r, NveTables.Accessibility.level) ?? 0),
            string(accessibility, i, NveTables.Accessibility.label),
            string(accessibility, i, NveTables.Accessibility.hint),
            string(accessibility, i, NveTables.Accessibility.valueText),
            accessibility.bool(r, NveTables.Accessibility.hidden) == true
        )
    }

    // MARK: Tree

    /// Live non-inline child slots of `i` in paint order (stable by `z_index`).
    /// Paragraph roots own their inline descendants as compiled runs and return no box children.
    public func paintOrderedChildren(_ i: Int) -> [Int] {
        if scene.paragraphSpan(forNode: i) != nil { return [] }
        guard let ids = scene.children(of: i) else { return [] }
        var out: [Int] = []
        out.reserveCapacity(ids.count)
        var needsSort = false
        var lastZ: Int32 = .min
        for raw in ids {
            guard let c = scene.index(of: NodeId(raw: raw)), !scene.isInline(c), !isHoisted(c) else { continue }
            let z = zIndex(c)
            needsSort = needsSort || z < lastZ
            lastZ = max(lastZ, z)
            out.append(c)
        }
        if needsSort {
            out = out.enumerated().sorted { (zIndex($0.element), $0.offset) < (zIndex($1.element), $1.offset) }.map(\.element)
        }
        return out
    }
}
