/// Uniform 64-byte `NvEvent` value types, table-scoped event discriminants, `EventFlags`,
/// `EventWire` constants, and `EventValidationError` (mirrors `packages/core/abi/src/event/`).

/// Bitflags for `NvEvent.flags` (modifiers, pointer button, capture, IME, and ingress framing).
public struct EventFlags: OptionSet, Hashable, Sendable {
    public let rawValue: UInt32

    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let modMeta = EventFlags(rawValue: nvEventFlagModMeta)
    public static let modCtrl = EventFlags(rawValue: nvEventFlagModCtrl)
    public static let modShift = EventFlags(rawValue: nvEventFlagModShift)
    public static let modAlt = EventFlags(rawValue: nvEventFlagModAlt)
    public static let modRepeat = EventFlags(rawValue: nvEventFlagModRepeat)
    public static let modMask = EventFlags(rawValue: 0x1F)
    public static let capture = EventFlags(rawValue: nvEventFlagCapture)
    public static let composing = EventFlags(rawValue: nvEventFlagComposing)
    public static let noBubble = EventFlags(rawValue: nvEventFlagNoBubble)
    public static let utf8Bytes = EventFlags(rawValue: nvEventFlagUtf8Bytes)
    public static let inlineKeyUtf8 = EventFlags(rawValue: nvEventFlagInlineKeyUtf8)
    public static let customNamed = EventFlags(rawValue: nvEventFlagCustomNamed)
    public static let keySplitBytes = EventFlags(rawValue: nvEventFlagKeySplitBytes)
    public static let targetLocalNorm = EventFlags(rawValue: nvEventFlagTargetLocalNorm)
    /// An untargeted host pointer sample the core resolves (`push_pointer_raw`).
    public static let rawPointer = EventFlags(rawValue: nvEventFlagRawPointer)
    /// `bytes` holds an `NvPointerExt` record (+ coalesced samples).
    public static let pointerExt = EventFlags(rawValue: nvEventFlagPointerExt)
    /// A press-drag-release scrub sample (`push_pointer_scrub`).
    public static let scrub = EventFlags(rawValue: nvEventFlagScrub)
    /// Flags only the pointer builders set.
    static let pointerBuilderBits: EventFlags = [.targetLocalNorm, .rawPointer, .pointerExt, .scrub]

    private static let internalFramingMask: UInt32 =
        nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagCustomNamed | nvEventFlagKeySplitBytes

    public static func fromModifiers(
        meta: Bool = false, ctrl: Bool = false, shift: Bool = false, alt: Bool = false, repeat isRepeat: Bool = false
    ) -> EventFlags {
        var bits: UInt32 = 0
        if meta { bits |= nvEventFlagModMeta }
        if ctrl { bits |= nvEventFlagModCtrl }
        if shift { bits |= nvEventFlagModShift }
        if alt { bits |= nvEventFlagModAlt }
        if isRepeat { bits |= nvEventFlagModRepeat }
        return EventFlags(rawValue: bits)
    }

    public func withPointerButton(_ button: UInt8) -> EventFlags {
        let cleared = rawValue & ~nvEventFlagButtonMask
        return EventFlags(rawValue: cleared | ((UInt32(button) & 0x07) << nvEventFlagButtonShift))
    }

    public var pointerButton: UInt8 {
        UInt8(truncatingIfNeeded: (rawValue & nvEventFlagButtonMask) >> nvEventFlagButtonShift)
    }

    public var meta: Bool { contains(.modMeta) }
    public var ctrl: Bool { contains(.modCtrl) }
    public var shift: Bool { contains(.modShift) }
    public var alt: Bool { contains(.modAlt) }
    public var isRepeat: Bool { contains(.modRepeat) }
    public var hasPrimaryModifier: Bool { meta || ctrl }
    public var isCapture: Bool { contains(.capture) }
    public var isComposing: Bool { contains(.composing) }
    public var bubbles: Bool { !contains(.noBubble) }
    public func withBubbles(_ bubbles: Bool) -> EventFlags {
        bubbles ? subtracting(.noBubble) : union(.noBubble)
    }
    public var withoutInternalFraming: EventFlags { EventFlags(rawValue: rawValue & ~Self.internalFramingMask) }
}

