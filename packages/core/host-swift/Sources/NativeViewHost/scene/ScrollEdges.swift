import Foundation

/// Single-axis normalized 4-stop alpha mask for scroll `fadingEdgeLength`.
public struct NvFadingEdgeStops: Equatable, Sendable {
    public let p0: Float, p1: Float, p2: Float, p3: Float
    public let a0: Float, a1: Float, a2: Float, a3: Float

    /// Direction-aware single-axis fading-edge extents `(leftOrTopPx, rightOrBottomPx)` matching
    /// `nativeview_tables::compute_fading_edge_extents_rtl`.
    public static func computeExtents(
        scrollOffset: Float, contentExtent: Float, viewportExtent: Float, fadingEdgeLength: Float,
        isRtl: Bool = false
    ) -> (Float, Float) {
        guard scrollOffset.isFinite, contentExtent.isFinite, viewportExtent.isFinite, fadingEdgeLength.isFinite,
              viewportExtent > 0, fadingEdgeLength > 0
        else { return (0, 0) }
        let maxScroll = contentExtent - viewportExtent
        guard maxScroll > 0.5 else { return (0, 0) }
        let cap = min(fadingEdgeLength, viewportExtent * 0.5)
        if isRtl {
            let clamped = min(max(scrollOffset, -maxScroll), 0)
            return (min(maxScroll + clamped, cap), min(-clamped, cap))
        }
        let clamped = min(max(scrollOffset, 0), maxScroll)
        return (min(clamped, cap), min(maxScroll - clamped, cap))
    }

    /// Converts `(startPx, endPx)` over `viewportExtent` into a 4-stop alpha mask, or `nil` if inactive.
    public static func maskStops(startPx: Float, endPx: Float, viewportExtent: Float) -> NvFadingEdgeStops? {
        guard viewportExtent.isFinite, viewportExtent > 0 else { return nil }
        let s = startPx.isFinite && startPx > 0 ? min(max(startPx / viewportExtent, 0), 0.5) : 0
        let e = endPx.isFinite && endPx > 0 ? min(max(endPx / viewportExtent, 0), 0.5) : 0
        guard s > 0 || e > 0 else { return nil }
        return NvFadingEdgeStops(p0: 0, p1: s, p2: 1 - e, p3: 1, a0: s > 0 ? 0 : 1, a1: 1, a2: 1, a3: e > 0 ? 0 : 1)
    }
}

/// Two-axis scroll fading-edge stop masks resolved in one call.
public struct NvScrollFadingStops: Equatable, Sendable {
    public let x: NvFadingEdgeStops?
    public let y: NvFadingEdgeStops?
    public var isActive: Bool { x != nil || y != nil }

    public static func resolve(
        scrollX: Float, scrollY: Float, contentW: Float, contentH: Float,
        viewportW: Float, viewportH: Float, fadingEdgeLength: Float,
        allowX: Bool, allowY: Bool, isRtl: Bool = false
    ) -> NvScrollFadingStops {
        guard fadingEdgeLength.isFinite, fadingEdgeLength > 0 else { return NvScrollFadingStops(x: nil, y: nil) }
        let sx: NvFadingEdgeStops? = allowX && viewportW > 0 ? {
            let (s, e) = NvFadingEdgeStops.computeExtents(
                scrollOffset: scrollX, contentExtent: contentW, viewportExtent: viewportW,
                fadingEdgeLength: fadingEdgeLength, isRtl: isRtl
            )
            return NvFadingEdgeStops.maskStops(startPx: s, endPx: e, viewportExtent: viewportW)
        }() : nil
        let sy: NvFadingEdgeStops? = allowY && viewportH > 0 ? {
            let (s, e) = NvFadingEdgeStops.computeExtents(scrollOffset: scrollY, contentExtent: contentH, viewportExtent: viewportH, fadingEdgeLength: fadingEdgeLength)
            return NvFadingEdgeStops.maskStops(startPx: s, endPx: e, viewportExtent: viewportH)
        }() : nil
        return NvScrollFadingStops(x: sx, y: sy)
    }
}

/// Resolved viewport-multiple paging snap target `(x, y)` matching `nv::host::paging_snap_target`.
public struct NvPagingSnapTarget: Equatable, Sendable {
    public let x: Float
    public let y: Float

    public init(x: Float, y: Float) {
        self.x = x
        self.y = y
    }

