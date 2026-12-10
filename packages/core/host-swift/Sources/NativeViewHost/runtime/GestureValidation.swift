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
