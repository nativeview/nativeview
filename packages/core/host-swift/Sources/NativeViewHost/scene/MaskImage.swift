import Foundation

/// Mask channel interpretation (`0 = Alpha`, `1 = Luminance`).
public enum NvMaskMode: UInt32, Equatable, Hashable, Sendable {
    case alpha = 0
    case luminance = 1
}

/// One validated `(offset, color)` gradient stop inside an [`NvMaskImage`].
public struct NvMaskStop: Equatable, Hashable, Sendable {
    public let offset: Float
    public let color: Rgba

    public init(offset: Float, color: Rgba) {
        self.offset = offset
        self.color = color
    }
}

/// Decoded and strictly validated `nv.res.mask_image` (`Visual::mask_image`) payload.
public enum NvMaskImageKind: Equatable, Hashable, Sendable {
    case linear(angleDeg: Float, stops: [NvMaskStop])
    case radial(cx: Float, cy: Float, rx: Float, ry: Float, stops: [NvMaskStop])
    case conic(cx: Float, cy: Float, startAngleRad: Float, stops: [NvMaskStop])
    case image(uri: String)
}

/// Validated `nv.res.mask_image` resource value.
public struct NvMaskImage: Equatable, Hashable, Sendable {
    public let mode: NvMaskMode
    public let kind: NvMaskImageKind

    public init(mode: NvMaskMode, kind: NvMaskImageKind) {
        self.mode = mode
        self.kind = kind
    }

    public var isLuminance: Bool { mode == .luminance }
}

@inline(__always)
private func loadU32LE(_ bytes: UnsafeRawBufferPointer, wordIndex: Int) -> UInt32 {
    let off = wordIndex * 4
    let b0 = UInt32(bytes[off])
    let b1 = UInt32(bytes[off + 1]) << 8
    let b2 = UInt32(bytes[off + 2]) << 16
    let b3 = UInt32(bytes[off + 3]) << 24
    return b0 | b1 | b2 | b3
}

@inline(__always)
private func loadF32LE(_ bytes: UnsafeRawBufferPointer, wordIndex: Int) -> Float {
    Float(bitPattern: loadU32LE(bytes, wordIndex: wordIndex))
}

