import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi

/// The published core tables of one borrowed scene, read through `NvTables`, plus an optional
/// immutable per-scene `BoundComponentSlots` snapshot for modular paint & overlay component leaves.
public struct NvRuntimeTables {
    public let scene: NvScene
    public let layout, visual, typography, text, scroll, accessibility, interaction, transform, setSemantics: TableReader?
    public let boundComponents: BoundComponentSlots?
    private let resourceLookup: ((UInt32, Key64, NvScene) -> [UInt8]?)?

    public init(
        scene: NvScene,
        boundComponents: BoundComponentSlots? = nil,
        resourceLookup: ((UInt32, Key64, NvScene) -> [UInt8]?)? = nil
    ) {
        self.scene = scene
        self.boundComponents = boundComponents
        self.resourceLookup = resourceLookup
        layout = scene.table(key: NvTables.Layout.key)
        visual = scene.table(key: NvTables.Visual.key)
        typography = scene.table(key: NvTables.Typography.key)
        text = scene.table(key: NvTables.Text.key)
        scroll = scene.table(key: NvTables.Scroll.key)
        accessibility = scene.table(key: NvTables.Accessibility.key)
        interaction = scene.table(key: NvTables.Interaction.key)
        transform = scene.table(key: NvTables.Transform.key)
        setSemantics = scene.table(key: NvSetSemantics.key)
    }

    public init(scene: NvScene, components: NvSwiftUIComponentRegistry?, resourceLookup: ((UInt32, Key64, NvScene) -> [UInt8]?)? = nil) {
        self.init(scene: scene, boundComponents: components?.bind(scene: scene), resourceLookup: resourceLookup)
    }

    /// Kind-checked flat module resource lookup (e.g. `nv.res.select_options`) routed through the owning store.
    public func flatResource(_ id: UInt32, kind: Key64) -> [UInt8]? {
        id != 0 ? resourceLookup?(id, kind, scene) : nil
    }

    /// Decodes an `nv.res.text` resource (`""` when unset, unavailable, or malformed).
    public func textRes(_ id: UInt32) -> String {
        guard id != 0, let bytes = flatResource(id, kind: NvTextRes.kind) else { return "" }
        return NvTextRes.decode(bytes) ?? ""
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
    ) -> (component: any NvSwiftUIPaintComponent, table: TableReader, row: Int)? {
        guard let boundComponents, let nodeRow = scene.row(index) else { return nil }
        let slot = nodeRow.primary_slot
        guard boundComponents.hasSlot(slot),
              let entry = boundComponents.entry(forSlot: slot),
              let table = scene.table(entry.tableIndex),
              let row = scene.tableRow(table, forNode: index)
        else { return nil }
        return (entry.component, table, row)
    }

    /// Bitmask check whether node `index` is realized by a registered `OverlayComponent` (its
    /// primary table, else an attached modifier table).
    @inline(__always)
    public func hasRegisteredOverlayComponent(_ index: Int) -> Bool {
        guard let boundComponents, let row = scene.row(index) else { return false }
        return boundComponents.overlaySlot(primarySlot: row.primary_slot, tableSet: row.table_set) != nil
    }

    /// O(1) slot lookup returning the registered `OverlayComponent`, its `TableReader`, and its row
    /// index for node `index` (`BoundComponentSlots.overlaySlot`).
    @inline(__always)
    public func registeredOverlayComponent(
        at index: Int
    ) -> (component: any NvSwiftUIOverlayComponent, table: TableReader, row: Int)? {
        guard let boundComponents, let nodeRow = scene.row(index),
              let slot = boundComponents.overlaySlot(primarySlot: nodeRow.primary_slot, tableSet: nodeRow.table_set),
              let entry = boundComponents.overlayEntry(forSlot: slot),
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
        let rb = resolvedBoxBorders(index)
        var top = CGFloat(rb.top.width), right = CGFloat(rb.right.width)
        var bottom = CGFloat(rb.bottom.width), left = CGFloat(rb.left.width)
        if let layout, let r = row(layout, index) {
            func resolve(_ field: FieldSpec, basis: CGFloat) -> CGFloat {
                guard let len = layout.length(r, field), len.value.isFinite, len.value > 0 else { return 0 }
                switch len.unit {
                case .points: return CGFloat(len.value)
                case .percent: return CGFloat(len.value) / 100.0 * basis
                default: return 0
                }
            }
            top += resolve(NvTables.Layout.paddingTop, basis: rect.width)
            right += resolve(NvTables.Layout.paddingRight, basis: rect.width)
            bottom += resolve(NvTables.Layout.paddingBottom, basis: rect.width)
            left += resolve(NvTables.Layout.paddingLeft, basis: rect.width)
        }
        let w = max(0, rect.width - left - right)
        let h = max(0, rect.height - top - bottom)
        return CGRect(x: rect.minX + left, y: rect.minY + top, width: w, height: h)
    }

