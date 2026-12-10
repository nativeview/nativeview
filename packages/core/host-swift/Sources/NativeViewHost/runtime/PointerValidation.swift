/// Ingress validation of pointer events and `NvPointerExt` records (matches Rust
/// `packages/core/abi/src/event/pointer.rs::validate_pointer_event` byte-for-byte).
internal enum PointerValidation {
    private static let internalFramingMask: UInt32 =
        nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagCustomNamed | nvEventFlagKeySplitBytes

    private static func isPointerKind(_ event: UInt32) -> Bool {
        (event >= InteractionEventId.pointerDown.rawValue && event <= InteractionEventId.pointerLeave.rawValue)
            || event == InteractionEventId.pointerCancel.rawValue
            || event == InteractionEventId.gotPointerCapture.rawValue
            || event == InteractionEventId.lostPointerCapture.rawValue
    }

    private static func isRawPointerKind(_ event: UInt32) -> Bool {
        event == InteractionEventId.pointerDown.rawValue
            || event == InteractionEventId.pointerMove.rawValue
            || event == InteractionEventId.pointerUp.rawValue
            || event == InteractionEventId.pointerLeave.rawValue
            || event == InteractionEventId.pointerCancel.rawValue
    }

    internal static func validate(
        index: Int,
        base: Int,
        records: UnsafeRawBufferPointer,
        flags: UInt32,
        slice: UnsafeRawBufferPointer
    ) throws(EventValidationError) {
        let isRaw = (flags & nvEventFlagRawPointer) != 0
        let hasExt = (flags & nvEventFlagPointerExt) != 0
        let table = UInt64(littleEndian: records.loadUnaligned(fromByteOffset: base + 8, as: UInt64.self))
        let event = UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 24, as: UInt32.self))
        guard table == nvTableInteraction && isPointerKind(event) else {
            // Raw trackpad samples are checked by `GestureValidation`.
            let trackpad = table == nvTableInteraction && GestureValidation.isTrackpadKind(event)
            if (isRaw && !trackpad) || hasExt { throw .invalidPointer(index: index) }
            return
        }
        let x = Float(bitPattern: UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 32, as: UInt32.self)))
        let y = Float(bitPattern: UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 36, as: UInt32.self)))
        let word3 = UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 44, as: UInt32.self))
        let ptrType = UInt8(truncatingIfNeeded: (word3 >> nvPointerTypeShift) & 0xFF)
        if (word3 & nvPointerReservedMask) != 0 || ptrType > nvPointerTypeTouch || !x.isFinite || !y.isFinite {
            throw .invalidPointer(index: index)
        }
        if isRaw {
            let node = canonicalHandle(UInt32(littleEndian: records.loadUnaligned(fromByteOffset: base + 20, as: UInt32.self)))
            if !isRawPointerKind(event) || node != 0 {
                throw .invalidPointer(index: index)
            }
        }
        guard hasExt else { return }
        guard (flags & internalFramingMask) == 0, slice.count >= Int(nvPointerExtSize) else {
            throw .invalidPointerExt(index: index)
        }
        func f32(_ off: Int) -> Float {
            Float(bitPattern: UInt32(littleEndian: slice.loadUnaligned(fromByteOffset: off, as: UInt32.self)))
        }
        let pressure = f32(0), tangential = f32(4), tiltX = f32(8), tiltY = f32(12)
        let twist = f32(16), width = f32(20), height = f32(24)
        let coalesced = UInt32(littleEndian: slice.loadUnaligned(fromByteOffset: 28, as: UInt32.self))
        let validRec = pressure.isFinite && pressure >= 0 && pressure <= 1
            && tangential.isFinite && tangential >= -1 && tangential <= 1
            && tiltX.isFinite && tiltX >= -90 && tiltX <= 90
            && tiltY.isFinite && tiltY >= -90 && tiltY <= 90
            && twist.isFinite && twist >= 0 && twist < 360
            && width.isFinite && width >= 0 && height.isFinite && height >= 0
            && coalesced <= nvPointerMaxCoalesced
            && slice.count == Int(nvPointerExtSize) + Int(coalesced) * Int(nvPointerSampleSize)
        guard validRec else { throw .invalidPointerExt(index: index) }
        let evTs = UInt64(littleEndian: records.loadUnaligned(fromByteOffset: base + 0, as: UInt64.self))
        var newest: UInt64 = 0
        for i in 0..<Int(coalesced) {
            let so = Int(nvPointerExtSize) + i * Int(nvPointerSampleSize)
            let sTs = UInt64(littleEndian: slice.loadUnaligned(fromByteOffset: so, as: UInt64.self))
            let sx = f32(so + 8), sy = f32(so + 12), sp = f32(so + 16)
            if newest > sTs || sTs > evTs || !sx.isFinite || !sy.isFinite || !sp.isFinite || sp < 0 || sp > 1 {
                throw .invalidPointerExt(index: index)
            }
            newest = sTs
        }
    }
}
