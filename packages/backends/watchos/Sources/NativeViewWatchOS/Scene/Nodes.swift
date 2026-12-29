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
    public func borderStyle(_ i: Int) -> NvBorderStyle { enumField(visual, i, NvTables.Visual.borderStyle, default: .solid) }
    public func outlineStyle(_ i: Int) -> NvBorderStyle { enumField(visual, i, NvTables.Visual.outlineStyle, default: .solid) }
    public func boxBordersId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.boxBorders) }
    public func isRtl(_ i: Int) -> Bool {
        guard let layout else { return false }
        return walkAncestors(i) { cur in
            guard let r = row(layout, cur), let raw = layout.enumValue(r, NvTables.Layout.direction) else { return nil }
            if raw == NvDirection.rtl.rawValue { return true }
            if raw == NvDirection.ltr.rawValue { return false }
            return nil
        } ?? false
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
    public func mixBlendMode(_ i: Int) -> NvBlendMode { enumField(visual, i, NvTables.Visual.mixBlendMode, default: .normal) }
    public func maskImageResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.maskImage) }
    public func cornerCurveContinuous(_ i: Int) -> Bool {
        (visualField(i) { $0.enumValue($1, NvTables.Visual.cornerCurve) } ?? 0) == NvCornerCurve.continuous.rawValue
    }
    public func clipPathResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.clipPath) }
    public func borderShapeResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.borderShape) }
    public func filterResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.filter) }
    public func backdropFilterResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.backdropFilter) }
    public func boxShadowsResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.boxShadows) }
    public func backgroundFillResourceId(_ i: Int) -> UInt32 { visualU32(i, NvTables.Visual.backgroundFill) }
    public func outlineColor(_ i: Int) -> NvColor? { NvColor(visualField(i) { $0.color($1, NvTables.Visual.outlineColor) }) }
    public func outlineWidth(_ i: Int) -> CGFloat { CGFloat(max(0, visualField(i) { $0.f32($1, NvTables.Visual.outlineWidth) } ?? 0)) }
    public func outlineOffset(_ i: Int) -> CGFloat {
        let v = visualField(i) { $0.f32($1, NvTables.Visual.outlineOffset) } ?? 0
        return v.isFinite ? CGFloat(v) : 0
    }
    public func opacity(_ i: Int) -> Double { Double(min(1, max(0, visualField(i) { $0.f32($1, NvTables.Visual.opacity) } ?? 1))) }
    /// The node's sealed `nv.transform` (identity without a row).
    public func transform2D(_ i: Int) -> NvTransform2D { tableField(transform, i) { NvTransform2D($0, row: $1) } ?? .identity }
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
        (i >= 0 && UInt32(scene.facts.layoutDirectionAt(UInt32(i))) == nvLayoutDirRtl) || isRtl(i)
    }

    public func visibility(_ i: Int) -> NvVisibility {
        isDisplayNone(i) ? .hidden : enumField(visual, i, NvTables.Visual.visibility, default: .inherit)
    }

    /// `overflow != visible` on either axis, or a scroll container.
    public func clipsChildren(_ i: Int) -> Bool {
        if isScroll(i) { return true }
        let x = visualField(i) { $0.enumValue($1, NvTables.Visual.overflowX) } ?? 0
        let y = visualField(i) { $0.enumValue($1, NvTables.Visual.overflowY) } ?? 0
        return x != NvOverflow.visible.rawValue || y != NvOverflow.visible.rawValue
    }

    @inline(__always)
    private func tableField<T>(_ table: TableReader?, _ i: Int, _ read: (TableReader, Int) -> T?) -> T? {
        guard let table, let r = row(table, i) else { return nil }
        return read(table, r)
    }

    @inline(__always)
    private func visualField<T>(_ i: Int, _ read: (TableReader, Int) -> T?) -> T? {
        tableField(visual, i, read)
    }

    @inline(__always)
    private func visualU32(_ i: Int, _ f: FieldSpec) -> UInt32 {
        visualField(i) { $0.u32($1, f) } ?? 0
    }

    @inline(__always)
    private func enumField<E: RawRepresentable>(
        _ table: TableReader?, _ i: Int, _ f: FieldSpec, default fallback: E
    ) -> E where E.RawValue == UInt32 {
        tableField(table, i) { $0.enumValue($1, f) }.flatMap(E.init(rawValue:)) ?? fallback
    }

    @inline(__always)
    private func positiveScrollFloat(_ i: Int, _ f: FieldSpec) -> Float? {
        guard let v = tableField(scroll, i, { $0.f32($1, f) }), v.isFinite, v > 0 else { return nil }
        return v
    }

    /// Walks live ancestors from node `i` upward, stopping at the first non-nil result or cycle bound.
    @inline(__always)
    internal func walkAncestors<R>(_ i: Int, _ body: (Int) -> R?) -> R? {
        var cur = i
        var depth = 0
        while scene.isLive(cur), depth < scene.nodeCapacity {
            if let found = body(cur) { return found }
            guard let p = scene.row(cur)?.parentId, let next = scene.index(of: p), next != cur else { break }
            cur = next
            depth += 1
        }
        return nil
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
    public func scrollAxes(_ i: Int) -> NvScrollAxes { enumField(scroll, i, NvTables.Scroll.axes, default: .vertical) }
    public func scrollFadingEdgeLength(_ i: Int) -> CGFloat { CGFloat(positiveScrollFloat(i, NvTables.Scroll.fadingEdgeLength) ?? 0) }
    public func scrollVirtualTotalWidth(_ i: Int) -> Float? { positiveScrollFloat(i, NvTables.Scroll.virtualTotalWidth) }
    public func scrollVirtualTotalHeight(_ i: Int) -> Float? { positiveScrollFloat(i, NvTables.Scroll.virtualTotalHeight) }
    public func scrollPaging(_ i: Int) -> Bool { tableField(scroll, i) { $0.bool($1, NvTables.Scroll.paging) } == true }
    public func scrollSnapAxis(_ i: Int) -> NvScrollSnapAxis { enumField(scroll, i, NvTables.Scroll.scrollSnapAxis, default: .none_) }
    public func scrollSnapStrictness(_ i: Int) -> NvScrollSnapStrictness { enumField(scroll, i, NvTables.Scroll.scrollSnapStrictness, default: .proximity) }
    public func scrollPadding(_ i: Int) -> (top: Float, right: Float, bottom: Float, left: Float) {
        tableField(scroll, i) { s, r in
            (
                Float(s.u32(r, NvTables.Scroll.scrollPaddingTop) ?? 0),
                Float(s.u32(r, NvTables.Scroll.scrollPaddingRight) ?? 0),
                Float(s.u32(r, NvTables.Scroll.scrollPaddingBottom) ?? 0),
                Float(s.u32(r, NvTables.Scroll.scrollPaddingLeft) ?? 0)
            )
        } ?? (0, 0, 0, 0)
    }
    public func scrollSnapAlign(_ i: Int) -> NvScrollSnapAlign { enumField(layout, i, NvTables.Layout.scrollSnapAlign, default: .none_) }
    public func scrollSnapStop(_ i: Int) -> NvScrollSnapStop { enumField(layout, i, NvTables.Layout.scrollSnapStop, default: .normal) }
    public func hasScrollSnapOrPaging(_ i: Int) -> Bool { scrollPaging(i) || scrollSnapAxis(i) != .none_ }
    public func scrollKeyboardDismissMode(_ i: Int) -> NvKeyboardDismissMode { enumField(scroll, i, NvTables.Scroll.keyboardDismissMode, default: .none_) }
    public func scrollRequestedSeq(_ i: Int) -> UInt32 { tableField(scroll, i) { $0.u32($1, NvTables.Scroll.requestedScrollSeq) } ?? 0 }
    /// Content extent of scroll container `i` (children bounds + optional virtual totals).
    public func scrollContentSize(_ i: Int) -> CGSize {
        let box = rect(i)
        let rtl = effectiveIsRtl(i)
        var minX: CGFloat = 0
        var cw = box.width
        var ch = box.height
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
        tableField(interaction, i) { $0.bool($1, NvTables.Interaction.disabled) } == true
    }

    public func isSubtreeDisabled(_ i: Int) -> Bool {
        guard interaction != nil else { return false }
        return walkAncestors(i) { isDisabled($0) ? true : nil } ?? false
    }

    public func interactionEvents(_ i: Int) -> UInt32 {
        interaction.map { scene.eventSet($0, forNode: i, eventsWord: NvTables.Interaction.eventsWord) } ?? 0
    }

    public func hasInteractionEvent(_ i: Int, bit: UInt32) -> Bool {
        interaction.map { scene.hasEvent($0, forNode: i, eventsWord: NvTables.Interaction.eventsWord, bit: bit) } ?? false
    }

    // MARK: Tree

    private func forEachVisualChild(_ i: Int, _ visit: (Int) -> Bool) {
        guard let rootIds = scene.children(of: i) else { return }
        var stack: [UnsafeBufferPointer<UInt32>] = [rootIds]
        while !stack.isEmpty {
            let kids = stack.removeLast()
            for raw in kids {
                guard let c = scene.index(of: NodeId(raw: raw)), !isHoisted(c) else { continue }
                if scene.isInline(c) {
                    if stack.count < 64, let nested = scene.children(of: c) { stack.append(nested) }
                    continue
                }
                if !visit(c) { return }
            }
        }
    }

    /// `true` when node `i` has at least one live non-inline, non-hoisted child that is not
    /// `display: none` (descending through inline span wrappers to match `paintOrderedChildren`).
    public func hasVisualChildren(_ i: Int) -> Bool {
        var found = false
        forEachVisualChild(i) { c in
            guard isDisplayNone(c) else {
                found = true
                return false
            }
            return true
        }
        return found
    }

    /// Live non-inline child slots of `i` in paint order (stable by `z_index`), descending through
    /// inline span wrappers so inline embedded widget boxes (`Display::InlineBlock | InlineFlex`)
    /// inside paragraph roots paint and hit-test as box children.
    public func paintOrderedChildren(_ i: Int) -> [Int] {
        var out: [Int] = []
        if let rootIds = scene.children(of: i) { out.reserveCapacity(rootIds.count) }
        var needsSort = false
        var lastRank: Int64 = .min
        forEachVisualChild(i) { c in
            let rank = nvStickyPaintRank(zIndex: zIndex(c), isSticky: isSticky(c))
            if rank < lastRank { needsSort = true }
            lastRank = max(lastRank, rank)
            out.append(c)
            return true
        }
        return needsSort ? out.enumerated().sorted {
            (nvStickyPaintRank(zIndex: zIndex($0.element), isSticky: isSticky($0.element)), $0.offset)
                < (nvStickyPaintRank(zIndex: zIndex($1.element), isSticky: isSticky($1.element)), $1.offset)
        }.map(\.element) : out
    }
}
