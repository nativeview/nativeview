/// Ingress validation of trackpad `Magnify` / `Rotate` samples and `nv.gesture` events (matches Rust
/// `packages/core/abi/src/event/gesture.rs::validate_gesture_event` byte-for-byte).
internal enum GestureValidation {
    private static let framing: UInt32 = nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagCustomNamed
        | nvEventFlagKeySplitBytes | nvEventFlagTargetLocalNorm | nvEventFlagPointerExt

    internal static func isTrackpadKind(_ event: UInt32) -> Bool {
        event == nvInteractionEventMagnify || event == nvInteractionEventRotate
    }

    internal static func validate(
        index: Int,
        base: Int,
        records: UnsafeRawBufferPointer,
        flags: UInt32,
        slice: UnsafeRawBufferPointer
    ) throws(EventValidationError) {
        let table = UInt64(littleEndian: records.loadUnaligned(fromByteOffset: base + 8, as: UInt64.self))
        let event = UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 24, as: UInt32.self))
        func word(_ i: Int) -> UInt32 {
            UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 32 + 4 * i, as: UInt32.self))
        }
        func f32(_ i: Int) -> Float { Float(bitPattern: word(i)) }
        if table == nvTableGesture {
            func finite(_ words: Range<Int>) -> Bool { words.allSatisfy { f32($0).isFinite } }
            func phaseWord(_ i: Int) -> Bool { word(i) <= nvGesturePhaseCancelled }
            let kindOk: Bool
            switch event {
            case nvGestureEventTap, nvGestureEventLongPress: kindOk = word(5) == 0 && slice.isEmpty
            case nvGestureEventPan:
                kindOk = finite(3..<5) && (slice.isEmpty || (slice.count == Int(nvPanExtSize) && (0..<4).allSatisfy {
                    Float(bitPattern: UInt32(littleEndian: slice.loadUnaligned(fromByteOffset: 4 * $0, as: UInt32.self))).isFinite
                }))
            case nvGestureEventSwipe: kindOk = finite(4..<6) && slice.isEmpty
            case nvGestureEventPinch, nvGestureEventRotate: kindOk = finite(3..<6) && slice.isEmpty
            case nvGestureEventStateChange:
                // `[from | touch_phase << 8, to, handle]` + `NvGestureTouch` records.
                let from = word(3) & ~(0xFF << nvGestureTouchShift)
                let touch = (word(3) >> nvGestureTouchShift) & 0xFF
                kindOk = from <= nvGesturePhaseCancelled && touch <= nvGestureTouchCancel && phaseWord(4)
                    && touchesValid(slice)
            case nvGestureEventCustom: kindOk = true
            default: kindOk = false
            }
            let phase = (word(0) >> nvGesturePhaseShift) & 0xFF
            guard kindOk, phase <= nvGesturePhaseCancelled, finite(1..<3), (flags & (framing | nvEventFlagRawPointer)) == 0
            else { throw .invalidGesture(index: index) }
            return
        }
        guard table == nvTableInteraction && isTrackpadKind(event) else { return }
        let delta = f32(2)
        let node = canonicalHandle(UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 20, as: UInt32.self)))
        let ok = f32(0).isFinite && f32(1).isFinite && delta.isFinite
            && (event == nvInteractionEventRotate || delta > 0)
            && word(3) <= nvTrackpadPhaseCancelled && word(4) == 0 && word(5) == 0
            && (flags & framing) == 0 && slice.isEmpty
            && ((flags & nvEventFlagRawPointer) == 0 || node == 0)
        guard ok else { throw .invalidTrackpad(index: index) }
    }

    /// At most `nvGestureMaxTouches` whole `NvGestureTouch` records with finite positions and known
    /// pointer types.
    private static func touchesValid(_ slice: UnsafeRawBufferPointer) -> Bool {
        let size = Int(nvGestureTouchSize)
        guard slice.count % size == 0, slice.count <= Int(nvGestureMaxTouches) * size else { return false }
        return stride(from: 0, to: slice.count, by: size).allSatisfy { o in
            func w(_ i: Int) -> UInt32 { UInt32(littleEndian: slice.loadUnaligned(fromByteOffset: o + 4 * i, as: UInt32.self)) }
            return Float(bitPattern: w(0)).isFinite && Float(bitPattern: w(1)).isFinite && w(3) <= UInt32(nvPointerTypeTouch)
        }
    }
}

