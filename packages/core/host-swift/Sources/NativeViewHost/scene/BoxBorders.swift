import Foundation

/// Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`) used when `ring` / `ring-2`
/// is specified without an explicit `ring-<color>`.
public let nvDefaultRingColorRgba = Rgba(packed: 0x80F6823B)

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

/// Decoded stack-resident `nv.res.box_borders` payload (zero heap allocations for side/ring values).
public struct NvBoxBorders: Equatable, Hashable, Sendable {
    public let sideWidthMask: UInt8
    public let sideColorMask: UInt8
    public let sideStyleMask: UInt8
    public let logicalInline: Bool
    public let widthTop: Float
    public let widthRight: Float
    public let widthBottom: Float
    public let widthLeft: Float
    public let colorTop: Rgba
    public let colorRight: Rgba
    public let colorBottom: Rgba
    public let colorLeft: Rgba
    public let styleTop: NvBorderStyle
    public let styleRight: NvBorderStyle
    public let styleBottom: NvBorderStyle
    public let styleLeft: NvBorderStyle
    public let ringFlags: UInt32
    public let ringWidth: Float
    public let ringColor: Rgba
    public let ringOffsetWidth: Float
    public let ringOffsetColor: Rgba
    public let ringInset: Bool
    public let dash: NvDashPattern?

    public var hasSides: Bool { (sideWidthMask | sideColorMask | sideStyleMask) != 0 }
    public var hasRing: Bool { (ringFlags & nvBoxBordersRingAnyMask) != 0 }
    public var hasDash: Bool { dash != nil }

    @inline(__always)
    public func width(at side: Int) -> Float {
        switch side {
        case 0: return widthTop
        case 1: return widthRight
        case 2: return widthBottom
        default: return widthLeft
        }
    }

    @inline(__always)
    public func color(at side: Int) -> Rgba {
        switch side {
        case 0: return colorTop
        case 1: return colorRight
        case 2: return colorBottom
        default: return colorLeft
        }
    }

    @inline(__always)
    public func style(at side: Int) -> NvBorderStyle {
        switch side {
        case 0: return styleTop
        case 1: return styleRight
        case 2: return styleBottom
        default: return styleLeft
        }
    }
}

/// Resolved border properties of a single physical edge (`Top=0, Right=1, Bottom=2, Left=3`).
public struct NvResolvedSideBorder: Equatable, Hashable, Sendable {
    public let width: Float
    public let color: Rgba
    public let style: NvBorderStyle

    public init(width: Float, color: Rgba, style: NvBorderStyle) {
        self.width = width
        self.color = color
        self.style = style
    }

    public var isVisible: Bool {
        width > 0 && style != .none_ && color.a > 0
    }
}

/// Resolved layout-neutral focus/accent ring parameters (`width > 0`).
public struct NvResolvedRing: Equatable, Hashable, Sendable {
    public let width: Float
    public let color: Rgba
    public let offsetWidth: Float
    public let offsetColor: Rgba
    public let inset: Bool

    public init(width: Float, color: Rgba, offsetWidth: Float, offsetColor: Rgba, inset: Bool) {
        self.width = width
        self.color = color
        self.offsetWidth = offsetWidth
        self.offsetColor = offsetColor
        self.inset = inset
    }

    public var isVisible: Bool { width > 0 && color.a > 0 }

    public var outsetExtent: Float {
        if inset || !width.isFinite || width <= 0 { return 0 }
        let off: Float = (offsetWidth.isFinite && offsetWidth > 0) ? offsetWidth : 0
        let total = off + width
        return (total.isFinite && total > 0) ? total : 0
    }
}

/// Fully resolved physical per-side borders (`Top, Right, Bottom, Left`), optional focus ring,
/// and optional custom dash pattern.
public struct NvResolvedBoxBorders: Equatable, Hashable, Sendable {
    public let top: NvResolvedSideBorder
    public let right: NvResolvedSideBorder
    public let bottom: NvResolvedSideBorder
    public let left: NvResolvedSideBorder
    public let ring: NvResolvedRing?
    public let dash: NvDashPattern?

    public init(
        top: NvResolvedSideBorder,
        right: NvResolvedSideBorder,
        bottom: NvResolvedSideBorder,
        left: NvResolvedSideBorder,
        ring: NvResolvedRing?,
        dash: NvDashPattern? = nil
    ) {
        self.top = top
        self.right = right
        self.bottom = bottom
        self.left = left
        self.ring = ring
        self.dash = dash
    }

