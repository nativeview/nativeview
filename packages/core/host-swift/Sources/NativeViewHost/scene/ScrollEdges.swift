import Foundation

/// Single-axis normalized 4-stop alpha mask for scroll `fadingEdgeLength`.
public struct NvFadingEdgeStops: Equatable, Sendable {
    public let p0: Float, p1: Float, p2: Float, p3: Float
    public let a0: Float, a1: Float, a2: Float, a3: Float

    /// Computes `(startFadePx, endFadePx)` matching `nativeview_tables::compute_fading_edge_extents`.
    public static func computeExtents(
        scrollOffset: Float, contentExtent: Float, viewportExtent: Float, fadingEdgeLength: Float
    ) -> (Float, Float) {
        guard scrollOffset.isFinite, contentExtent.isFinite, viewportExtent.isFinite, fadingEdgeLength.isFinite,
              viewportExtent > 0, fadingEdgeLength > 0
        else { return (0, 0) }
        let maxScroll = contentExtent - viewportExtent
        guard maxScroll > 0.5 else { return (0, 0) }
        let clamped = min(max(scrollOffset, 0), maxScroll)
        let cap = min(fadingEdgeLength, viewportExtent * 0.5)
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
        allowX: Bool, allowY: Bool
    ) -> NvScrollFadingStops {
        guard fadingEdgeLength.isFinite, fadingEdgeLength > 0 else { return NvScrollFadingStops(x: nil, y: nil) }
        let sx: NvFadingEdgeStops? = allowX && viewportW > 0 ? {
            let (s, e) = NvFadingEdgeStops.computeExtents(scrollOffset: scrollX, contentExtent: contentW, viewportExtent: viewportW, fadingEdgeLength: fadingEdgeLength)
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

    /// Paging snap target `(x, y)` respecting `NvScrollAxes`.
    public static func resolve(
        axes: NvScrollAxes, x: Float, y: Float,
        viewportW: Float, viewportH: Float, contentW: Float, contentH: Float
    ) -> NvPagingSnapTarget {
        let allowX = axes == .horizontal || axes == .both
        let allowY = axes == .vertical || axes == .both
        return NvPagingSnapTarget(
            x: allowX ? snapAxis(offset: x, viewport: viewportW, content: contentW) : (x.isFinite && x > 0 ? x : 0),
            y: allowY ? snapAxis(offset: y, viewport: viewportH, content: contentH) : (y.isFinite && y > 0 ? y : 0)
        )
    }
}