extension EventBatchBuilder {
    /// An untargeted OS trackpad sample (`RAW_POINTER`, Rust `try_push_trackpad_raw`) the core hit-tests
    /// at its focal point `(x, y)`: `delta` is the scale multiplier of a `.magnify` (`> 0`, `1` = no
    /// change) or the clockwise radians of a `.rotate`; `phase` is an `nvTrackpadPhase*` value and only
    /// modifier flags are kept. Returns `false` (nothing pushed) for a sample ingress would reject.
    @discardableResult
    public mutating func pushTrackpadRaw(
        surface: UInt32, timestamp: UInt64, event: InteractionEventId, x: Float, y: Float, delta: Float,
        phase: UInt32, flags: EventFlags = []
    ) -> Bool {
        pushTrackpad(surface: surface, node: 0, timestamp: timestamp, event: event, x: x, y: y, delta: delta,
                     phase: phase, flags: flags)
    }

    /// ``pushTrackpadRaw(surface:timestamp:event:x:y:delta:phase:flags:)`` for `node == 0`, else the
    /// targeted (resolved) event at `node`; the same checks either way.
    @discardableResult
    public mutating func pushTrackpad(
        surface: UInt32, node: UInt32, timestamp: UInt64, event: InteractionEventId, x: Float, y: Float,
        delta: Float, phase: UInt32, flags: EventFlags = []
    ) -> Bool {
        let magnify = event == .magnify
        guard magnify || event == .rotate, x.isFinite, y.isFinite, delta.isFinite, !magnify || delta > 0,
              phase <= nvTrackpadPhaseCancelled
        else { return false }
        pushTableEvent(
            table: Key64(nvTableInteraction), surface: surface, node: node, timestamp: timestamp, event: event.rawValue,
            flags: flags.intersection(.modMask).union(node == 0 ? .rawPointer : []), p0: x.bitPattern,
            p1: y.bitPattern, p2: delta.bitPattern, p3: phase
        )
        return true
    }

    /// A raw trackpad pinch sample (`scale`: multiplier, `> 0`); see ``pushTrackpadRaw(surface:timestamp:event:x:y:delta:phase:flags:)``.
    @discardableResult
    public mutating func pushMagnifyRaw(
        surface: UInt32, timestamp: UInt64, x: Float, y: Float, scale: Float, phase: UInt32, flags: EventFlags = []
    ) -> Bool {
        pushTrackpadRaw(surface: surface, timestamp: timestamp, event: .magnify, x: x, y: y, delta: scale, phase: phase, flags: flags)
    }

    /// A raw trackpad rotation sample (`radians`: clockwise); see ``pushTrackpadRaw(surface:timestamp:event:x:y:delta:phase:flags:)``.
    @discardableResult
    public mutating func pushRotateRaw(
        surface: UInt32, timestamp: UInt64, x: Float, y: Float, radians: Float, phase: UInt32, flags: EventFlags = []
    ) -> Bool {
        pushTrackpadRaw(surface: surface, timestamp: timestamp, event: .rotate, x: x, y: y, delta: radians, phase: phase, flags: flags)
    }
}

/// Ingress validation of `InteractionEvent.paste` and `LayoutEvent.visibility` (mirrors Rust
/// `packages/core/abi/src/event/{paste,visibility}.rs`).
internal enum PasteVisibilityValidation {
    private static let forbidden: UInt32 = nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagKeySplitBytes
        | nvEventFlagCustomNamed | nvEventFlagTargetLocalNorm | nvEventFlagRawPointer | nvEventFlagPointerExt | nvEventFlagScrub
    private static let pasteKnown: UInt32 = nvPasteFlagHasText | nvPasteFlagHasHtml | nvPasteFlagHasFiles | nvPasteFlagTruncated
    private static let visKnown: UInt32 = nvVisibilityFlagVisible | nvVisibilityFlagInitial