    /// Nearest viewport-multiple paging snap offset along one axis, clamped to `[0, max(0, content - viewport)]`.
    public static func snapAxis(offset: Float, viewport: Float, content: Float) -> Float {
        guard offset.isFinite, viewport.isFinite, content.isFinite, viewport > 0 else {
            return offset.isFinite && offset > 0 ? offset : 0
        }
        let maxScroll = max(0, content - viewport)
        if maxScroll <= 0.5 { return 0 }
        let clamped = min(max(offset, 0), maxScroll)
        return min(max((clamped / viewport).rounded() * viewport, 0), maxScroll)
    }

    /// Paging snap target `(x, y)` respecting `NvScrollAxes`. With `isRtl`, `x` goes from `-max` to `0`.
    public static func resolve(
        axes: NvScrollAxes, x: Float, y: Float,
        viewportW: Float, viewportH: Float, contentW: Float, contentH: Float, isRtl: Bool = false
    ) -> NvPagingSnapTarget {
        let allowX = axes == .horizontal || axes == .both
        let allowY = axes == .vertical || axes == .both
        let fromStart = isRtl ? -x : x
        let pageX = allowX
            ? snapAxis(offset: fromStart, viewport: viewportW, content: contentW)
            : (fromStart.isFinite && fromStart > 0 ? fromStart : 0)
        return NvPagingSnapTarget(
            x: isRtl ? 0 - pageX : pageX,
            y: allowY ? snapAxis(offset: y, viewport: viewportH, content: contentH) : (y.isFinite && y > 0 ? y : 0)
        )
    }
}

/// The span of one snap item along a single axis (container-relative logical px).
public struct NvItemSnapSpan: Equatable, Sendable {
    public let start: Float
    public let extent: Float
    public let align: NvScrollSnapAlign
    public let stop: NvScrollSnapStop
    public let index: UInt32

    public init(start: Float, extent: Float, align: NvScrollSnapAlign, stop: NvScrollSnapStop, index: UInt32) {
        self.start = start
        self.extent = extent
        self.align = align
        self.stop = stop
        self.index = index
    }
}

/// Single-axis item-level scroll-snap parameters matching Rust `AxisSnapParams`.
public struct NvItemSnapAxisParams: Equatable, Sendable {
    public let currentOffset: Float
    public let projectedOffset: Float
    public let velocity: Float
    public let viewport: Float
    public let minOffset: Float
    public let maxOffset: Float
    public let padStart: Float
    public let padEnd: Float
    public let strictness: NvScrollSnapStrictness
    public let isRtl: Bool

    public init(
        currentOffset: Float, projectedOffset: Float, velocity: Float, viewport: Float,
        minOffset: Float, maxOffset: Float, padStart: Float = 0, padEnd: Float = 0,
        strictness: NvScrollSnapStrictness = .proximity, isRtl: Bool = false
    ) {
        self.currentOffset = currentOffset
        self.projectedOffset = projectedOffset
        self.velocity = velocity
        self.viewport = viewport
        self.minOffset = minOffset
        self.maxOffset = maxOffset
        self.padStart = padStart
        self.padEnd = padEnd
        self.strictness = strictness
        self.isRtl = isRtl
    }
}

/// Resolved single-axis snap target and 0-based snapped item index.
public struct NvItemSnapAxisResult: Equatable, Sendable {
    public let offset: Float
    public let itemIndex: UInt32

    public init(offset: Float, itemIndex: UInt32) {
        self.offset = offset
        self.itemIndex = itemIndex
    }
}

/// Resolved 2D scroll-snap landing target `(x, y)` and optional 0-based snapped item index (`0` = none).
public struct NvSceneScrollSnapResult: Equatable, Sendable {
    public let x: Float
    public let y: Float
    public let snappedX: Bool
    public let snappedY: Bool
    public let itemIndexPlusOne: UInt32

    public var snapped: Bool { snappedX || snappedY }

    public init(x: Float, y: Float, snappedX: Bool, snappedY: Bool, itemIndexPlusOne: UInt32) {
        self.x = x
        self.y = y
        self.snappedX = snappedX
        self.snappedY = snappedY
        self.itemIndexPlusOne = itemIndexPlusOne
    }
}

/// Single-source proximity threshold derived from generated `nvScrollSnapProximity*` ABI constants.
public func nvScrollSnapProximityThreshold(snapportSize: Float) -> Float {
    guard snapportSize.isFinite, snapportSize > 0 else { return 0 }
    let ratio = Float(nvScrollSnapProximityRatioNum) / Float(nvScrollSnapProximityRatioDen)
    return min(snapportSize * ratio, Float(nvScrollSnapProximityMaxPx))
}