    public var isUniformBorder: Bool {
        right == top && bottom == top && left == top
    }

    public var hasVisibleBorder: Bool {
        top.isVisible || right.isVisible || bottom.isVisible || left.isVisible
    }

    public var hasVisibleRing: Bool {
        ring?.isVisible ?? false
    }

    public var hasDash: Bool {
        dash != nil
    }

    /// Effective uniform border width (`BorderStyle.none_` -> `0`); for non-uniform sides returns
    /// the minimum side width so inset geometry never clips into thinner edges.
    public func uniformWidth() -> Float {
        @inline(__always)
        func eff(_ s: NvResolvedSideBorder) -> Float {
            (s.style == .none_ || !s.width.isFinite || s.width <= 0) ? 0 : s.width
        }
        return min(min(eff(top), eff(right)), min(eff(bottom), eff(left)))
    }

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

/// Zero-copy validator/decoder and resolver for `nv.res.box_borders` (`Visual.boxBorders`).
public enum NvBoxBordersView {
    public static let resourceKind: Key64 = NvTables.Visual.boxBordersResourceKind

    @inline(__always)
    private static func cleanNonNeg(_ v: Float) -> Float {
        (v.isFinite && v > 0) ? v : 0
    }

    /// Validates and decodes an `nv.res.box_borders` payload; returns `nil` if malformed.
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> NvBoxBorders? {
        let headerBytes = Int(nvBoxBordersHeaderWords) * 4
        guard (bytes.count & 3) == 0, bytes.count >= headerBytes else { return nil }
        let words = bytes.count / 4
        let flags = NvLittleEndian.loadU32(bytes, at: 0)
        let hasSides = (flags & nvBoxBordersAnySideMask) != 0
        let hasRing = (flags & nvBoxBordersRingAnyMask) != 0
        let hasSem = (flags & nvBoxBordersFlagHasSemanticSlots) != 0
        if (flags & nvBoxBordersFlagRingInset) != 0 && (flags & nvBoxBordersFlagRingInsetSet) == 0 {
            return nil
        }
        if (flags & nvBoxBordersFlagLogicalInline) != 0 && !hasSides {
            return nil
        }

        let ss = (flags >> nvBoxBordersSideStyleShift) & 0x0F
        var styles: (NvBorderStyle, NvBorderStyle, NvBorderStyle, NvBorderStyle) = (.solid, .solid, .solid, .solid)
        for i in 0..<4 {
            let shift = nvBoxBordersStyleBitsShift + UInt32(i) * nvBoxBordersStyleBitsPerSide
            let raw = (flags >> shift) & nvBoxBordersStyleMask
            if (ss & (1 << UInt32(i))) != 0 {
                guard raw <= nvBoxBordersBorderStyleMax, let st = NvBorderStyle(rawValue: raw) else { return nil }
                switch i {
                case 0: styles.0 = st
                case 1: styles.1 = st
                case 2: styles.2 = st
                default: styles.3 = st
                }
            } else if raw != 0 {
                return nil
            }
        }

        let baseWords = Int(nvBoxBordersHeaderWords)
            + (hasSides ? Int(nvBoxBordersSidesWords) : 0)
            + (hasRing ? Int(nvBoxBordersRingWords) : 0)
            + (hasSem ? Int(nvBoxBordersSemanticWords) : 0)
        let hasDash = words == baseWords + Int(nvBoxBordersDashWords)
        guard (words == baseWords || hasDash), words <= Int(nvBoxBordersMaxWords) else { return nil }
        guard hasSides || hasRing || hasDash else { return nil }

        let sw = (flags >> nvBoxBordersSideWidthShift) & 0x0F
        let sc = (flags >> nvBoxBordersSideColorShift) & 0x0F
        let negZero: UInt32 = 0x8000_0000
        var cursor = Int(nvBoxBordersHeaderWords)

        var w0: Float = 0, w1: Float = 0, w2: Float = 0, w3: Float = 0
        var c0 = Rgba(packed: 0), c1 = Rgba(packed: 0), c2 = Rgba(packed: 0), c3 = Rgba(packed: 0)
        if hasSides {
            for i in 0..<4 {
                let rawW = NvLittleEndian.loadU32(bytes, at: (cursor + i) * 4)
                if (sw & (1 << UInt32(i))) != 0 {
                    guard rawW != negZero else { return nil }
                    let v = Float(bitPattern: rawW)
                    guard v.isFinite && v >= 0 else { return nil }
                    switch i {
                    case 0: w0 = v
                    case 1: w1 = v
                    case 2: w2 = v
                    default: w3 = v
                    }
                } else if rawW != 0 {
                    return nil
                }
                let rawC = NvLittleEndian.loadU32(bytes, at: (cursor + 4 + i) * 4)
                if (sc & (1 << UInt32(i))) != 0 {
                    switch i {
                    case 0: c0 = Rgba(packed: rawC)
                    case 1: c1 = Rgba(packed: rawC)
                    case 2: c2 = Rgba(packed: rawC)
                    default: c3 = Rgba(packed: rawC)
                    }
                } else if rawC != 0 {
                    return nil
                }
            }
            cursor += Int(nvBoxBordersSidesWords)
        }

        var ringWidth: Float = 0
        var ringColor = Rgba(packed: 0)
        var ringOffsetWidth: Float = 0
        var ringOffsetColor = Rgba(packed: 0)
        if hasRing {
            let rawRw = NvLittleEndian.loadU32(bytes, at: cursor * 4)
            if (flags & nvBoxBordersFlagRingWidth) != 0 {
                guard rawRw != negZero else { return nil }
                let v = Float(bitPattern: rawRw)
                guard v.isFinite && v >= 0 else { return nil }
                ringWidth = v
            } else if rawRw != 0 {
                return nil
            }
            let rawRc = NvLittleEndian.loadU32(bytes, at: (cursor + 1) * 4)
            if (flags & nvBoxBordersFlagRingColor) != 0 {
                ringColor = Rgba(packed: rawRc)
            } else if rawRc != 0 {
                return nil
            }
            let rawOw = NvLittleEndian.loadU32(bytes, at: (cursor + 2) * 4)
            if (flags & nvBoxBordersFlagRingOffsetWidth) != 0 {
                guard rawOw != negZero else { return nil }
                let v = Float(bitPattern: rawOw)
                guard v.isFinite && v >= 0 else { return nil }
                ringOffsetWidth = v
            } else if rawOw != 0 {
                return nil
            }
            let rawOc = NvLittleEndian.loadU32(bytes, at: (cursor + 3) * 4)
            if (flags & nvBoxBordersFlagRingOffsetColor) != 0 {
                ringOffsetColor = Rgba(packed: rawOc)
            } else if rawOc != 0 {
                return nil
            }
            cursor += Int(nvBoxBordersRingWords)
        }

        if hasSem {
            let s0 = NvLittleEndian.loadU32(bytes, at: cursor * 4)
            let s1 = NvLittleEndian.loadU32(bytes, at: (cursor + 1) * 4)
            let s2 = NvLittleEndian.loadU32(bytes, at: (cursor + 2) * 4)
            let noneRaw = UInt16(nvSemanticSlotNoneRaw)
            let roleMask = UInt16(nvSemanticSlotRoleMask)
            let alphaFlag = UInt16(nvSemanticSlotAlphaFlag)
            let maxRoles = UInt16(nvSemanticColorCount)
            var anyBound = false
            func checkSlot(_ raw: UInt16, _ present: Bool) -> Bool {
                if raw == noneRaw { return true }
                guard present else { return false }
                guard (raw & roleMask) < maxRoles else { return false }
                if (raw & alphaFlag) == 0 && (raw >> 8) != 0 { return false }
                anyBound = true
                return true
            }
            guard checkSlot(UInt16(truncatingIfNeeded: s0), (sc & 1) != 0),
                  checkSlot(UInt16(truncatingIfNeeded: s0 >> 16), (sc & 2) != 0),
                  checkSlot(UInt16(truncatingIfNeeded: s1), (sc & 4) != 0),
                  checkSlot(UInt16(truncatingIfNeeded: s1 >> 16), (sc & 8) != 0),
                  checkSlot(UInt16(truncatingIfNeeded: s2), (flags & nvBoxBordersFlagRingColor) != 0),
                  checkSlot(UInt16(truncatingIfNeeded: s2 >> 16), (flags & nvBoxBordersFlagRingOffsetColor) != 0),
                  anyBound
            else {
                return nil
            }
            cursor += Int(nvBoxBordersSemanticWords)
        }

        var dash: NvDashPattern? = nil
        if hasDash {
            let rawOn = NvLittleEndian.loadU32(bytes, at: cursor * 4)
            let rawOff = NvLittleEndian.loadU32(bytes, at: (cursor + 1) * 4)
            let meta = NvLittleEndian.loadU32(bytes, at: (cursor + 2) * 4)
            guard rawOn != negZero, rawOff != negZero else { return nil }
            let on = Float(bitPattern: rawOn)
            let off = Float(bitPattern: rawOff)
            let period = on + off
            guard on.isFinite, on >= 0, off.isFinite, off >= 0, period.isFinite, period > 0 else { return nil }
            let usedMask = nvBoxBordersDashCapMask | (nvBoxBordersDashAlignMask << nvBoxBordersDashAlignShift)
            guard (meta & ~usedMask) == 0 else { return nil }
            let cap = meta & nvBoxBordersDashCapMask
            let align = (meta >> nvBoxBordersDashAlignShift) & nvBoxBordersDashAlignMask
            guard cap <= nvStrokeCapMax, align <= nvDashAlignMax else { return nil }
            dash = NvDashPattern(on: on, off: off, cap: UInt8(cap), align: UInt8(align))
        }

        return NvBoxBorders(
            sideWidthMask: UInt8(sw),
            sideColorMask: UInt8(sc),
            sideStyleMask: UInt8(ss),
            logicalInline: (flags & nvBoxBordersFlagLogicalInline) != 0,
            widthTop: w0,
            widthRight: w1,
            widthBottom: w2,
            widthLeft: w3,
            colorTop: c0,
            colorRight: c1,
            colorBottom: c2,
            colorLeft: c3,
            styleTop: styles.0,
            styleRight: styles.1,
            styleBottom: styles.2,
            styleLeft: styles.3,
            ringFlags: flags & nvBoxBordersRingAnyMask,
            ringWidth: ringWidth,
            ringColor: ringColor,
            ringOffsetWidth: ringOffsetWidth,
            ringOffsetColor: ringOffsetColor,
            ringInset: (flags & nvBoxBordersFlagRingInset) != 0,
            dash: dash
        )
    }

