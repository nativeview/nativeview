/// Single-source zero-allocation CSS `position: sticky` solver for Swift hosts (watchOS / Apple),
/// mirroring `nativeview_tables::layout_ext::clamp_sticky_axis` bit-for-bit.

private let nvStickyMaxWalkDepth = Int(nvMaxTreeDepth)

/// Mirrors `nativeview_tables::layout_ext::clamp_sticky_axis` bit-for-bit (CSS Position 3 §3.5).
@inlinable
public func nvClampStickyAxis(
    itemPos: Float, itemSize: Float,
    cbPos: Float, cbSize: Float,
    vpPos: Float, vpSize: Float,
    scroll: Float,
    minInset: Float?, maxInset: Float?,
    startWins: Bool
) -> Float {
    var effMin = minInset.flatMap { $0.isFinite ? $0 : nil }
    var effMax = maxInset.flatMap { $0.isFinite ? $0 : nil }
    if effMin == nil && effMax == nil { return 0 }
    let ip = itemPos.isFinite ? itemPos : 0
    let isz = itemSize.isFinite && itemSize > 0 ? itemSize : 0
    let cp = cbPos.isFinite ? cbPos : 0
    let csz = cbSize.isFinite && cbSize > 0 ? cbSize : 0
    let vp = vpPos.isFinite ? vpPos : 0
    let vsz = vpSize.isFinite && vpSize > 0 ? vpSize : 0
    let sc = scroll.isFinite ? scroll : 0

    let cbMin = cp
    let cbMax = max(cp + csz - isz, cbMin)
    let minDelta = min(cbMin - ip, 0)
    let maxDelta = max(cbMax - ip, 0)
    let visStart = vp + sc
    let visEnd = vp + vsz + sc

    let minR = effMin ?? 0
    let maxR = effMax ?? 0
    if vsz - minR - maxR < isz {
        if startWins {
            if effMin != nil && effMax != nil { return min(maxDelta, max(minDelta, (visStart + minR) - ip)) }
            if effMax != nil { effMax = vsz - minR - isz }
        } else {
            if effMin != nil && effMax != nil { return min(maxDelta, max(minDelta, (visEnd - maxR - isz) - ip)) }
            if effMin != nil { effMin = vsz - maxR - isz }
        }
    }

    var delta: Float = 0
    if let inset = effMax {
        let want = (visEnd - inset - isz) - ip
        if delta > want { delta = max(want, minDelta) }
    }
    if let inset = effMin {
        let want = (visStart + inset) - ip
        if delta < want { delta = min(want, maxDelta) }
    }
    return delta
}

/// True when node slot `index` is a non-hoisted box with `Position::Sticky`.
public func nvIsStickyNode<V: SceneViewABI>(
    _ scene: SceneReader<V>, layout: TableReader?, at index: Int
) -> Bool {
    guard let layout, scene.isLive(index) else { return false }
    let kind = scene.facts.boxKindsAt(UInt32(index))
    guard kind != UInt8(nvBoxKindNone), kind != UInt8(nvBoxKindContents),
          scene.facts.topLayerStatesAt(UInt32(index)) != UInt8(nvTopLayerStateHoisted),
          let r = scene.tableRow(layout, forNode: index),
          let pos = layout.enumValue(r, NvTables.Layout.position)
    else { return false }
    return pos == NvPosition.sticky.rawValue
}

/// CSS 2.1 Appendix E sibling paint rank: `z < 0` < `(z == 0, non-sticky)` < `(z == 0, sticky)` < `z > 0`.
@inlinable
public func nvStickyPaintRank(zIndex: Int32, isSticky: Bool) -> Int64 {
    (Int64(zIndex) << 1) | ((zIndex == 0 && isSticky) ? 1 : 0)
}

@inline(__always)
private func resolveStickyInset(_ len: LengthValue?, axis: Float, vw: Float, vh: Float) -> Float? {
    guard let len, len.value.isFinite else { return nil }
    switch len.unit {
    case .points: return len.value
    case .percent: return axis * (len.value / 100)
    case .vw, .cqw, .cqi: return vw * (len.value / 100)
    case .vh, .dvh, .svh, .lvh, .cqh, .cqb: return vh * (len.value / 100)
    case .vmin: return min(vw, vh) * (len.value / 100)
    case .vmax: return max(vw, vh) * (len.value / 100)
    default: return nil
    }
}

