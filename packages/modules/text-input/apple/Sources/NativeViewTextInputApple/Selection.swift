import Foundation

/// `NvEvent.p2` word typed view of the generated
/// ``NvTextInputSelectionPolicy/textInputEventSelectionPresent`` sentinel, written when `p0..p1`
/// carry an explicit ``NvTextSelection`` (`[anchorUtf8, focusUtf8, 1, 0, 0, 0]`).
public let nvTextInputEventSelectionPresent = UInt32(NvTextInputSelectionPolicy.textInputEventSelectionPresent)

/// Directional UTF-8 byte selection range inside an `nv.text_input` buffer.
///
/// `anchor` is the fixed end where the selection started and `focus` is the active caret end.
/// Apple `NSRange` / `UITextRange` widgets do not track selection direction, so native reads
/// produce ordered `(location, location + length)` with `anchor <= focus`.
public struct NvTextSelection: Equatable, Hashable, Sendable {
    public let anchor: UInt32
    public let focus: UInt32

    public init(anchor: UInt32, focus: UInt32) {
        self.anchor = anchor
        self.focus = focus
    }

    /// Creates a collapsed caret selection at UTF-8 byte offset `offset`.
    public static func collapsed(_ offset: UInt32) -> NvTextSelection {
        NvTextSelection(anchor: offset, focus: offset)
    }

    public var isCollapsed: Bool { anchor == focus }

    /// Returns ordered `(min, max)` selection with `anchor <= focus`.
    public var ordered: NvTextSelection {
        anchor <= focus ? self : NvTextSelection(anchor: focus, focus: anchor)
    }

    /// Floors `byteOffset` down to a valid UTF-8 scalar boundary inside `text`
    /// (matching Rust `str::floor_char_boundary(byteOffset.min(text.utf8.count))`).
    public static func floorUtf8CharBoundary(in text: String, byteOffset: Int) -> Int {
        let utf8 = text.utf8
        let total = utf8.count
        guard total > 0, byteOffset > 0 else { return 0 }
        var pos = min(byteOffset, total)
        if pos == total { return total }
        var idx = utf8.index(utf8.startIndex, offsetBy: pos)
        while pos > 0 && (utf8[idx] & 0xC0) == 0x80 {
            utf8.formIndex(before: &idx)
            pos -= 1
        }
        return pos
    }

    /// Clamps both `anchor` and `focus` down to valid UTF-8 scalar boundaries inside `text`.
    public func clamped(in text: String) -> NvTextSelection {
        let a = Self.floorUtf8CharBoundary(in: text, byteOffset: Int(clamping: anchor))
        let f = Self.floorUtf8CharBoundary(in: text, byteOffset: Int(clamping: focus))
        return NvTextSelection(anchor: UInt32(a), focus: UInt32(f))
    }

    /// Converts a UTF-8 byte offset in `text` into a UTF-16 code-unit offset.
    /// Out-of-bounds or mid-codepoint offsets clamp down via ``floorUtf8CharBoundary(in:byteOffset:)``.
    public static func utf8ByteToUtf16Offset(in text: String, byteOffset: Int) -> Int {
        let clamped = floorUtf8CharBoundary(in: text, byteOffset: byteOffset)
        guard clamped > 0 else { return 0 }
        let utf8 = text.utf8
        var bytePos = 0
        var u16Pos = 0
        var idx = utf8.startIndex
        while bytePos < clamped && idx < utf8.endIndex {
            let lead = utf8[idx]
            let stepBytes = lead < 0x80 ? 1 : (lead < 0xE0 ? 2 : (lead < 0xF0 ? 3 : 4))
            let take = min(stepBytes, clamped - bytePos)
            u16Pos += (stepBytes == 4 && take == 4) ? 2 : 1
            utf8.formIndex(&idx, offsetBy: take)
            bytePos += take
        }
        return u16Pos
    }

    /// Converts a UTF-16 code-unit offset in `text` into a canonical UTF-8 byte offset.
    /// Mid-surrogate offsets clamp down to the scalar's start byte; out-of-bounds clamp to `text.utf8.count`.
    public static func utf16OffsetToUtf8Byte(in text: String, utf16Offset: Int) -> Int {
        guard utf16Offset > 0 else { return 0 }
        let utf8 = text.utf8
        let totalBytes = utf8.count
        var bytePos = 0
        var u16Pos = 0
        var idx = utf8.startIndex
        while bytePos < totalBytes && idx < utf8.endIndex {
            if u16Pos >= utf16Offset { return bytePos }
            let lead = utf8[idx]
            let stepBytes = lead < 0x80 ? 1 : (lead < 0xE0 ? 2 : (lead < 0xF0 ? 3 : 4))
            let take = min(stepBytes, totalBytes - bytePos)
            let units = (stepBytes == 4 && take == 4) ? 2 : 1
            if u16Pos + units > utf16Offset {
                return bytePos
            }
            u16Pos += units
            utf8.formIndex(&idx, offsetBy: take)
            bytePos += take
        }
        return totalBytes
    }

    /// Converts this directional UTF-8 selection into an ordered, clamped UTF-16 `NSRange` within `text`.
    public func toUtf16Range(in text: String) -> NSRange {
        let a = Self.utf8ByteToUtf16Offset(in: text, byteOffset: Int(clamping: anchor))
        let f = Self.utf8ByteToUtf16Offset(in: text, byteOffset: Int(clamping: focus))
        let lo = min(a, f)
        let hi = max(a, f)
        return NSRange(location: lo, length: hi - lo)
    }