/// Table-scoped event discriminant for `nv.interaction` (`NvInteractionEvent`).
public enum InteractionEventId: UInt32, Sendable, CaseIterable {
    case press = 0, contextMenu = 1, focus = 2, blur = 3, keyDown = 4, keyUp = 5
    case pointerDown = 6, pointerMove = 7, pointerUp = 8, pointerEnter = 9, pointerLeave = 10, wheel = 11
    case pointerCancel = 12, gotPointerCapture = 13, lostPointerCapture = 14
    case magnify = 15, rotate = 16

    /// Corresponding bit in `NvTables.Interaction.eventsWord` (`NvInteractionEventSet`).
    public var eventBit: UInt32 { UInt32(1) << rawValue }
}

/// Table-scoped event discriminant for `nv.scroll` (`NvScrollEvent`).
public enum ScrollEventId: UInt32, Sendable, CaseIterable {
    case scroll = 0
    case snap = 1
    case prepare = 2

    /// Corresponding bit in `NvTables.Scroll.eventsWord` (`NvScrollEventSet`).
    public var eventBit: UInt32 { UInt32(1) << rawValue }
}

/// Table-scoped event discriminant for `nv.layout` (`NvLayoutEvent`).
public enum LayoutEventId: UInt32, Sendable, CaseIterable {
    case layout = 0
    case resize = 1

    /// Corresponding bit in `NvTables.Layout.eventsWord` (`NvLayoutEventSet`).
    public var eventBit: UInt32 { UInt32(1) << rawValue }
}

/// Constants for the compact little-endian `NV0V` v2 binary wire format (`packages/core/abi/src/event/wire.rs`).
public enum EventWire {
    /// `"NV0V"` little-endian (`0x5630564E`).
    public static let magic: UInt32 = 0x5630_564E
    public static let version: UInt16 = 2
    /// `magic[4] + version:u16 + count:u32 + bytes_len:u32`.
    public static let headerSize: Int = 14
    public static let recordSize: Int = Int(nvEventSize)
}

/// Ingress and wire-codec validation errors (mirrors `EventValidationError` + `DecodeError`).
public enum EventValidationError: Error, Equatable, Sendable {
    case truncated
    case invalidMagic(UInt32)
    case unsupportedVersion(UInt16)
    case trailingBytes(Int)
    case nullEventsPointer
    case nullBytesPointer
    case eventsLengthOverflow
    case bytesLengthOverflow
    case spanOutOfBounds(index: Int, offset: UInt32, len: UInt32, arenaLen: Int)
    case invalidUtf8(index: Int)
    case invalidInlineKeyLen(index: Int, len: UInt32)
    case invalidSplitKeyLen(index: Int, keyLen: UInt32, bytesLen: Int)
    case invalidCustomNameLen(index: Int, nameLen: UInt32, bytesLen: Int)
    case conflictingFlags(index: Int)
    case invalidTargetLocalNorm(index: Int)
    case invalidPointer(index: Int)
    case invalidPointerExt(index: Int)
    case invalidTrackpad(index: Int)
    case invalidGesture(index: Int)
}

/// Canonicalizes a raw generational handle (`SurfaceId` / `NodeId`) so index `0` is always `0`.
@inline(__always)
internal func canonicalHandle(_ raw: UInt32) -> UInt32 {
    (raw & NodeId.maxIndex) == 0 ? 0 : raw
}

/// Decoded value of one uniform 64-byte `NvEvent` record.
public struct EventRecord: Equatable, Sendable {
    public let timestamp: UInt64
    public let table: Key64
    public let surface: UInt32
    public let node: UInt32
    public let event: UInt32
    public let flags: EventFlags
    public let p0: UInt32
    public let p1: UInt32
    public let p2: UInt32
    public let p3: UInt32
    public let p4: UInt32
    public let p5: UInt32
    public let bytesOffset: UInt32
    public let bytesLen: UInt32

    public init(
        timestamp: UInt64, table: Key64, surface: UInt32, node: UInt32, event: UInt32,
        flags: EventFlags = [],
        p0: UInt32 = 0, p1: UInt32 = 0, p2: UInt32 = 0, p3: UInt32 = 0, p4: UInt32 = 0, p5: UInt32 = 0,
        bytesOffset: UInt32 = 0, bytesLen: UInt32 = 0
    ) {
        self.timestamp = timestamp
        self.table = table
        self.surface = canonicalHandle(surface)
        self.node = canonicalHandle(node)
        self.event = event
        self.flags = flags
        self.p0 = p0; self.p1 = p1; self.p2 = p2; self.p3 = p3; self.p4 = p4; self.p5 = p5
        self.bytesOffset = bytesOffset
        self.bytesLen = bytesLen
    }

