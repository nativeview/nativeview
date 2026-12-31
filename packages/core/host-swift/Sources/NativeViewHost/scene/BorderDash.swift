import Foundation

/// Custom border dash pattern carried in the optional trailing 3-word section of `nv.res.box_borders`.
public struct NvDashPattern: Equatable, Hashable, Sendable {
    public let on: Float
    public let off: Float
    public let cap: UInt8
    public let align: UInt8

    public init(
        on: Float,
        off: Float,
        cap: UInt8 = UInt8(nvStrokeCapButt),
        align: UInt8 = UInt8(nvDashAlignRaw)
    ) {
        self.on = on
        self.off = off
        self.cap = cap
        self.align = align
    }
}

/// Path-level dash intervals and endcap ready for CoreGraphics / SwiftUI stroke APIs.
public struct NvResolvedDash: Equatable, Hashable, Sendable {
    public let on: Float
    public let off: Float
    public let cap: UInt8

    public init(on: Float, off: Float, cap: UInt8) {
        self.on = on
        self.off = off
        self.cap = cap
    }
}

extension NvResolvedBoxBorders {
    /// Minimum border/outline width (`1.5px`) required to render twin lines for `.double`.
    public static let doubleBorderMinWidth: Float = Float(nvBorderDoubleMinWidthTenths) * 0.1

    /// Stroke dash pattern `(onPx, offPx)` matching Skia/Web for `dashed` and `dotted` styles.
    /// `dotted` uses `(0.01, 2*w)` with round caps so adjacent dots have a full `w` gap.
    public static func dashPattern(style: NvBorderStyle, strokeWidth: Float) -> (Float, Float)? {
        let w: Float = strokeWidth > 1 ? strokeWidth : 1
        switch style {
        case .dashed: return (3 * w, 2 * w)
        case .dotted: return (0.01, 2 * w)
        case .solid, .double, .none_: return nil
        }
    }

    /// Resolves `style` and optional custom `pattern` into path-level `(on, off, cap)` intervals
    /// with closed-perimeter even distribution and round/square cap compensation preserving
    /// `path_on + path_off == v_on + v_off` (exact mirror of Rust `resolve_dash_pattern`).
    public static func resolveDashPattern(
        style: NvBorderStyle,
        strokeWidth: Float,
        perimeterPx: Float = 0,
        pattern: NvDashPattern? = nil
    ) -> NvResolvedDash? {
        guard strokeWidth.isFinite, strokeWidth > 0 else { return nil }
        guard style == .dashed || style == .dotted else { return nil }

        var vOn: Float
        var vOff: Float
        let cap: UInt8
        let align: UInt8
        if let p = pattern {
            vOn = (p.on.isFinite && p.on > 0) ? p.on : 0
            vOff = (p.off.isFinite && p.off > 0) ? p.off : 0
            cap = UInt32(p.cap) <= nvStrokeCapMax ? p.cap : UInt8(nvStrokeCapButt)
            align = UInt32(p.align) <= nvDashAlignMax ? p.align : UInt8(nvDashAlignRaw)
        } else if style == .dashed {
            vOn = max(strokeWidth * 3.0, 3.0)
            vOff = max(strokeWidth * 2.0, 2.0)
            cap = UInt8(nvStrokeCapButt)
            align = UInt8(nvDashAlignRaw)
        } else {
            let step = max(strokeWidth * 2.0, 2.0)
            vOn = strokeWidth
            vOff = max(step - strokeWidth, strokeWidth)
            cap = UInt8(nvStrokeCapRound)
            align = UInt8(nvDashAlignRaw)
        }

        guard vOff > 0 else { return nil }
        let rawPeriod = vOn + vOff
        guard rawPeriod.isFinite, rawPeriod > 0 else { return nil }

        if UInt32(align) == nvDashAlignEven && perimeterPx.isFinite && perimeterPx > 0 {
            let count = max((perimeterPx / rawPeriod).rounded(), 1.0)
            if count.isFinite && count > 0 {
                let targetPeriod = perimeterPx / count
                if targetPeriod.isFinite && targetPeriod > 0 {
                    let scale = targetPeriod / rawPeriod
                    vOn *= scale
                    vOff *= scale
                }
            }
        }

        let period = vOn + vOff
        guard period.isFinite, period > 0 else { return nil }

        let on: Float
        let off: Float
        if UInt32(cap) == nvStrokeCapButt {
            on = vOn
            off = vOff
        } else {
            let pathOn = max(vOn - strokeWidth, 0.0)
            on = pathOn
            off = max(period - pathOn, 0.0)
        }
        guard on.isFinite, off.isFinite, off > 0 else { return nil }
        return NvResolvedDash(on: on, off: off, cap: cap)
    }

