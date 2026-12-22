import Foundation

/// Supported color spaces matching `nativeview_tables::wide_color::ColorSpace`.
public enum NvColorSpace: UInt8, Equatable, Hashable, Sendable {
    case srgb = 0
    case displayP3 = 1
    case rec2020 = 2
    case linearSrgb = 3
    case linearDisplayP3 = 4
}

/// Extended-range floating-point RGBA color tagged with its `NvColorSpace`.
public struct NvWideColor: Equatable, Hashable, Sendable {
    public let r: Float
    public let g: Float
    public let b: Float
    public let a: Float
    public let space: NvColorSpace

    public init(r: Float, g: Float, b: Float, a: Float, space: NvColorSpace) {
        self.r = r.isFinite ? (r == 0 ? 0 : r) : 0
        self.g = g.isFinite ? (g == 0 ? 0 : g) : 0
        self.b = b.isFinite ? (b == 0 ? 0 : b) : 0
        let cleanA = a.isFinite ? (a == 0 ? 0 : a) : 0
        self.a = min(max(cleanA, 0), 1)
        self.space = space
    }

    public var isVisible: Bool { a.isFinite && a > 0 }
}

/// One color stop of a linear or radial `NvBackgroundFillView` gradient.
public struct NvGradientStop: Equatable, Hashable, Sendable {
    public let offset: Float
    public let color: Rgba

    public init(offset: Float, color: Rgba) {
        self.offset = offset
        self.color = color
    }
}

/// Zero-copy validated view over an `nv.res.background_fill` payload (tags `0..=4`),
/// bit-identical to `nativeview_tables::tables::resources::paint_res::BackgroundFillRes`.
public enum NvBackgroundFillView: Equatable, Hashable, Sendable {
    case solid(Rgba)
    case wideSolid(NvWideColor)
    case linear(angleDeg: Float, stops: [NvGradientStop])
    case radial(centerX: Float, centerY: Float, radius: Float, stops: [NvGradientStop])
    case conic(centerX: Float, centerY: Float, startAngleRad: Float, stops: [NvGradientStop])

    public static let resourceKind: Key64 = NvTables.Visual.backgroundFillResourceKind
    private static let negZeroBits: UInt32 = 0x8000_0000
    private static let maxStops: UInt32 = 4096