    /// Converts a UTF-16 `NSRange` within `text` into a canonical UTF-8 ``NvTextSelection``,
    /// returning `nil` when `range.location == NSNotFound` or negative.
    public static func fromUtf16Range(_ range: NSRange, in text: String) -> NvTextSelection? {
        guard range.location != NSNotFound, range.location >= 0, range.length >= 0 else { return nil }
        let endU16 = range.location <= Int.max - range.length ? range.location + range.length : Int.max
        let startUtf8 = utf16OffsetToUtf8Byte(in: text, utf16Offset: range.location)
        let endUtf8 = utf16OffsetToUtf8Byte(in: text, utf16Offset: endU16)
        return NvTextSelection(anchor: UInt32(startUtf8), focus: UInt32(endUtf8))
    }

    /// Clamps a UTF-16 caret/selection captured before a host text write into the written `text`
    /// and snaps it onto composed-character boundaries, so a preserved offset never lands between
    /// a surrogate pair (or inside a grapheme) of shorter or differently shaped text. The start
    /// snaps back to its character's start, a non-empty selection's end forward to its character's end.
    public static func preservedUtf16Range(_ range: NSRange, in text: String) -> NSRange {
        let ns = text as NSString
        let len = ns.length
        guard range.location != NSNotFound else { return NSRange(location: len, length: 0) }
        var start = min(max(range.location, 0), len)
        var end = max(range.length, 0) > len - start ? len : start + max(range.length, 0)
        if start < len { start = ns.rangeOfComposedCharacterSequence(at: start).location }
        guard range.length > 0 else { return NSRange(location: start, length: 0) }
        if end < len {
            let around = ns.rangeOfComposedCharacterSequence(at: end)
            if around.location != end { end = NSMaxRange(around) }
        }
        return NSRange(location: start, length: max(end, start) - start)
    }
}

/// Surface-space caret or selection bounding rectangle (`TextInputEvent.selectionRect = 6`).
public struct NvTextSelectionRect: Equatable, Hashable, Sendable {
    public let x: Float
    public let y: Float
    public let width: Float
    public let height: Float
    public let isRange: Bool
    public let clipped: Bool
    public let rtl: Bool
    public let composing: Bool
    public let queryGen: UInt32

    public init(
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        isRange: Bool = false,
        clipped: Bool = false,
        rtl: Bool = false,
        composing: Bool = false,
        queryGen: UInt32 = 0
    ) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
        self.isRange = isRange
        self.clipped = clipped
        self.rtl = rtl
        self.composing = composing
        self.queryGen = queryGen
    }

    public static let liveQuerySentinel: UInt32 =
        UInt32(truncatingIfNeeded: NvTextInputSelectionPolicy.textInputRectQueryLive)

    public func encodePayload() -> [UInt32] {
        let clean: (Float) -> Float = { $0.isFinite ? $0 : 0 }
        let cleanDim: (Float) -> Float = { ($0.isFinite && $0 > 0) ? $0 : 0 }
        var flags = UInt32(NvTextInputSelectionPolicy.textInputRectFlagPresent)
        if isRange { flags |= UInt32(NvTextInputSelectionPolicy.textInputRectFlagRange) }
        if clipped { flags |= UInt32(NvTextInputSelectionPolicy.textInputRectFlagClipped) }
        if rtl { flags |= UInt32(NvTextInputSelectionPolicy.textInputRectFlagRtl) }
        if composing { flags |= UInt32(NvTextInputSelectionPolicy.textInputRectFlagComposing) }
        return [
            clean(x).bitPattern,
            clean(y).bitPattern,
            cleanDim(width).bitPattern,
            cleanDim(height).bitPattern,
            flags,
            queryGen,
        ]
    }

    public static func decodePayload(_ words: [UInt32]) -> NvTextSelectionRect? {
        guard words.count >= 6 else { return nil }
        let flags = words[4]
        guard (flags & UInt32(NvTextInputSelectionPolicy.textInputRectFlagPresent)) != 0 else { return nil }
        let x = Float(bitPattern: words[0])
        let y = Float(bitPattern: words[1])
        let w = Float(bitPattern: words[2])
        let h = Float(bitPattern: words[3])
        guard x.isFinite, y.isFinite, w.isFinite, h.isFinite, w >= 0, h >= 0 else { return nil }
        return NvTextSelectionRect(
            x: x,
            y: y,
            width: w,
            height: h,
            isRange: (flags & UInt32(NvTextInputSelectionPolicy.textInputRectFlagRange)) != 0,
            clipped: (flags & UInt32(NvTextInputSelectionPolicy.textInputRectFlagClipped)) != 0,
            rtl: (flags & UInt32(NvTextInputSelectionPolicy.textInputRectFlagRtl)) != 0,
            composing: (flags & UInt32(NvTextInputSelectionPolicy.textInputRectFlagComposing)) != 0,
            queryGen: words[5]
        )
    }
}

/// Generation tracker and steady-state deduplicator for `NvTextSelectionRect` events.
public struct NvControlledSelectionRect: Sendable {
    private var lastQueryGen: UInt32 = 0
    private var lastEmitted: NvTextSelectionRect?

    public init() {}

    public mutating func shouldRunQuery(_ queryGen: UInt32) -> Bool {
        if queryGen == 0 {
            lastQueryGen = 0
            return false
        }
        if queryGen == lastQueryGen { return false }
        lastQueryGen = queryGen
        return true
    }

    public mutating func shouldEmit(_ rect: NvTextSelectionRect) -> Bool {
        if rect.queryGen != 0 { return true }
        if lastEmitted == rect { return false }
        lastEmitted = rect
        return true
    }

    public mutating func onUnsubscribed() {
        lastEmitted = nil
    }
}