    @inline(__always)
    private static func u32(_ buf: UnsafeRawBufferPointer, _ off: Int) -> UInt32 {
        UInt32(littleEndian: buf.loadUnaligned(fromByteOffset: off, as: UInt32.self))
    }

    internal static func validate(
        index: Int, base: Int, records: UnsafeRawBufferPointer, flags: UInt32, slice: UnsafeRawBufferPointer
    ) throws(EventValidationError) {
        let table = UInt64(littleEndian: records.loadUnaligned(fromByteOffset: base + 8, as: UInt64.self))
        let event = u32(records, base + 24)
        let p0 = u32(records, base + 32); let p1 = u32(records, base + 36)
        let p2 = u32(records, base + 40); let p3 = u32(records, base + 44)
        let p4 = u32(records, base + 48); let p5 = u32(records, base + 52)
        if table == nvTableLayout && event == nvLayoutEventVisibility {
            let ratio = Float(bitPattern: p1), vw = Float(bitPattern: p2), vh = Float(bitPattern: p3)
            guard slice.isEmpty, (flags & forbidden) == 0, (p0 & ~visKnown) == 0,
                  ratio.isFinite, ratio >= 0, ratio <= 1, vw.isFinite, vw >= 0, vh.isFinite, vh >= 0, p4 == 0, p5 == 0
            else { throw .invalidVisibility(index: index) }
            return
        }
        guard table == nvTableInteraction && event == nvInteractionEventPaste else { return }
        if (flags & forbidden) != 0 { throw .conflictingFlags(index: index) }
        guard (p0 & ~pasteKnown) == 0, p4 == 0, p5 == 0, p1 <= nvPasteMaxFiles,
              (p2 == 0 || (p0 & nvPasteFlagHasText) != 0), (p3 == 0 || (p0 & nvPasteFlagHasHtml) != 0),
              ((p1 > 0) == ((p0 & nvPasteFlagHasFiles) != 0))
        else { throw .invalidPaste(index: index) }
        let maxBytes = Int(nvPasteMaxPayloadBytes)
        if slice.count > maxBytes { throw .pastePayloadTooLarge(index: index, len: slice.count, max: maxBytes) }
        if p1 == 0 && p2 == 0 && p3 == 0 {
            if !slice.isEmpty { throw .invalidPaste(index: index) }
            return
        }
        let sliceLen = UInt64(slice.count), hdr = UInt64(nvPasteHeaderBytes)
        guard sliceLen >= hdr, u32(slice, 0) == nvPasteWireMagic,
              u32(slice, 4) == p2, u32(slice, 8) == p3, u32(slice, 12) == p1
        else { throw .invalidPaste(index: index) }
        var cursor = hdr
        func spanUtf8(_ n: UInt32) throws(EventValidationError) {
            let len = UInt64(n)
            guard len <= sliceLen - cursor else { throw .invalidPaste(index: index) }
            if len > 0 {
                let s = Int(cursor), e = Int(cursor + len)
                if !Utf8.isValid(UnsafeRawBufferPointer(rebasing: slice[s..<e])) { throw .invalidUtf8(index: index) }
            }
            cursor += len
        }
        try spanUtf8(p2)
        try spanUtf8(p3)
        let fhdr = UInt64(nvPasteFileHeaderBytes)
        for _ in 0..<p1 {
            guard fhdr <= sliceLen - cursor else { throw .invalidPaste(index: index) }
            let off = Int(cursor)
            let nLen = u32(slice, off), mLen = u32(slice, off + 4), dLen = UInt64(u32(slice, off + 8))
            cursor += fhdr
            try spanUtf8(nLen)
            try spanUtf8(mLen)
            guard dLen <= sliceLen - cursor else { throw .invalidPaste(index: index) }
            cursor += dLen
        }
        if cursor != sliceLen { throw .invalidPaste(index: index) }
    }
}
