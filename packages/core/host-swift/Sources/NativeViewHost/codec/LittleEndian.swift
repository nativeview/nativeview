/// Zero-overhead little-endian `UInt32` readers and writers shared across flat resource codecs.
public enum NvLittleEndian {
    @inline(__always)
    @inlinable
    public static func loadU32<C: RandomAccessCollection>(
        _ bytes: C,
        at off: Int
    ) -> UInt32 where C.Element == UInt8, C.Index == Int {
        UInt32(bytes[off])
            | (UInt32(bytes[off + 1]) << 8)
            | (UInt32(bytes[off + 2]) << 16)
            | (UInt32(bytes[off + 3]) << 24)
    }

    @inline(__always)
    @inlinable
    public static func appendU32(_ value: UInt32, to out: inout [UInt8]) {
        out.append(UInt8(value & 0xFF))
        out.append(UInt8((value >> 8) & 0xFF))
        out.append(UInt8((value >> 16) & 0xFF))
        out.append(UInt8((value >> 24) & 0xFF))
    }
}