private func isValidUtf8Bytes(_ bytes: UnsafeBufferPointer<UInt8>) -> Bool {
    var i = 0
    let n = bytes.count
    while i < n {
        let c0 = bytes[i]
        if c0 < 0x80 {
            i += 1
        } else if c0 >= 0xC2 && c0 <= 0xDF {
            if i + 1 >= n || (bytes[i + 1] & 0xC0) != 0x80 { return false }
            i += 2
        } else if c0 >= 0xE0 && c0 <= 0xEF {
            if i + 2 >= n { return false }
            let c1 = bytes[i + 1], c2 = bytes[i + 2]
            if (c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80 { return false }
            if c0 == 0xE0 && c1 < 0xA0 { return false }
            if c0 == 0xED && c1 >= 0xA0 { return false }
            i += 3
        } else if c0 >= 0xF0 && c0 <= 0xF4 {
            if i + 3 >= n { return false }
            let c1 = bytes[i + 1], c2 = bytes[i + 2], c3 = bytes[i + 3]
            if (c1 & 0xC0) != 0x80 || (c2 & 0xC0) != 0x80 || (c3 & 0xC0) != 0x80 { return false }
            if c0 == 0xF0 && c1 < 0x90 { return false }
            if c0 == 0xF4 && c1 > 0x8F { return false }
            i += 4
        } else {
            return false
        }
    }
    return true
}

private func startsWithAsciiCI(_ bytes: UnsafeBufferPointer<UInt8>, from start: Int, prefix: StaticString) -> Bool {
    let pLen = prefix.utf8CodeUnitCount
    if bytes.count - start < pLen { return false }
    return prefix.withUTF8Buffer { pBuf in
        for i in 0..<pLen {
            var a = bytes[start + i]
            if a >= 0x41 && a <= 0x5A { a += 0x20 }
            if a != pBuf[i] { return false }
        }
        return true
    }
}

private func startsWithUtf8BomOrWs(_ raw: UnsafeBufferPointer<UInt8>, from off: Int) -> Bool {
    let rem = raw.count - off
    if rem >= 3 && raw[off] == 0xEF && raw[off + 1] == 0xBB && raw[off + 2] == 0xBF { return true }
    if rem >= 2 && raw[off] == 0xC2 && (raw[off + 1] == 0x85 || raw[off + 1] == 0xA0) { return true }
    if rem >= 3 && raw[off] == 0xE1 && raw[off + 1] == 0x9A && raw[off + 2] == 0x80 { return true }
    if rem >= 3 && raw[off] == 0xE2 && raw[off + 1] == 0x80 {
        let b2 = raw[off + 2]
        if (b2 >= 0x80 && b2 <= 0x8A) || b2 == 0xA8 || b2 == 0xA9 || b2 == 0xAF { return true }
    }
    if rem >= 3 && raw[off] == 0xE2 && raw[off + 1] == 0x81 && raw[off + 2] == 0x9F { return true }
    if rem >= 3 && raw[off] == 0xE3 && raw[off + 1] == 0x80 && raw[off + 2] == 0x80 { return true }
    return false
}

private func isValidMaskUri(_ raw: UnsafeBufferPointer<UInt8>) -> Bool {
    if raw.isEmpty || raw.count > Int(nvMaskImageMaxUriBytes) { return false }
    if !isValidUtf8Bytes(raw) { return false }
    if raw.count >= 3 && raw[0] == 0xEF && raw[1] == 0xBB && raw[2] == 0xBF { return false }
    for i in 0..<raw.count {
        let ch = raw[i]
        if ch < 0x20 || ch == 0x7F || ch == 0x29 || ch == 0x22 || ch == 0x27 || ch == 0x5C {
            return false
        }
        if ch == 0x3C && i + 1 < raw.count && raw[i + 1] == 0x2F {
            return false
        }
    }
    var trim = 0
    while trim < raw.count && raw[trim] == 0x20 { trim += 1 }
    if trim == raw.count || startsWithUtf8BomOrWs(raw, from: trim) { return false }
    if startsWithAsciiCI(raw, from: trim, prefix: "javascript:")
        || startsWithAsciiCI(raw, from: trim, prefix: "vbscript:")
    {
        return false
    }
    if startsWithAsciiCI(raw, from: trim, prefix: "data:") {
        var mime = trim + 5
        while mime < raw.count && raw[mime] == 0x20 { mime += 1 }
        if startsWithAsciiCI(raw, from: mime, prefix: "text/html")
            || startsWithAsciiCI(raw, from: mime, prefix: "application/xhtml")
        {
            return false
        }
    }
    return true
}

private func decodeStops(_ bytes: UnsafeRawBufferPointer, totalWords: Int, hdrWords: Int, count: UInt32) -> [NvMaskStop]? {
    if count < nvMaskImageMinStops || count > nvMaskImageMaxStops { return nil }
    let n = Int(count)
    if totalWords != hdrWords + n * 2 { return nil }
    // Validate strictly before reserving capacity (zero-reserve-on-invalid).
    var prev: Float = 0.0
    for i in 0..<n {
        let off = loadF32LE(bytes, wordIndex: hdrWords + i * 2)
        if !off.isFinite || off < 0.0 || off > 1.0 || off < prev { return nil }
        prev = off
    }
    var stops: [NvMaskStop] = []
    stops.reserveCapacity(n)
    for i in 0..<n {
        let off = loadF32LE(bytes, wordIndex: hdrWords + i * 2)
        let rgba = Rgba(packed: loadU32LE(bytes, wordIndex: hdrWords + i * 2 + 1))
        stops.append(NvMaskStop(offset: off, color: rgba))
    }
    return stops
}

/// Validates and decodes an `nv.res.mask_image` byte slice (zero-reserve-on-invalid).
public func nvDecodeMaskImage(_ bytes: UnsafeRawBufferPointer) -> NvMaskImage? {
    if (bytes.count & 3) != 0 || bytes.count < 4 { return nil }
    let words = bytes.count >> 2
    let hdr = loadU32LE(bytes, wordIndex: 0)
    if (hdr & nvMaskImageReservedMask) != 0 { return nil }
    let modeRaw = (hdr & nvMaskImageModeMask) >> nvMaskImageModeShift
    if modeRaw > nvMaskModeMax { return nil }
    let mode: NvMaskMode = (modeRaw == nvMaskModeLuminance) ? .luminance : .alpha
    let tag = hdr & nvMaskImageTagMask

    switch tag {
    case nvMaskImageTagLinear:
        let hdrW = Int(nvMaskImageLinearHdrWords)
        if words < hdrW { return nil }
        let angleDeg = loadF32LE(bytes, wordIndex: 1)
        let count = loadU32LE(bytes, wordIndex: 2)
        guard angleDeg.isFinite, let stops = decodeStops(bytes, totalWords: words, hdrWords: hdrW, count: count) else {
            return nil
        }
        return NvMaskImage(mode: mode, kind: .linear(angleDeg: angleDeg, stops: stops))

    case nvMaskImageTagRadial:
        let hdrW = Int(nvMaskImageRadialHdrWords)
        if words < hdrW { return nil }
        let cx = loadF32LE(bytes, wordIndex: 1)
        let cy = loadF32LE(bytes, wordIndex: 2)
        let rx = loadF32LE(bytes, wordIndex: 3)
        let ry = loadF32LE(bytes, wordIndex: 4)
        let count = loadU32LE(bytes, wordIndex: 5)
        guard cx.isFinite, cy.isFinite, rx.isFinite, ry.isFinite, rx >= 0.0, ry >= 0.0,
              let stops = decodeStops(bytes, totalWords: words, hdrWords: hdrW, count: count) else {
            return nil
        }
        return NvMaskImage(mode: mode, kind: .radial(cx: cx, cy: cy, rx: rx, ry: ry, stops: stops))

    case nvMaskImageTagConic:
        let hdrW = Int(nvMaskImageConicHdrWords)
        if words < hdrW { return nil }
        let cx = loadF32LE(bytes, wordIndex: 1)
        let cy = loadF32LE(bytes, wordIndex: 2)
        let startRad = loadF32LE(bytes, wordIndex: 3)
        let count = loadU32LE(bytes, wordIndex: 4)
        guard cx.isFinite, cy.isFinite, startRad.isFinite,
              let stops = decodeStops(bytes, totalWords: words, hdrWords: hdrW, count: count) else {
            return nil
        }
        return NvMaskImage(mode: mode, kind: .conic(cx: cx, cy: cy, startAngleRad: startRad, stops: stops))

    case nvMaskImageTagImage:
        let hdrW = Int(nvMaskImageImageHdrWords)
        if words < hdrW { return nil }
        let byteLen = Int(loadU32LE(bytes, wordIndex: 1))
        if byteLen <= 0 || byteLen > Int(nvMaskImageMaxUriBytes) { return nil }
        let uriWords = (byteLen + 3) / 4
        if words != hdrW + uriWords { return nil }
        guard let base = bytes.baseAddress else { return nil }
        let rawPtr = base.advanced(by: hdrW * 4).assumingMemoryBound(to: UInt8.self)
        for pad in byteLen..<(uriWords * 4) {
            if rawPtr[pad] != 0 { return nil }
        }
        let rawBuf = UnsafeBufferPointer(start: rawPtr, count: byteLen)
        guard isValidMaskUri(rawBuf) else { return nil }
        let uri = String(decoding: rawBuf, as: UTF8.self)
        return NvMaskImage(mode: mode, kind: .image(uri: uri))

    default:
        return nil
    }
}

/// Convenience overload decoding from a Swift `[UInt8]` buffer.
public func nvDecodeMaskImage(_ bytes: [UInt8]) -> NvMaskImage? {
    bytes.withUnsafeBytes { nvDecodeMaskImage($0) }
}