private func stickyBoxParent<V: SceneViewABI>(_ scene: SceneReader<V>, of index: Int) -> Int? {
    var raw = scene.row(index)?.parent ?? 0
    for _ in 0..<nvStickyMaxWalkDepth where raw != 0 {
        guard let p = scene.index(of: NodeId(raw: raw)) else { return nil }
        if p == 1 || scene.facts.boxKindsAt(UInt32(p)) != UInt8(nvBoxKindContents) { return p }
        raw = scene.row(p)?.parent ?? 0
    }
    return nil
}

/// Whether slot `index` is a CSS scroll container: `Scroll.axes`, or `overflow: scroll | auto | hidden`.
/// `overflow: clip` is none. The port of `StyleCascade::is_scroll_box`.
func nvIsScrollBox<V: SceneViewABI>(
    _ scene: SceneReader<V>, visual: TableReader?, scroll: TableReader?, at index: Int
) -> Bool {
    if let scroll, let sr = scene.tableRow(scroll, forNode: index),
       let axes = scroll.enumValue(sr, NvTables.Scroll.axes),
       axes != NvScrollAxes.none_.rawValue { return true }
    if let visual, let vr = scene.tableRow(visual, forNode: index) {
        let traps: (UInt32) -> Bool = {
            $0 == NvOverflow.scroll.rawValue || $0 == NvOverflow.auto.rawValue || $0 == NvOverflow.hidden.rawValue
        }
        if let ox = visual.enumValue(vr, NvTables.Visual.overflowX), traps(ox) { return true }
        if let oy = visual.enumValue(vr, NvTables.Visual.overflowY), traps(oy) { return true }
    }
    return false
}

private func scrollerContentBounds<V: SceneViewABI>(
    _ scene: SceneReader<V>, scroll: TableReader?, scrollerIdx: Int, vp: V.Rect, isRtl: Bool
) -> (x: Float, y: Float, w: Float, h: Float) {
    var minX: Float = 0, maxW = vp.width, maxH = vp.height
    if let scroll, let sr = scene.tableRow(scroll, forNode: scrollerIdx) {
        if let vw = scroll.f32(sr, NvTables.Scroll.virtualTotalWidth), vw.isFinite { maxW = max(maxW, vw) }
        if let vh = scroll.f32(sr, NvTables.Scroll.virtualTotalHeight), vh.isFinite { maxH = max(maxH, vh) }
    }
    withUnsafeTemporaryAllocation(of: Int.self, capacity: nvStickyMaxWalkDepth * 2) { buf in
        var sp = 1
        buf[0] = scrollerIdx
        buf[nvStickyMaxWalkDepth] = 0
        let budget = scene.nodeCapacity
        var visited = 0
        while sp > 0 && visited < budget {
            let top = sp - 1
            let p = buf[top]
            let k = buf[nvStickyMaxWalkDepth + top]
            guard let kids = scene.children(of: p), k < kids.count else { sp -= 1; continue }
            buf[nvStickyMaxWalkDepth + top] = k + 1
            visited += 1
            guard let c = scene.index(of: NodeId(raw: kids[k])),
                  scene.facts.topLayerStatesAt(UInt32(c)) != UInt8(nvTopLayerStateHoisted) else { continue }
            let bk = scene.facts.boxKindsAt(UInt32(c))
            if bk == UInt8(nvBoxKindNone) { continue }
            if bk == UInt8(nvBoxKindContents) {
                if sp < nvStickyMaxWalkDepth, let sub = scene.children(of: c), !sub.isEmpty {
                    buf[sp] = c
                    buf[nvStickyMaxWalkDepth + sp] = 0
                    sp += 1
                }
                continue
            }
            guard let cr = scene.rect(c) else { continue }
            let rx = cr.x - vp.x
            if isRtl { minX = min(minX, rx) }
            maxW = max(maxW, rx + cr.width)
            maxH = max(maxH, (cr.y - vp.y) + cr.height)
        }
    }
    let cw = isRtl ? max(maxW, vp.width - minX) : maxW
    return (isRtl ? vp.x + minX : vp.x, vp.y, max(cw, 0), max(maxH, 0))
}

