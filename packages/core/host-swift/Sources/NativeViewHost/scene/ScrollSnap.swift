// Where scrolling of a container comes to rest: its snap items in a published scene, and paging.

/// Calls `body` with every snap item of scroll container `container` in document order, `item` from 0
/// (zero heap allocations).
///
/// As in CSS, an item belongs to its nearest scroll container, however many boxes are between them. The
/// walk goes down through every box without `scroll-snap-align`, and leaves out what `display: none` hides
/// (`display: contents` has no box, but its children do), what does not scroll with the container
/// (`position: fixed` and top-layer nodes), what is in a nested scroll container (which can be an item
/// itself), and what is in another item: nested snap areas are not supported.
///
/// The port of `nativeview_layout::for_each_snap_item` ([INV:scroll-snap-conformance]).
public func nvForEachSnapItem<V: SceneViewABI>(
    _ scene: SceneReader<V>, layout: TableReader?, visual: TableReader?, scroll: TableReader?, container: Int,
    _ body: (_ index: Int, _ align: NvScrollSnapAlign, _ stop: NvScrollSnapStop, _ item: UInt32) -> Void
) {
    guard let layout else { return }
    var count: UInt32 = 0
    func walk(_ parent: Int, depth: UInt32) {
        guard depth <= nvMaxTreeDepth, let kids = scene.children(of: parent) else { return }
        for raw in kids {
            guard let i = scene.index(of: NodeId(raw: raw)) else { continue }
            let kind = scene.facts.boxKindsAt(UInt32(i))
            if kind == UInt8(nvBoxKindNone) || scene.facts.topLayerStatesAt(UInt32(i)) == UInt8(nvTopLayerStateHoisted) {
                continue
            }
            if kind != UInt8(nvBoxKindContents) {
                if let r = scene.tableRow(layout, forNode: i) {
                    if layout.enumValue(r, NvTables.Layout.position) == NvPosition.fixed.rawValue { continue }
                    let align = layout.enumValue(r, NvTables.Layout.scrollSnapAlign).flatMap(NvScrollSnapAlign.init(rawValue:))
                    if let align, align != .none_ {
                        let stop = layout.enumValue(r, NvTables.Layout.scrollSnapStop).flatMap(NvScrollSnapStop.init(rawValue:))
                        body(i, align, stop ?? .normal, count)
                        count += 1
                        continue
                    }
                }
                if nvIsScrollBox(scene, visual: visual, scroll: scroll, at: i) { continue }
            }
            walk(i, depth: depth + 1)
        }
    }
    walk(container, depth: 0)
}

/// Where a gesture that ends at `current`, and would come to rest at `projected`, comes to rest in scroll
/// container `container`: on a snap item, on a page, or where it would. Horizontal offsets of a
/// right-to-left container go from `-max` to `0`.
public func nvResolveSceneScrollSnap<V: SceneViewABI>(
    _ scene: SceneReader<V>, layout: TableReader?, visual: TableReader?, scroll: TableReader?, container: Int,
    content: (width: Float, height: Float), current: (x: Float, y: Float), projected: (x: Float, y: Float)
) -> NvSceneScrollSnapResult {
    guard let scroll, let row = scene.tableRow(scroll, forNode: container), let port = scene.rect(container) else {
        return NvSceneScrollSnapResult(x: projected.x, y: projected.y, snappedX: false, snappedY: false, itemIndexPlusOne: 0)
    }
    let isRtl = scene.facts.layoutDirectionAt(UInt32(container)) == UInt8(nvLayoutDirRtl)
    let maxX = max(0, content.width - port.width), maxY = max(0, content.height - port.height)
    let xs: ClosedRange<Float> = isRtl ? -maxX...0 : 0...maxX
    let ys: ClosedRange<Float> = 0...maxY
    func clamp(_ v: Float, _ range: ClosedRange<Float>) -> Float {
        v.isFinite ? min(max(v, range.lowerBound), range.upperBound) : 0
    }
    let from = (x: clamp(current.x, xs), y: clamp(current.y, ys))
    let to = (x: clamp(projected.x, xs), y: clamp(projected.y, ys))
    let axes = scroll.enumValue(row, NvTables.Scroll.axes).flatMap(NvScrollAxes.init(rawValue:)) ?? .vertical
    let scrollsX = (axes == .horizontal || axes == .both) && port.width > 0
    let scrollsY = (axes == .vertical || axes == .both) && port.height > 0
    let snapAxis = scroll.enumValue(row, NvTables.Scroll.scrollSnapAxis).flatMap(NvScrollSnapAxis.init(rawValue:)) ?? .none_

    if snapAxis == .none_ {
        guard scroll.bool(row, NvTables.Scroll.paging) == true else {
            return NvSceneScrollSnapResult(x: to.x, y: to.y, snappedX: false, snappedY: false, itemIndexPlusOne: 0)
        }
        let page = NvPagingSnapTarget.resolve(
            axes: axes, x: to.x, y: to.y, viewportW: port.width, viewportH: port.height,
            contentW: content.width, contentH: content.height, isRtl: isRtl
        )
        return NvSceneScrollSnapResult(x: page.x, y: page.y, snappedX: scrollsX, snappedY: scrollsY, itemIndexPlusOne: 0)
    }

    let strictness = scroll.enumValue(row, NvTables.Scroll.scrollSnapStrictness)
        .flatMap(NvScrollSnapStrictness.init(rawValue:)) ?? .proximity
    func padding(_ field: FieldSpec) -> Float { Float(scroll.u32(row, field) ?? 0) }
    func rest(_ params: NvItemSnapAxisParams, _ span: (V.Rect) -> (start: Float, extent: Float)) -> NvItemSnapAxisResult? {
        nvResolveItemSnapAxis(params: params) { emit in
            nvForEachSnapItem(scene, layout: layout, visual: visual, scroll: scroll, container: container) { i, align, stop, item in
                guard let box = scene.rect(i) else { return }
                let (start, extent) = span(box)
                emit(NvItemSnapSpan(start: start, extent: extent, align: align, stop: stop, index: item))
            }
        }
    }

    let onX = !scrollsX || snapAxis == .y ? nil : rest(
        NvItemSnapAxisParams(
            currentOffset: from.x, projectedOffset: to.x, velocity: to.x - from.x, viewport: port.width,
            minOffset: xs.lowerBound, maxOffset: xs.upperBound,
            padStart: padding(NvTables.Scroll.scrollPaddingLeft), padEnd: padding(NvTables.Scroll.scrollPaddingRight),
            strictness: strictness, isRtl: isRtl
        )
    ) { ($0.x - port.x, $0.width) }
    let onY = !scrollsY || snapAxis == .x ? nil : rest(
        NvItemSnapAxisParams(
            currentOffset: from.y, projectedOffset: to.y, velocity: to.y - from.y, viewport: port.height,
            minOffset: ys.lowerBound, maxOffset: ys.upperBound,
            padStart: padding(NvTables.Scroll.scrollPaddingTop), padEnd: padding(NvTables.Scroll.scrollPaddingBottom),
            strictness: strictness
        )
    ) { ($0.y - port.y, $0.height) }

    // The item of the axis that moved more.
    let isAlongX = onX != nil && (onY == nil || abs(to.x - from.x) >= abs(to.y - from.y))
    let item = (isAlongX ? onX : onY).map { $0.itemIndex + 1 } ?? 0
    return NvSceneScrollSnapResult(
        x: onX?.offset ?? to.x, y: onY?.offset ?? to.y, snappedX: onX != nil, snappedY: onY != nil, itemIndexPlusOne: item
    )
}