    public static func decode(_ bytes: [UInt8]) -> NvBoxBorders? {
        bytes.withUnsafeBytes { decode($0) }
    }

    /// Resolves complete physical per-side borders and optional focus ring against scalar `Visual`
    /// defaults and `isRtl`.
    public static func resolve(
        baseWidth: Float,
        baseColor: Rgba,
        baseStyle: NvBorderStyle,
        borders: NvBoxBorders?,
        isRtl: Bool
    ) -> NvResolvedBoxBorders {
        let rawBase = cleanNonNeg(baseWidth)
        let effBaseW: Float = baseStyle == .none_ ? 0 : rawBase
        let def = NvResolvedSideBorder(width: effBaseW, color: baseColor, style: baseStyle)
        guard let b = borders else {
            return NvResolvedBoxBorders(top: def, right: def, bottom: def, left: def, ring: nil)
        }

        func side(_ phys: Int) -> NvResolvedSideBorder {
            guard b.hasSides else { return def }
            let slot: Int
            if b.logicalInline && isRtl {
                slot = phys == 1 ? 3 : (phys == 3 ? 1 : phys)
            } else {
                slot = phys
            }
            let bit: UInt8 = 1 << UInt8(slot)
            let st = (b.sideStyleMask & bit) != 0 ? b.style(at: slot) : baseStyle
            let w: Float = st == .none_
                ? 0
                : ((b.sideWidthMask & bit) != 0 ? cleanNonNeg(b.width(at: slot)) : rawBase)
            let c = (b.sideColorMask & bit) != 0 ? b.color(at: slot) : baseColor
            return NvResolvedSideBorder(width: w, color: c, style: st)
        }

        let ring: NvResolvedRing?
        if (b.ringFlags & nvBoxBordersFlagRingWidth) != 0 && b.ringWidth.isFinite && b.ringWidth > 0 {
            let rc = (b.ringFlags & nvBoxBordersFlagRingColor) != 0 ? b.ringColor : nvDefaultRingColorRgba
            let ow = (b.ringFlags & nvBoxBordersFlagRingOffsetWidth) != 0 ? cleanNonNeg(b.ringOffsetWidth) : 0
            let oc = (b.ringFlags & nvBoxBordersFlagRingOffsetColor) != 0 ? b.ringOffsetColor : Rgba(packed: 0)
            let ins = (b.ringFlags & nvBoxBordersFlagRingInsetSet) != 0 && b.ringInset
            ring = NvResolvedRing(width: b.ringWidth, color: rc, offsetWidth: ow, offsetColor: oc, inset: ins)
        } else {
            ring = nil
        }

        return NvResolvedBoxBorders(
            top: side(0),
            right: side(1),
            bottom: side(2),
            left: side(3),
            ring: ring,
            dash: b.dash
        )
    }
}