    /// 5-point Gauss-Legendre quadrature for cubic Bézier arc length (`< 1e-6` relative error).
    @inline(__always)
    private static func cubicArcLength(
        _ p0x: Float, _ p0y: Float,
        _ p1x: Float, _ p1y: Float,
        _ p2x: Float, _ p2y: Float,
        _ p3x: Float, _ p3y: Float
    ) -> Float {
        let nodes: (Float, Float, Float, Float, Float) = (
            0.046_910_08, 0.230_765_34, 0.5, 0.769_234_66, 0.953_089_92
        )
        let weights: (Float, Float, Float, Float, Float) = (
            0.118_463_44, 0.239_314_34, 0.284_444_44, 0.239_314_34, 0.118_463_44
        )
        let ax = p1x - p0x, ay = p1y - p0y
        let bx = p2x - p1x, by = p2y - p1y
        let cx = p3x - p2x, cy = p3y - p2y
        @inline(__always)
        func term(_ t: Float, _ w: Float) -> Float {
            let mt = 1.0 - t
            let dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx
            let dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy
            return w * hypot(dx, dy)
        }
        return term(nodes.0, weights.0)
            + term(nodes.1, weights.1)
            + term(nodes.2, weights.2)
            + term(nodes.3, weights.3)
            + term(nodes.4, weights.4)
    }

    /// Exact logical-pixel perimeter of a rounded rectangle `(w x h)` with uniform `radius` and
    /// circular or G2 continuous squircle curvature (exact mirror of Rust `rrect_perimeter`).
    public static func rrectPerimeter(
        width w: Float,
        height h: Float,
        radius: Float,
        continuous: Bool
    ) -> Float {
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return 0 }
        let maxP = min(0.5 * w, 0.5 * h)
        let r: Float = (radius.isFinite && radius > 0) ? min(radius, maxP) : 0
        guard r > 0 else { return 2.0 * (w + h) }
        if !continuous {
            return 2.0 * (w + h) - (8.0 - 2.0 * Float.pi) * r
        }
        let ext: Float = 1.528_665
        let maxAlpha: Float = 27.0 * Float.pi / 180.0
        let s = min(max((maxP / r - 1.0) / (ext - 1.0), 0.0), 1.0)
        if s <= 1e-4 {
            return 2.0 * (w + h) - (8.0 - 2.0 * Float.pi) * r
        }
        let alpha = s * maxAlpha
        let sinA = sin(alpha), cosA = cos(alpha)
        let p1x = 1.0 - sinA, p1y = 1.0 - cosA
        let d = tan(alpha * 0.5)
        let xb = p1x + d * cosA
        let xa = xb + 1.5 * d * d / sinA
        let p = (1.0 + (ext - 1.0) * s) * r
        let delta = Float.pi * 0.5 - 2.0 * alpha
        let arcK = (4.0 / 3.0) * tan(delta * 0.25)
        let c2ax = (p1x - arcK * cosA) * r, c2ay = (p1y + arcK * sinA) * r
        let straight = 2.0 * max(w - 2.0 * p, 0.0) + 2.0 * max(h - 2.0 * p, 0.0)
        let seg1 = cubicArcLength(p, 0, xa * r, 0, xb * r, 0, p1x * r, p1y * r)
        let seg2 = cubicArcLength(p1x * r, p1y * r, c2ax, c2ay, c2ay, c2ax, p1y * r, p1x * r)
        return straight + 4.0 * (2.0 * seg1 + seg2)
    }
}
