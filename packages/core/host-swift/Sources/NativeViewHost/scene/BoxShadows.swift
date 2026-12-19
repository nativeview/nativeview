import Foundation

/// One CSS `box-shadow` entry matching `nativeview_tables::BoxShadow` and `nv::host::BoxShadow`.
public struct NvBoxShadow: Equatable, Hashable, Sendable {
    public let offsetX: Float
    public let offsetY: Float
    public let blurRadius: Float
    public let spreadRadius: Float
    public let color: Rgba
    public let inset: Bool

    public init(
        offsetX: Float,
        offsetY: Float,
        blurRadius: Float,
        spreadRadius: Float,
        color: Rgba,
        inset: Bool = false
    ) {
        self.offsetX = offsetX
        self.offsetY = offsetY
        self.blurRadius = blurRadius
        self.spreadRadius = spreadRadius
        self.color = color
        self.inset = inset
    }
}

/// Zero-dependency codec for `nv.res.box_shadows` (`[count, (ox, oy, blur, spread, rgba, inset)*]`),
/// matching `nativeview_tables::BoxShadows` and `nv::host::decode_box_shadows`.
public enum NvBoxShadowsView {
    public static let resourceKind: Key64 = NvTables.Visual.boxShadowsResourceKind
    public static let sigmaPerBlur: Float = 0.5
    private static let maxItems: UInt32 = 4096
    private static let maxBlur: Float = 256.0
    private static let maxReach: Float = 4096.0
    private static let strideWords: Int = 6

    @inline(__always)
    private static func loadU32(_ bytes: UnsafeRawBufferPointer, at off: Int) -> UInt32 {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    /// Zero-copy borrowed decoder over an `nv.res.box_shadows` buffer.
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> [NvBoxShadow]? {
        guard (bytes.count & 3) == 0, bytes.count >= 4 else { return nil }
        let words = bytes.count / 4
        let count = loadU32(bytes, at: 0)
        guard count <= maxItems, words == 1 + Int(count) * strideWords else { return nil }
        var out: [NvBoxShadow] = []
        out.reserveCapacity(min(Int(count), 16))
        for i in 0..<Int(count) {
            let base = (1 + i * strideWords) * 4
            let ox = Float(bitPattern: loadU32(bytes, at: base))
            let oy = Float(bitPattern: loadU32(bytes, at: base + 4))
            let blur = Float(bitPattern: loadU32(bytes, at: base + 8))
            let spread = Float(bitPattern: loadU32(bytes, at: base + 12))
            let color = Rgba(packed: loadU32(bytes, at: base + 16))
            let insetRaw = loadU32(bytes, at: base + 20)
            guard ox.isFinite, oy.isFinite, blur.isFinite, blur >= 0, spread.isFinite, insetRaw <= 1 else {
                return nil
            }
            out.append(NvBoxShadow(
                offsetX: min(max(ox, -maxReach), maxReach),
                offsetY: min(max(oy, -maxReach), maxReach),
                blurRadius: min(max(blur, 0), maxBlur),
                spreadRadius: min(max(spread, -maxReach), maxReach),
                color: color,
                inset: insetRaw == 1
            ))
        }
        return out
    }

    public static func decode(_ bytes: [UInt8]) -> [NvBoxShadow]? {
        bytes.withUnsafeBytes { decode($0) }
    }

    public static func encode(_ shadows: [NvBoxShadow]) -> [UInt8] {
        var out: [UInt8] = []
        out.reserveCapacity((1 + shadows.count * strideWords) * 4)
        func putU32(_ v: UInt32) {
            out.append(UInt8(v & 0xFF))
            out.append(UInt8((v >> 8) & 0xFF))
            out.append(UInt8((v >> 16) & 0xFF))
            out.append(UInt8((v >> 24) & 0xFF))
        }
        putU32(UInt32(shadows.count))
        for s in shadows {
            putU32(s.offsetX.bitPattern)
            putU32(s.offsetY.bitPattern)
            putU32(s.blurRadius.bitPattern)
            putU32(s.spreadRadius.bitPattern)
            putU32(s.color.packed)
            putU32(s.inset ? 1 : 0)
        }
        return out
    }
}