/// Clamped target scroll offset for a single child span along one axis (matches Rust `item_snap_offset`).
public func nvItemSnapOffset(
    itemStart: Float, itemExtent: Float, align: NvScrollSnapAlign,
    viewport: Float, minOffset: Float, maxOffset: Float,
    padStart: Float = 0, padEnd: Float = 0, isRtl: Bool = false
) -> Float? {
    guard align != .none_, itemStart.isFinite, itemExtent.isFinite,
          viewport.isFinite, viewport > 0, minOffset.isFinite, maxOffset.isFinite
    else { return nil }
    let ps = padStart.isFinite ? min(max(padStart, 0), viewport) : 0
    let pe = padEnd.isFinite ? min(max(padEnd, 0), viewport - ps) : 0
    let snapportStart = ps
    let snapportEnd = max(snapportStart, viewport - pe)
    let snapportSize = snapportEnd - snapportStart
    let eff: NvScrollSnapAlign
    if isRtl {
        switch align {
        case .start: eff = .end
        case .end: eff = .start
        default: eff = align
        }
    } else {
        eff = align
    }
    let raw: Float
    switch eff {
    case .start: raw = itemStart - snapportStart
    case .center: raw = (itemStart + 0.5 * itemExtent) - (snapportStart + 0.5 * snapportSize)
    case .end: raw = (itemStart + itemExtent) - snapportEnd
    case .none_: return nil
    }
    guard raw.isFinite else { return nil }
    let lo = min(minOffset, maxOffset)
    let hi = max(minOffset, maxOffset)
    return min(max(raw, lo), hi)
}

/// Single-pass zero-allocation item-level snap target solver matching Rust `resolve_axis_snap_iter`.
public func nvResolveItemSnapAxis(
    params p: NvItemSnapAxisParams,
    forEachItem: ((NvItemSnapSpan) -> Void) -> Void
) -> NvItemSnapAxisResult? {
    let snapEps: Float = 0.5
    let tieEps: Float = 1e-4
    guard p.viewport.isFinite, p.viewport > 0, p.minOffset.isFinite, p.maxOffset.isFinite else { return nil }
    let lo = min(p.minOffset, p.maxOffset)
    let hi = max(p.minOffset, p.maxOffset)
    let origin = p.currentOffset.isFinite ? min(max(p.currentOffset, lo), hi) : lo
    let projected = p.projectedOffset.isFinite ? min(max(p.projectedOffset, lo), hi) : origin
    let ps = p.padStart.isFinite ? min(max(p.padStart, 0), p.viewport) : 0
    let pe = p.padEnd.isFinite ? min(max(p.padEnd, 0), p.viewport - ps) : 0
    let snapportSize = max(0, p.viewport - ps - pe)
    let movingForward = projected > origin + snapEps
    let movingBackward = projected < origin - snapEps

    var best: (dist: Float, result: NvItemSnapAxisResult)? = nil
    var barrier: NvItemSnapAxisResult? = nil

    forEachItem { item in
        guard let target = nvItemSnapOffset(
            itemStart: item.start, itemExtent: item.extent, align: item.align,
            viewport: p.viewport, minOffset: lo, maxOffset: hi,
            padStart: ps, padEnd: pe, isRtl: p.isRtl
        ) else { return }
        let dist = abs(target - projected)
        if let cur = best {
            if dist + tieEps < cur.dist || (abs(dist - cur.dist) <= tieEps && item.index < cur.result.itemIndex) {
                best = (dist, NvItemSnapAxisResult(offset: target, itemIndex: item.index))
            }
        } else {
            best = (dist, NvItemSnapAxisResult(offset: target, itemIndex: item.index))
        }
        if item.stop == .always {
            if movingForward && target > origin + snapEps && target < projected - snapEps {
                if let b = barrier {
                    if target + tieEps < b.offset || (abs(target - b.offset) <= tieEps && item.index < b.itemIndex) {
                        barrier = NvItemSnapAxisResult(offset: target, itemIndex: item.index)
                    }
                } else {
                    barrier = NvItemSnapAxisResult(offset: target, itemIndex: item.index)
                }
            } else if movingBackward && target < origin - snapEps && target > projected + snapEps {
                if let b = barrier {
                    if target > b.offset + tieEps || (abs(target - b.offset) <= tieEps && item.index < b.itemIndex) {
                        barrier = NvItemSnapAxisResult(offset: target, itemIndex: item.index)
                    }
                } else {
                    barrier = NvItemSnapAxisResult(offset: target, itemIndex: item.index)
                }
            }
        }
    }

    if let barrier { return barrier }
    guard let best else { return nil }
    if p.strictness == .proximity && best.dist > nvScrollSnapProximityThreshold(snapportSize: snapportSize) {
        return nil
    }
    return best.result
}
