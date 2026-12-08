import Foundation

/// One normalized `(x, y)` vertex of a `clip-path: polygon(...)` shape.
public struct NvClipPoint: Equatable, Sendable {
    public let x: Float
    public let y: Float
    public init(x: Float, y: Float) { self.x = x; self.y = y }
}

/// Decoded `nv.res.clip_path` matching `nativeview_tables::ClipShape` wire encoding.
public enum NvClipShape: Equatable, Sendable {
    case none
    case inset(top: Float, right: Float, bottom: Float, left: Float, radius: Float)
    case circle(cx: Float, cy: Float, radius: Float)
    case ellipse(cx: Float, cy: Float, rx: Float, ry: Float)
    case polygon([NvClipPoint])

    public static let resourceKind: Key64 = NvTables.Visual.clipPathResourceKind
    public var isActive: Bool { if case .none = self { return false }; return true }

    public static func decode(_ bytes: [UInt8]) -> NvClipShape? {
        guard (bytes.count & 3) == 0, bytes.count >= 4 else { return nil }
        var at = 0
        func nextU32() -> UInt32? {
            guard at + 4 <= bytes.count else { return nil }
            let v = UInt32(bytes[at]) | (UInt32(bytes[at + 1]) << 8)
                | (UInt32(bytes[at + 2]) << 16) | (UInt32(bytes[at + 3]) << 24)
            at += 4
            return v
        }
        func nextF32() -> Float? { nextU32().map(Float.init(bitPattern:)) }
        guard let tag = nextU32() else { return nil }
        switch tag {
        case 0:
            return at == bytes.count ? NvClipShape.none : nil
        case 1:
            guard let t = nextF32(), let r = nextF32(), let b = nextF32(), let l = nextF32(), let rad = nextF32(),
                  at == bytes.count, t.isFinite, r.isFinite, b.isFinite, l.isFinite, rad.isFinite, rad >= 0
            else { return nil }
            return .inset(top: t, right: r, bottom: b, left: l, radius: rad)
        case 2:
            guard let cx = nextF32(), let cy = nextF32(), let rad = nextF32(),
                  at == bytes.count, cx.isFinite, cy.isFinite, rad.isFinite, rad >= 0
            else { return nil }
            return .circle(cx: cx, cy: cy, radius: rad)
        case 3:
            guard let cx = nextF32(), let cy = nextF32(), let rx = nextF32(), let ry = nextF32(),
                  at == bytes.count, cx.isFinite, cy.isFinite, rx.isFinite, ry.isFinite, rx >= 0, ry >= 0
            else { return nil }
            return .ellipse(cx: cx, cy: cy, rx: rx, ry: ry)
        case 4:
            guard let count = nextU32(), count <= 4096, at + Int(count) * 8 == bytes.count else { return nil }
            var pts: [NvClipPoint] = []; pts.reserveCapacity(min(Int(count), 32))
            for _ in 0..<count {
                guard let x = nextF32(), let y = nextF32(), x.isFinite, y.isFinite else { return nil }
                pts.append(NvClipPoint(x: x, y: y))
            }
            return .polygon(pts)
        default:
            return nil
        }
    }

    public func encode() -> [UInt8] {
        var out: [UInt8] = []
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        func putF32(_ f: Float) { putU32(f.bitPattern) }
        switch self {
        case .none: putU32(0)
        case let .inset(t, r, b, l, rad): putU32(1); putF32(t); putF32(r); putF32(b); putF32(l); putF32(rad)
        case let .circle(cx, cy, rad): putU32(2); putF32(cx); putF32(cy); putF32(rad)
        case let .ellipse(cx, cy, rx, ry): putU32(3); putF32(cx); putF32(cy); putF32(rx); putF32(ry)
        case let .polygon(pts):
            putU32(4); putU32(UInt32(pts.count))
            for p in pts { putF32(p.x); putF32(p.y) }
        }
        return out
    }