    @inline(__always)
    private static func loadU32(_ bytes: UnsafeRawBufferPointer, at off: Int) -> UInt32 {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    /// Zero-copy borrowed decoder validating an `nv.res.background_fill` buffer, returning `nil` on malformed data.
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> NvBackgroundFillView? {
        guard (bytes.count & 3) == 0, bytes.count >= 4 else { return nil }
        let words = bytes.count / 4
        let tag = loadU32(bytes, at: 0)
        switch tag {
        case 0:
            guard words == 2 else { return nil }
            return .solid(Rgba(packed: loadU32(bytes, at: 4)))
        case 1:
            guard words >= 3 else { return nil }
            let angle = Float(bitPattern: loadU32(bytes, at: 4))
            let count = loadU32(bytes, at: 8)
            guard angle.isFinite, count <= maxStops, words == 3 + Int(count) * 2 else { return nil }
            var stops: [NvGradientStop] = []
            stops.reserveCapacity(min(Int(count), 16))
            for i in 0..<Int(count) {
                let off = Float(bitPattern: loadU32(bytes, at: (3 + i * 2) * 4))
                guard off.isFinite else { return nil }
                stops.append(NvGradientStop(offset: off, color: Rgba(packed: loadU32(bytes, at: (4 + i * 2) * 4))))
            }
            return .linear(angleDeg: angle, stops: stops)
        case 2:
            guard words >= 5 else { return nil }
            let cx = Float(bitPattern: loadU32(bytes, at: 4))
            let cy = Float(bitPattern: loadU32(bytes, at: 8))
            let radius = Float(bitPattern: loadU32(bytes, at: 12))
            let count = loadU32(bytes, at: 16)
            guard cx.isFinite, cy.isFinite, radius.isFinite, radius >= 0,
                  count <= maxStops, words == 5 + Int(count) * 2
            else { return nil }
            var stops: [NvGradientStop] = []
            stops.reserveCapacity(min(Int(count), 16))
            for i in 0..<Int(count) {
                let off = Float(bitPattern: loadU32(bytes, at: (5 + i * 2) * 4))
                guard off.isFinite else { return nil }
                stops.append(NvGradientStop(offset: off, color: Rgba(packed: loadU32(bytes, at: (6 + i * 2) * 4))))
            }
            return .radial(centerX: cx, centerY: cy, radius: radius, stops: stops)
        case 3:
            guard words == 6 else { return nil }
            let spaceRaw = loadU32(bytes, at: 4)
            guard spaceRaw <= 4, let space = NvColorSpace(rawValue: UInt8(spaceRaw)) else { return nil }
            let rw = loadU32(bytes, at: 8), gw = loadU32(bytes, at: 12)
            let bw = loadU32(bytes, at: 16), aw = loadU32(bytes, at: 20)
            guard rw != negZeroBits, gw != negZeroBits, bw != negZeroBits, aw != negZeroBits else { return nil }
            let r = Float(bitPattern: rw), g = Float(bitPattern: gw)
            let b = Float(bitPattern: bw), a = Float(bitPattern: aw)
            guard r.isFinite, g.isFinite, b.isFinite, a.isFinite, a >= 0, a <= 1 else { return nil }
            return .wideSolid(NvWideColor(r: r, g: g, b: b, a: a, space: space))
        case 4:
            guard words >= 5 else { return nil }
            let cx = Float(bitPattern: loadU32(bytes, at: 4))
            let cy = Float(bitPattern: loadU32(bytes, at: 8))
            let startRad = Float(bitPattern: loadU32(bytes, at: 12))
            let count = loadU32(bytes, at: 16)
            guard cx.isFinite, cy.isFinite, startRad.isFinite,
                  count >= 2, count <= maxStops, words == 5 + Int(count) * 2
            else { return nil }
            var prev: Float = 0
            for i in 0..<Int(count) {
                let off = Float(bitPattern: loadU32(bytes, at: (5 + i * 2) * 4))
                guard off.isFinite, off >= 0, off <= 1, off >= prev else { return nil }
                prev = off
            }
            var stops: [NvGradientStop] = []
            stops.reserveCapacity(Int(count))
            for i in 0..<Int(count) {
                let off = Float(bitPattern: loadU32(bytes, at: (5 + i * 2) * 4))
                stops.append(NvGradientStop(offset: off, color: Rgba(packed: loadU32(bytes, at: (6 + i * 2) * 4))))
            }
            return .conic(centerX: cx, centerY: cy, startAngleRad: startRad, stops: stops)
        default:
            return nil
        }
    }

    /// Validates and decodes an `nv.res.background_fill` byte payload, returning `nil` on malformed data.
    public static func decode(_ bytes: [UInt8]) -> NvBackgroundFillView? {
        bytes.withUnsafeBytes { decode($0) }
    }

    public static func encodeSolid(_ rgba: Rgba) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity(8)
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(0)
        putU32(rgba.packed)
        return out
    }

    public static func encodeWideSolid(_ color: NvWideColor) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity(24)
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(3)
        putU32(UInt32(color.space.rawValue))
        putU32((color.r == 0 ? Float(0) : color.r).bitPattern)
        putU32((color.g == 0 ? Float(0) : color.g).bitPattern)
        putU32((color.b == 0 ? Float(0) : color.b).bitPattern)
        putU32((color.a == 0 ? Float(0) : color.a).bitPattern)
        return out
    }

    public static func encodeConic(
        centerX: Float, centerY: Float, startAngleRad: Float, stops: [NvGradientStop]
    ) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity((5 + stops.count * 2) * 4)
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF)); out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF)); out.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(4)
        putU32(centerX.bitPattern)
        putU32(centerY.bitPattern)
        putU32(startAngleRad.bitPattern)
        putU32(UInt32(stops.count))
        for s in stops {
            putU32(s.offset.bitPattern)
            putU32(s.color.packed)
        }
        return out
    }
}