    // MARK: Visual

    public func background(_ i: Int) -> NvColor? { NvColor(visualField(i) { $0.color($1, NvTables.Visual.background) }) }
    public func borderColor(_ i: Int) -> NvColor? { NvColor(visualField(i) { $0.color($1, NvTables.Visual.borderColor) }) }
    public func borderWidth(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NvTables.Visual.borderWidth) } ?? 0)) }
    public func borderStyle(_ i: Int) -> NvBorderStyle { NvBorderStyle(rawValue: visualField(i) { $0.enumValue($1, NvTables.Visual.borderStyle) } ?? 0) ?? .solid }
    public func outlineStyle(_ i: Int) -> NvBorderStyle { NvBorderStyle(rawValue: visualField(i) { $0.enumValue($1, NvTables.Visual.outlineStyle) } ?? 0) ?? .solid }
    public func boxBordersId(_ i: Int) -> UInt32 { visualField(i) { $0.u32($1, NvTables.Visual.boxBorders) } ?? 0 }
    public func isRtl(_ i: Int) -> Bool {
        var cur = i
        for _ in 0..<scene.nodeCapacity {
            if let layout, let lr = self.row(layout, cur), let d = layout.enumValue(lr, NvTables.Layout.direction) {
                if d == NvDirection.rtl.rawValue { return true }; if d == NvDirection.ltr.rawValue { return false }
            }
            guard let p = scene.row(cur)?.parentId, let next = scene.index(of: p), next != cur else { break }; cur = next
        }
        return false
    }
    public func resolvedBoxBorders(_ i: Int) -> NvResolvedBoxBorders {
        let bbId = boxBordersId(i)
        let bb: NvBoxBorders? = bbId != 0 ? flatResource(bbId, kind: NvBoxBordersView.resourceKind).flatMap { NvBoxBordersView.decode($0) } : nil
        return NvBoxBordersView.resolve(
            baseWidth: Float(borderWidth(i)), baseColor: visualField(i) { $0.color($1, NvTables.Visual.borderColor) } ?? Rgba(packed: 0),
            baseStyle: borderStyle(i), borders: bb, isRtl: effectiveIsRtl(i)
        )
    }
    public func borderRadius(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NvTables.Visual.borderRadius) } ?? 0)) }
    public func hasExplicitZeroBorderRadius(_ i: Int) -> Bool {
        guard let visual, let r = row(visual, i) else { return false }
        let br = visual.f32(r, NvTables.Visual.borderRadius) ?? 0
        return br == 0 && background(i) == nil && borderColor(i) == nil && borderWidth(i) <= 0
            && opacity(i) >= 1.0 && visual.i32(r, NvTables.Visual.zIndex) == nil
            && (visual.enumValue(r, NvTables.Visual.isolation) ?? 0) == 0 && mixBlendMode(i) == .normal
            && maskImageResourceId(i) == 0 && !cornerCurveContinuous(i)
            && (visual.u32(r, NvTables.Visual.boxShadows) ?? 0) == 0 && backgroundFillResourceId(i) == 0
            && clipPathResourceId(i) == 0 && borderShapeResourceId(i) == 0
            && filterResourceId(i) == 0 && backdropFilterResourceId(i) == 0
            && outlineColor(i) == nil && outlineWidth(i) <= 0 && outlineOffset(i) == 0
            && (visual.enumValue(r, NvTables.Visual.visibility) ?? 0) == NvVisibility.inherit.rawValue
            && (visual.enumValue(r, NvTables.Visual.overflowX) ?? 0) == NvOverflow.visible.rawValue
            && (visual.enumValue(r, NvTables.Visual.overflowY) ?? 0) == NvOverflow.visible.rawValue
    }
    public func mixBlendMode(_ i: Int) -> NvBlendMode {
        NvBlendMode(rawValue: visualField(i) { $0.enumValue($1, NvTables.Visual.mixBlendMode) } ?? 0) ?? .normal
    }
    public func maskImageResourceId(_ i: Int) -> UInt32 { visualField(i) { $0.u32($1, NvTables.Visual.maskImage) } ?? 0 }
    public func cornerCurveContinuous(_ i: Int) -> Bool {
        (visualField(i) { $0.enumValue($1, NvTables.Visual.cornerCurve) } ?? 0) == NvCornerCurve.continuous.rawValue
    }
    public func clipPathResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.clipPath) } ?? 0
    }
    public func borderShapeResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.borderShape) } ?? 0
    }
    public func filterResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.filter) } ?? 0
    }
    public func backdropFilterResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.backdropFilter) } ?? 0
    }
    public func boxShadowsResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.boxShadows) } ?? 0
    }
    public func backgroundFillResourceId(_ i: Int) -> UInt32 {
        visualField(i) { $0.u32($1, NvTables.Visual.backgroundFill) } ?? 0
    }
    public func outlineColor(_ i: Int) -> NvColor? { NvColor(visualField(i) { $0.color($1, NvTables.Visual.outlineColor) }) }
    public func outlineWidth(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NvTables.Visual.outlineWidth) } ?? 0)) }
    public func outlineOffset(_ i: Int) -> CGFloat {
        let v = visualField(i) { $0.f32($1, NvTables.Visual.outlineOffset) } ?? 0
        return v.isFinite ? CGFloat(v) : 0
    }
    public func opacity(_ i: Int) -> Double { Double(min(1, max(0, visualField(i) { $0.f32($1, NvTables.Visual.opacity) } ?? 1))) }
    /// The node's sealed `nv.transform` (identity without a row).
    public func transform2D(_ i: Int) -> NvTransform2D {
        guard let transform, let r = row(transform, i) else { return .identity }
        return NvTransform2D(transform, row: r)
    }
    public func zIndex(_ i: Int) -> Int32 { visualField(i) { $0.i32($1, NvTables.Visual.zIndex) } ?? 0 }
    public func isSticky(_ i: Int) -> Bool { nvIsStickyNode(scene, layout: layout, at: i) }
    public func stickyOffset(_ i: Int, store: NvSceneStore) -> CGPoint {
        let d = nvComputeSceneStickyOffset(scene, layout: layout, visual: visual, scroll: scroll, at: i) { id in
            let o = store.scrollOffset(for: id)
            return (Float(o.x), Float(o.y))
        }
        return CGPoint(x: CGFloat(d.dx), y: CGFloat(d.dy))
    }

    /// True when the node is effectively `display: none` (the runtime's `box_kinds` fact: the full
    /// cascade incl. `show_on`, `@media`, `@container`, state rules, a closed `nv.overlay`), never
    /// the raw `nv.layout.display` base row.
    public func isDisplayNone(_ i: Int) -> Bool {
        i >= 0 && UInt32(scene.facts.boxKindsAt(UInt32(i))) == nvBoxKindNone
    }

    public func isDisplayContents(_ i: Int) -> Bool {
        i > 0 && UInt32(scene.facts.boxKindsAt(UInt32(i))) == nvBoxKindContents
    }

    public func effectiveIsRtl(_ i: Int) -> Bool {
        if i >= 0 && UInt32(scene.facts.layoutDirectionAt(UInt32(i))) == nvLayoutDirRtl {
            return true
        }
        guard let layout else { return false }
        var cur = i, depth = 0
        while scene.isLive(cur), depth < scene.nodeCapacity {
            if let r = row(layout, cur), let raw = layout.enumValue(r, NvTables.Layout.direction) {
                if raw == NvDirection.rtl.rawValue { return true }
                if raw == NvDirection.ltr.rawValue { return false }
            }
            guard let p = scene.row(cur)?.parentId, let next = scene.index(of: p), next != cur else { break }
            cur = next; depth += 1
        }
        return false
    }

    public func visibility(_ i: Int) -> NvVisibility {
        if isDisplayNone(i) { return .hidden }
        return NvVisibility(rawValue: visualField(i) { $0.enumValue($1, NvTables.Visual.visibility) } ?? 0) ?? .inherit
    }

    /// `overflow != visible` on either axis, or a scroll container.
    public func clipsChildren(_ i: Int) -> Bool {
        if isScroll(i) { return true }
        let x = visualField(i) { $0.enumValue($1, NvTables.Visual.overflowX) } ?? 0
        let y = visualField(i) { $0.enumValue($1, NvTables.Visual.overflowY) } ?? 0
        return x != NvOverflow.visible.rawValue || y != NvOverflow.visible.rawValue
    }

    private func visualField<T>(_ i: Int, _ read: (TableReader, Int) -> T?) -> T? {
        guard let visual, let r = row(visual, i) else { return nil }
        return read(visual, r)
    }

    // MARK: Content

    /// Logical text of node `i`: what assistive technology reads. A paragraph paints from its
    /// span instead, which holds the `text-overflow` truncated text while a cut is applied.
    public func text(_ i: Int) -> String? {
        if let span = scene.paragraphSpan(forNode: i) {
            return scene.paragraphFullTextString(for: span)
        }
        return string(text, i, NvTables.Text.text)
    }
    public func isScroll(_ i: Int) -> Bool { row(scroll, i) != nil }
    public func scrollAxes(_ i: Int) -> NvScrollAxes {
        guard let scroll, let r = row(scroll, i), let raw = scroll.enumValue(r, NvTables.Scroll.axes) else { return .vertical }
        return NvScrollAxes(rawValue: raw) ?? .vertical
    }
    public func scrollFadingEdgeLength(_ i: Int) -> CGFloat {
        guard let scroll, let r = row(scroll, i), let v = scroll.f32(r, NvTables.Scroll.fadingEdgeLength), v.isFinite, v > 0 else { return 0 }
        return CGFloat(v)
    }
    public func scrollVirtualTotalWidth(_ i: Int) -> Float? {
        guard let scroll, let r = row(scroll, i), let v = scroll.f32(r, NvTables.Scroll.virtualTotalWidth), v.isFinite, v > 0 else { return nil }
        return v
    }
    public func scrollVirtualTotalHeight(_ i: Int) -> Float? {
        guard let scroll, let r = row(scroll, i), let v = scroll.f32(r, NvTables.Scroll.virtualTotalHeight), v.isFinite, v > 0 else { return nil }
        return v
    }
    public func scrollPaging(_ i: Int) -> Bool {
        guard let scroll, let r = row(scroll, i) else { return false }
        return scroll.bool(r, NvTables.Scroll.paging) == true
    }
    public func scrollSnapAxis(_ i: Int) -> NvScrollSnapAxis {
        guard let scroll, let r = row(scroll, i),
              let raw = scroll.enumValue(r, NvTables.Scroll.scrollSnapAxis)
        else { return .none_ }
        return NvScrollSnapAxis(rawValue: raw) ?? .none_
    }
    public func scrollSnapStrictness(_ i: Int) -> NvScrollSnapStrictness {
        guard let scroll, let r = row(scroll, i),
              let raw = scroll.enumValue(r, NvTables.Scroll.scrollSnapStrictness)
        else { return .proximity }
        return NvScrollSnapStrictness(rawValue: raw) ?? .proximity
    }
    public func scrollPadding(_ i: Int) -> (top: Float, right: Float, bottom: Float, left: Float) {
        guard let scroll, let r = row(scroll, i) else { return (0, 0, 0, 0) }
        return (
            Float(scroll.u32(r, NvTables.Scroll.scrollPaddingTop) ?? 0),
            Float(scroll.u32(r, NvTables.Scroll.scrollPaddingRight) ?? 0),
            Float(scroll.u32(r, NvTables.Scroll.scrollPaddingBottom) ?? 0),
            Float(scroll.u32(r, NvTables.Scroll.scrollPaddingLeft) ?? 0)
        )
    }
    public func scrollSnapAlign(_ i: Int) -> NvScrollSnapAlign {
        guard let layout, let r = row(layout, i),
              let raw = layout.enumValue(r, NvTables.Layout.scrollSnapAlign)
        else { return .none_ }
        return NvScrollSnapAlign(rawValue: raw) ?? .none_
    }
    public func scrollSnapStop(_ i: Int) -> NvScrollSnapStop {
        guard let layout, let r = row(layout, i),
              let raw = layout.enumValue(r, NvTables.Layout.scrollSnapStop)
        else { return .normal }
        return NvScrollSnapStop(rawValue: raw) ?? .normal
    }
    public func hasScrollSnapOrPaging(_ i: Int) -> Bool {
        scrollPaging(i) || scrollSnapAxis(i) != .none_
    }
    public func scrollKeyboardDismissMode(_ i: Int) -> NvKeyboardDismissMode {
        guard let scroll, let r = row(scroll, i),
              let raw = scroll.enumValue(r, NvTables.Scroll.keyboardDismissMode)
        else { return .none_ }
        return NvKeyboardDismissMode(rawValue: raw) ?? .none_
    }
    public func scrollRequestedSeq(_ i: Int) -> UInt32 {
        guard let scroll, let r = row(scroll, i) else { return 0 }
        return scroll.u32(r, NvTables.Scroll.requestedScrollSeq) ?? 0
    }
    /// Content extent of scroll container `i` (children bounds + optional virtual totals).
    public func scrollContentSize(_ i: Int) -> CGSize {
        let box = rect(i)
        let rtl = effectiveIsRtl(i)
        var minX: CGFloat = 0
        var cw = box.width, ch = box.height
        for c in paintOrderedChildren(i) {
            let cr = rect(c)
            if rtl { minX = min(minX, cr.minX - box.minX) }
            cw = max(cw, cr.maxX - box.minX)
            ch = max(ch, cr.maxY - box.minY)
        }
        if rtl { cw = max(cw, box.width - minX) }
        if let vw = scrollVirtualTotalWidth(i) { cw = max(cw, CGFloat(vw)) }
        if let vh = scrollVirtualTotalHeight(i) { ch = max(ch, CGFloat(vh)) }
        return CGSize(width: cw, height: ch)
    }
    /// In the top layer this frame (`top_layer_states == HOISTED`): the portal paints it, so it
    /// leaves its parent's children. A closed or non-hoisted overlay root stays nested (hidden
    /// through `box_kinds`); the runtime dirties the node and its parent when hoisting flips.
    public func isHoisted(_ i: Int) -> Bool {
        scene.nodeId(at: i).map { scene.topLayerState(for: $0) == .hoisted } ?? false
    }
    public func isInteractive(_ i: Int) -> Bool { row(interaction, i) != nil }

    public func isDisabled(_ i: Int) -> Bool {
        guard let interaction, let r = row(interaction, i) else { return false }
        return interaction.bool(r, NvTables.Interaction.disabled) == true
    }

    public func isSubtreeDisabled(_ i: Int) -> Bool {
        guard interaction != nil else { return false }
        var cur = i, depth = 0
        while scene.isLive(cur), depth < scene.nodeCapacity {
            if isDisabled(cur) { return true }
            guard let p = scene.row(cur)?.parentId, let n = scene.index(of: p), n != cur else { break }
            cur = n; depth += 1
        }
        return false
    }

    public func interactionEvents(_ i: Int) -> UInt32 {
        interaction.map { scene.eventSet($0, forNode: i, eventsWord: NvTables.Interaction.eventsWord) } ?? 0
    }

    public func hasInteractionEvent(_ i: Int, bit: UInt32) -> Bool {
        interaction.map { scene.hasEvent($0, forNode: i, eventsWord: NvTables.Interaction.eventsWord, bit: bit) } ?? false
    }

    // MARK: Tree

    /// `true` when node `i` has at least one live non-inline, non-hoisted child that is not
    /// `display: none` (descending through inline span wrappers to match `paintOrderedChildren`).
    public func hasVisualChildren(_ i: Int) -> Bool {
        guard let rootIds = scene.children(of: i) else { return false }
        var stack: [UnsafeBufferPointer<UInt32>] = [rootIds]
        while !stack.isEmpty {
            let kids = stack.removeLast()
            for raw in kids {
                guard let c = scene.index(of: NodeId(raw: raw)), !isHoisted(c) else { continue }
                if scene.isInline(c) {
                    if stack.count < 64, let nested = scene.children(of: c) { stack.append(nested) }
                    continue
                }
                if !isDisplayNone(c) { return true }
            }
        }
        return false
    }

    /// Live non-inline child slots of `i` in paint order (stable by `z_index`), descending through
    /// inline span wrappers so inline embedded widget boxes (`Display::InlineBlock | InlineFlex`)
    /// inside paragraph roots paint and hit-test as box children.
    public func paintOrderedChildren(_ i: Int) -> [Int] {
        guard let rootIds = scene.children(of: i) else { return [] }
        var out: [Int] = []; out.reserveCapacity(rootIds.count)
        var needsSort = false; var lastRank: Int64 = .min
        var stack: [UnsafeBufferPointer<UInt32>] = [rootIds]
        while !stack.isEmpty {
            let kids = stack.removeLast()
            for raw in kids {
                guard let c = scene.index(of: NodeId(raw: raw)), !isHoisted(c) else { continue }
                if scene.isInline(c) {
                    if stack.count < 64, let nested = scene.children(of: c) { stack.append(nested) }
                    continue
                }
                let rank = nvStickyPaintRank(zIndex: zIndex(c), isSticky: isSticky(c))
                needsSort = needsSort || rank < lastRank; lastRank = max(lastRank, rank); out.append(c)
            }
        }
        return needsSort ? out.enumerated().sorted {
            (nvStickyPaintRank(zIndex: zIndex($0.element), isSticky: isSticky($0.element)), $0.offset)
                < (nvStickyPaintRank(zIndex: zIndex($1.element), isSticky: isSticky($1.element)), $1.offset)
        }.map(\.element) : out
    }
}