    /// Resolves CSS Shapes normalized circle radius against `hypot(w, h) / sqrt(2)`.
    public static func resolveCircleRadiusPx(_ radiusNorm: Float, width: Float, height: Float) -> Float {
        guard radiusNorm.isFinite, width.isFinite, height.isFinite, radiusNorm > 0 else { return 0 }
        return radiusNorm * hypot(max(0, width), max(0, height)) * 0.7071067811865475
    }

    /// Resolved non-empty local inset rectangle for `.inset(...)`.
    public struct InsetRect: Equatable, Sendable {
        public let x: Float, y: Float, width: Float, height: Float, radius: Float
        public init(x: Float, y: Float, width: Float, height: Float, radius: Float) {
            self.x = x; self.y = y; self.width = width; self.height = height; self.radius = radius
        }
    }

    /// Resolves `.inset(...)` inside `(width, height)`, or `nil` if empty/non-inset.
    public func resolveInsetRect(width: Float, height: Float) -> InsetRect? {
        guard case let .inset(t, r, b, l, rad) = self, width.isFinite, height.isFinite, width > 0, height > 0 else {
            return nil
        }
        let iw = width - l - r
        let ih = height - t - b
        guard iw.isFinite, ih.isFinite, iw > 0, ih > 0 else { return nil }
        let cr = rad.isFinite && rad > 0 ? min(rad, min(iw * 0.5, ih * 0.5)) : 0
        return InsetRect(x: l, y: t, width: iw, height: ih, radius: cr)
    }

    /// Point-in-shape test matching `nativeview_tables::ClipShape::contains_point` (EvenOdd polygon).
    public func containsPoint(x: Float, y: Float, width: Float, height: Float) -> Bool {
        guard x.isFinite, y.isFinite, width.isFinite, height.isFinite, width > 0, height > 0 else { return false }
        switch self {
        case .none: return true
        case .inset:
            guard let ir = resolveInsetRect(width: width, height: height) else { return false }
            return Self.rrectContainsPoint(x: x, y: y, x0: ir.x, y0: ir.y, x1: ir.x + ir.width, y1: ir.y + ir.height, radius: ir.radius)
        case let .circle(cx, cy, rad):
            let r = Self.resolveCircleRadiusPx(rad, width: width, height: height)
            guard r > 0 else { return false }
            let dx = x - cx * width, dy = y - cy * height
            return dx * dx + dy * dy <= r * r
        case let .ellipse(cx, cy, rx, ry):
            let rxPx = rx * width, ryPx = ry * height
            guard rxPx > 0, ryPx > 0 else { return false }
            let nx = (x - cx * width) / rxPx, ny = (y - cy * height) / ryPx
            return nx * nx + ny * ny <= 1
        case let .polygon(pts):
            let n = pts.count
            guard n >= 3 else { return false }
            var inside = false
            var j = n - 1
            for i in 0..<n {
                let xi = pts[i].x * width, yi = pts[i].y * height
                let xj = pts[j].x * width, yj = pts[j].y * height
                if ((yi > y) != (yj > y)) && (x < xi + (y - yi) * (xj - xi) / (yj - yi)) { inside = !inside }
                j = i
            }
            return inside
        }
    }

    public static func rrectContainsPoint(x: Float, y: Float, x0: Float, y0: Float, x1: Float, y1: Float, radius: Float) -> Bool {
        guard x.isFinite, y.isFinite, x1 > x0, y1 > y0, x >= x0, x <= x1, y >= y0, y <= y1 else { return false }
        guard radius.isFinite, radius > 0 else { return true }
        let r = min(radius, min((x1 - x0) * 0.5, (y1 - y0) * 0.5))
        let dx: Float = x < x0 + r ? (x0 + r) - x : (x > x1 - r ? x - (x1 - r) : 0)
        let dy: Float = y < y0 + r ? (y0 + r) - y : (y > y1 - r ? y - (y1 - r) : 0)
        return dx * dx + dy * dy <= r * r
    }
}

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