    public var interaction: InteractionEventId? { table.value == nvTableInteraction ? InteractionEventId(rawValue: event) : nil }
    public var scrollEvent: ScrollEventId? { table.value == nvTableScroll ? ScrollEventId(rawValue: event) : nil }
    public var layoutEvent: LayoutEventId? { table.value == nvTableLayout ? LayoutEventId(rawValue: event) : nil }
    public var isCustom: Bool { table.value == nvTableCustom && flags.contains(.customNamed) }
    public var bubbles: Bool { flags.bubbles }

    public func payloadU32(_ index: Int) -> UInt32 {
        switch index {
        case 0: p0; case 1: p1; case 2: p2; case 3: p3; case 4: p4; case 5: p5
        default: 0
        }
    }

    public func payloadF32(_ index: Int) -> Float { Float(bitPattern: payloadU32(index)) }

    public func payloadU64(_ index: Int) -> UInt64 {
        UInt64(payloadU32(index)) | (UInt64(payloadU32(index + 1)) << 32)
    }

    public func payloadF64(_ index: Int) -> Double { Double(bitPattern: payloadU64(index)) }

    public var x: Float { Float(bitPattern: p0) }
    public var y: Float { Float(bitPattern: p1) }
    public var deltaX: Float { Float(bitPattern: p0) }
    public var deltaY: Float { Float(bitPattern: p1) }
    public var width: Float { Float(bitPattern: p2) }
    public var height: Float { Float(bitPattern: p3) }
    public var pointerId: UInt32 { p2 }
    public var pointerButtons: UInt16 { UInt16(truncatingIfNeeded: p3 & 0xFFFF) }
    public var pointerType: UInt8 { UInt8(truncatingIfNeeded: (p3 >> nvPointerTypeShift) & 0xFF) }
    /// W3C `isPrimary` (`payload[3]` bit 24).
    public var isPrimary: Bool { p3 & nvPointerPrimaryBit != 0 }
    public var isRawPointer: Bool { flags.contains(.rawPointer) }
    public var keyCode: UInt32 { p0 }
}

/// The `NvPointerExt` record: pressure `[0, 1]`, tangential pressure `[-1, 1]`, tilt `[-90, 90]`°,
/// twist `[0, 359]`°, contact size (logical px). Encoding clamps into these ranges.
public struct PointerExt: Equatable, Sendable {
    public var pressure: Float
    public var tangentialPressure: Float
    public var tiltX: Float
    public var tiltY: Float
    public var twist: Float
    public var width: Float
    public var height: Float

    public init(pressure: Float = 0, tangentialPressure: Float = 0, tiltX: Float = 0, tiltY: Float = 0,
                twist: Float = 0, width: Float = 0, height: Float = 0) {
        self.pressure = pressure
        self.tangentialPressure = tangentialPressure
        self.tiltX = tiltX
        self.tiltY = tiltY
        self.twist = twist
        self.width = width
        self.height = height
    }

    /// The record's little-endian words (`coalesced_count = 0`), clamped.
    var words: [UInt32] {
        func fit(_ v: Float, _ lo: Float, _ hi: Float) -> Float { v.isFinite ? min(hi, max(lo, v)) : 0 }
        return [
            fit(pressure, 0, 1), fit(tangentialPressure, -1, 1), fit(tiltX, -90, 90), fit(tiltY, -90, 90),
            fit(twist, 0, 359), fit(width, 0, .greatestFiniteMagnitude), fit(height, 0, .greatestFiniteMagnitude),
        ].map { $0.bitPattern.littleEndian } + [0]
    }

    /// Decodes the record at the start of `bytes` (`nil` when too short).
    init?(bytes: UnsafeRawBufferPointer) {
        guard bytes.count >= Int(nvPointerExtSize) else { return nil }
        func f(_ o: Int) -> Float { Float(bitPattern: UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: o, as: UInt32.self))) }
        self.init(pressure: f(0), tangentialPressure: f(4), tiltX: f(8), tiltY: f(12), twist: f(16), width: f(20), height: f(24))
    }
}
