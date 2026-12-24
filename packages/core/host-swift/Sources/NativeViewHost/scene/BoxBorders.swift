import Foundation

/// Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`) used when `ring` / `ring-2`
/// is specified without an explicit `ring-<color>`.
public let nvDefaultRingColorRgba = Rgba(packed: 0x80F6823B)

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

    public var hasSides: Bool { (sideWidthMask | sideColorMask | sideStyleMask) != 0 }
    public var hasRing: Bool { (ringFlags & nvBoxBordersRingAnyMask) != 0 }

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

/// Fully resolved physical per-side borders (`Top, Right, Bottom, Left`) and optional focus ring.
public struct NvResolvedBoxBorders: Equatable, Hashable, Sendable {
    public let top: NvResolvedSideBorder
    public let right: NvResolvedSideBorder
    public let bottom: NvResolvedSideBorder
    public let left: NvResolvedSideBorder
    public let ring: NvResolvedRing?

    public init(
        top: NvResolvedSideBorder,
        right: NvResolvedSideBorder,
        bottom: NvResolvedSideBorder,
        left: NvResolvedSideBorder,
        ring: NvResolvedRing?
    ) {
        self.top = top
        self.right = right
        self.bottom = bottom
        self.left = left
        self.ring = ring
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
}

/// Zero-copy validator/decoder and resolver for `nv.res.box_borders` (`Visual.boxBorders`).
public enum NvBoxBordersView {
    public static let resourceKind: Key64 = NvTables.Visual.boxBordersResourceKind

    @inline(__always)
    private static func loadU32(_ bytes: UnsafeRawBufferPointer, at off: Int) -> UInt32 {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    @inline(__always)
    private static func cleanNonNeg(_ v: Float) -> Float {
        (v.isFinite && v > 0) ? v : 0
    }

    /// Validates and decodes an `nv.res.box_borders` payload; returns `nil` if malformed.
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> NvBoxBorders? {
        let headerBytes = Int(nvBoxBordersHeaderWords) * 4
        guard (bytes.count & 3) == 0, bytes.count >= headerBytes else { return nil }
        let words = bytes.count / 4
        let flags = loadU32(bytes, at: 0)
        let hasSides = (flags & nvBoxBordersAnySideMask) != 0
        let hasRing = (flags & nvBoxBordersRingAnyMask) != 0
        let hasSem = (flags & nvBoxBordersFlagHasSemanticSlots) != 0
        guard hasSides || hasRing else { return nil }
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

        let expectedWords = Int(nvBoxBordersHeaderWords)
            + (hasSides ? Int(nvBoxBordersSidesWords) : 0)
            + (hasRing ? Int(nvBoxBordersRingWords) : 0)
            + (hasSem ? Int(nvBoxBordersSemanticWords) : 0)
        guard words == expectedWords else { return nil }

        let sw = (flags >> nvBoxBordersSideWidthShift) & 0x0F
        let sc = (flags >> nvBoxBordersSideColorShift) & 0x0F
        let negZero: UInt32 = 0x8000_0000
        var cursor = Int(nvBoxBordersHeaderWords)

        var w0: Float = 0, w1: Float = 0, w2: Float = 0, w3: Float = 0
        var c0 = Rgba(packed: 0), c1 = Rgba(packed: 0), c2 = Rgba(packed: 0), c3 = Rgba(packed: 0)
        if hasSides {
            for i in 0..<4 {
                let rawW = loadU32(bytes, at: (cursor + i) * 4)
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
                let rawC = loadU32(bytes, at: (cursor + 4 + i) * 4)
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
            let rawRw = loadU32(bytes, at: cursor * 4)
            if (flags & nvBoxBordersFlagRingWidth) != 0 {
                guard rawRw != negZero else { return nil }
                let v = Float(bitPattern: rawRw)
                guard v.isFinite && v >= 0 else { return nil }
                ringWidth = v
            } else if rawRw != 0 {
                return nil
            }
            let rawRc = loadU32(bytes, at: (cursor + 1) * 4)
            if (flags & nvBoxBordersFlagRingColor) != 0 {
                ringColor = Rgba(packed: rawRc)
            } else if rawRc != 0 {
                return nil
            }
            let rawOw = loadU32(bytes, at: (cursor + 2) * 4)
            if (flags & nvBoxBordersFlagRingOffsetWidth) != 0 {
                guard rawOw != negZero else { return nil }
                let v = Float(bitPattern: rawOw)
                guard v.isFinite && v >= 0 else { return nil }
                ringOffsetWidth = v
            } else if rawOw != 0 {
                return nil
            }
            let rawOc = loadU32(bytes, at: (cursor + 3) * 4)
            if (flags & nvBoxBordersFlagRingOffsetColor) != 0 {
                ringOffsetColor = Rgba(packed: rawOc)
            } else if rawOc != 0 {
                return nil
            }
            cursor += Int(nvBoxBordersRingWords)
        }

        if hasSem {
            let s0 = loadU32(bytes, at: cursor * 4)
            let s1 = loadU32(bytes, at: (cursor + 1) * 4)
            let s2 = loadU32(bytes, at: (cursor + 2) * 4)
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
            ringInset: (flags & nvBoxBordersFlagRingInset) != 0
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
            ring: ring
        )
    }
}