/// Resolves sticky `(dx, dy)` for slot `index` in one O(depth) stack-allocated outermost-first pass.
public func nvComputeSceneStickyOffset<V: SceneViewABI>(
    _ scene: SceneReader<V>,
    layout: TableReader?,
    visual: TableReader?,
    scroll: TableReader?,
    at index: Int,
    scrollOffset: (NodeId) -> (x: Float, y: Float)
) -> (dx: Float, dy: Float) {
    guard nvIsStickyNode(scene, layout: layout, at: index),
          let layout,
          let parentIdx = stickyBoxParent(scene, of: index)
    else { return (0, 0) }

    return withUnsafeTemporaryAllocation(of: Int.self, capacity: nvStickyMaxWalkDepth) { chain in
        var scrollerIdx = 1
        var chainLen = 0
        var cur: Int? = parentIdx
        for _ in 0..<nvStickyMaxWalkDepth {
            guard let c = cur else { break }
            let offset: (x: Float, y: Float) = scene.nodeId(at: c).map(scrollOffset) ?? (0, 0)
            if offset.x != 0 || offset.y != 0 || nvIsScrollBox(scene, visual: visual, scroll: scroll, at: c) {
                scrollerIdx = c
                break
            }
            if nvIsStickyNode(scene, layout: layout, at: c) && chainLen < nvStickyMaxWalkDepth {
                chain[chainLen] = c
                chainLen += 1
            }
            cur = stickyBoxParent(scene, of: c)
        }
        guard let vp = scene.rect(scrollerIdx), let scrollerId = scene.nodeId(at: scrollerIdx) else { return (0, 0) }
        let surf = scene.rect(1) ?? vp
        let sc = scrollOffset(scrollerId)
        let rtl = scene.facts.layoutDirectionAt(UInt32(scrollerIdx)) == UInt8(nvLayoutDirRtl)

        func evalOne(_ idx: Int, parent pIdx: Int, shiftX: Float, shiftY: Float) -> (dx: Float, dy: Float) {
            guard let lRow = scene.tableRow(layout, forNode: idx),
                  let item = scene.rect(idx) else { return (0, 0) }
            let top = resolveStickyInset(layout.length(lRow, NvTables.Layout.insetTop), axis: vp.height, vw: surf.width, vh: surf.height)
            let right = resolveStickyInset(layout.length(lRow, NvTables.Layout.insetRight), axis: vp.width, vw: surf.width, vh: surf.height)
            let bottom = resolveStickyInset(layout.length(lRow, NvTables.Layout.insetBottom), axis: vp.height, vw: surf.width, vh: surf.height)
            let left = resolveStickyInset(layout.length(lRow, NvTables.Layout.insetLeft), axis: vp.width, vw: surf.width, vh: surf.height)
            if top == nil && right == nil && bottom == nil && left == nil { return (0, 0) }
            let cb: (x: Float, y: Float, w: Float, h: Float)
            if pIdx == scrollerIdx {
                cb = scrollerContentBounds(scene, scroll: scroll, scrollerIdx: scrollerIdx, vp: vp, isRtl: rtl)
            } else if let r = scene.rect(pIdx) {
                cb = (r.x, r.y, r.width, r.height)
            } else {
                return (0, 0)
            }
            return (
                nvClampStickyAxis(
                    itemPos: item.x + shiftX, itemSize: item.width, cbPos: cb.x + shiftX, cbSize: cb.w,
                    vpPos: vp.x, vpSize: vp.width, scroll: sc.x, minInset: left, maxInset: right, startWins: !rtl
                ),
                nvClampStickyAxis(
                    itemPos: item.y + shiftY, itemSize: item.height, cbPos: cb.y + shiftY, cbSize: cb.h,
                    vpPos: vp.y, vpSize: vp.height, scroll: sc.y, minInset: top, maxInset: bottom, startWins: true
                )
            )
        }

        var ancDx: Float = 0, ancDy: Float = 0
        for k in stride(from: chainLen - 1, through: 0, by: -1) {
            let aIdx = chain[k]
            if let aParent = stickyBoxParent(scene, of: aIdx) {
                let ao = evalOne(aIdx, parent: aParent, shiftX: ancDx, shiftY: ancDy)
                ancDx += ao.dx; ancDy += ao.dy
            }
        }
        return evalOne(index, parent: parentIdx, shiftX: ancDx, shiftY: ancDy)
    }
}
