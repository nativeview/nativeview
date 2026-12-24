/// Which URI and asset strings a host may load (Rust `nativeview_codec::resource_uri_allowed`; the
/// shared flat record vectors prove both equal). Allocates nothing.
public enum ResourceUri {
    /// Whether valid UTF-8 `b` is a URI or asset path that cannot run script or escape a CSS
    /// string: not blank, no control characters, `)`, quotes, `\` or `</`, no Unicode white space in
    /// front of the scheme, and not `javascript:`, `vbscript:`, `data:text/html` or
    /// `data:application/xhtml`.
    public static func allows(_ b: UnsafeRawBufferPointer) -> Bool {
        var i = 0
        while i < b.count {
            let c = b[i]
            if c < 0x20 || c == 0x7F || c == 0x29 || c == 0x22 || c == 0x27 || c == 0x5C { return false }
            if c == 0x3C, i + 1 < b.count, b[i + 1] == 0x2F { return false }
            i += 1
        }
        let at = skipSpaces(b, 0)
        if at == b.count || startsWithUnicodeSpace(b, at) { return false }
        if starts(b, at, "javascript:") || starts(b, at, "vbscript:") { return false }
        if !starts(b, at, "data:") { return true }
        let mime = skipSpaces(b, at + 5)
        return !starts(b, mime, "text/html") && !starts(b, mime, "application/xhtml")
    }

    private static func skipSpaces(_ b: UnsafeRawBufferPointer, _ at: Int) -> Int {
        var i = at
        while i < b.count, b[i] == 0x20 { i += 1 }
        return i
    }

    /// ASCII case-insensitive; `prefix` is lower case.
    private static func starts(_ b: UnsafeRawBufferPointer, _ at: Int, _ prefix: StaticString) -> Bool {
        let length = prefix.utf8CodeUnitCount
        if b.count - at < length { return false }
        var i = 0
        while i < length {
            let c = b[at + i]
            if (c >= 0x41 && c <= 0x5A ? c + 0x20 : c) != prefix.utf8Start[i] { return false }
            i += 1
        }
        return true
    }

    /// U+FEFF or non-ASCII white space, which other parsers strip before they look at the scheme.
    private static func startsWithUnicodeSpace(_ b: UnsafeRawBufferPointer, _ at: Int) -> Bool {
        let b1 = at + 1 < b.count ? b[at + 1] : 0
        let b2 = at + 2 < b.count ? b[at + 2] : 0
        switch b[at] {
        case 0xC2: return b1 == 0x85 || b1 == 0xA0
        case 0xE1: return b1 == 0x9A && b2 == 0x80
        case 0xE2:
            return (b1 == 0x80 && ((b2 >= 0x80 && b2 <= 0x8A) || b2 == 0xA8 || b2 == 0xA9 || b2 == 0xAF))
                || (b1 == 0x81 && b2 == 0x9F)
        case 0xE3: return b1 == 0x80 && b2 == 0x80
        case 0xEF: return b1 == 0xBB && b2 == 0xBF
        default: return false
        }
    }
}
