import Foundation

public extension UnsafeRawBufferPointer {
    /// Little-endian `u32` at word `index` of a flat word buffer (the caller checks bounds).
    @inlinable
    func leU32(word index: Int) -> UInt32 {
        UInt32(littleEndian: loadUnaligned(fromByteOffset: index * 4, as: UInt32.self))
    }
}

/// The `nv.res.*_options` flat word layout shared by option-list controls (`nv.select`,
/// `nv.segmented_control`): little-endian `u32` words
/// `[count, (flags, valueLen, value…, labelLen, label…) × count]`, each string UTF-8 padded with
/// zero bytes to a word boundary. One strict codec so every module validates identically.
public enum NvOptionWords {
    public typealias Option = (flags: UInt32, value: String, label: String)

    /// Strictly decodes an option-word buffer, or `nil` when malformed: misaligned, more than
    /// `maxItems` options, a flag outside `allowedFlags`, a string over `maxStrBytes` bytes,
    /// non-zero padding, invalid UTF-8, or trailing words.
    public static func decode(_ bytes: [UInt8], maxItems: Int, maxStrBytes: Int, allowedFlags: UInt32) -> [Option]? {
        guard bytes.count >= 4, bytes.count % 4 == 0 else { return nil }
        return bytes.withUnsafeBytes { raw -> [Option]? in
            let wordCount = raw.count / 4
            var pos = 1
            func readStr() -> String? {
                guard pos < wordCount else { return nil }
                let rawLen = raw.leU32(word: pos)
                guard rawLen <= UInt32(maxStrBytes) else { return nil }
                let byteLen = Int(rawLen)
                let strWords = (byteLen + 3) / 4
                guard strWords <= wordCount - pos - 1 else { return nil }
                let start = (pos + 1) * 4
                let end = start + byteLen
                for i in end..<(start + strWords * 4) where raw[i] != 0 {
                    return nil
                }
                pos += 1 + strWords
                return String(bytes: raw[start..<end], encoding: .utf8)
            }
            let rawCount = raw.leU32(word: 0)
            guard rawCount <= UInt32(maxItems) else { return nil }
            var out: [Option] = []
            out.reserveCapacity(Int(rawCount))
            for _ in 0..<Int(rawCount) {
                guard pos < wordCount else { return nil }
                let flags = raw.leU32(word: pos)
                guard flags & ~allowedFlags == 0 else { return nil }
                pos += 1
                guard let value = readStr(), let label = readStr() else { return nil }
                out.append((flags, value, label))
            }
            return pos == wordCount ? out : nil
        }
    }

    /// Encodes `options` as option words, or `nil` when there are more than `maxItems` or a
    /// string exceeds `maxStrBytes` UTF-8 bytes.
    public static func encode(_ options: [Option], maxItems: Int, maxStrBytes: Int) -> [UInt8]? {
        guard options.count <= maxItems else { return nil }
        var out: [UInt8] = []
        func pushU32(_ v: UInt32) {
            withUnsafeBytes(of: v.littleEndian) { out.append(contentsOf: $0) }
        }
        func pushStr(_ s: String) -> Bool {
            let utf8 = Array(s.utf8)
            guard utf8.count <= maxStrBytes else { return false }
            pushU32(UInt32(utf8.count))
            out.append(contentsOf: utf8)
            out.append(contentsOf: repeatElement(0, count: (4 - utf8.count % 4) % 4))
            return true
        }
        pushU32(UInt32(options.count))
        for opt in options {
            pushU32(opt.flags)
            guard pushStr(opt.value), pushStr(opt.label) else { return nil }
        }
        return out
    }
}
