import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi

// MARK: - Core Event & Gesture Types

/// High-level SwiftUI event kind bridged over `NativeViewHost` uniform 64-byte `NvEvent` batches.
public enum NvEventKind: UInt8, Sendable, Hashable {
    case press = 1
    case contextMenu = 2
    case scroll = 3
    case tableEvent = 4
    case focus = 5
    case blur = 6
    case layout = 7
    case custom = 8
    case keyDown = 12
    case keyUp = 13
    case pointerDown = 15
    case pointerMove = 16
    case pointerUp = 17
    case pointerEnter = 18
    case pointerLeave = 19
    case wheel = 20
    case pointerCancel = 21
    case gotPointerCapture = 22
    case lostPointerCapture = 23
    case scrollSnap = 24
    case magnify = 25
    case rotate = 26
    case scrollPrepare = 27
}

/// Gesture arbitration outcome mirroring `GestureDisposition` in `packages/core/interop`.
public enum NvGestureDisposition: UInt8, Sendable, Hashable {
    case claim = 1
    case passThrough = 2
    case deferToParent = 3
}

/// Typed event payload carried by ``NvEvent`` (binary, zero JSON).
public enum NvEventPayload: Sendable, Equatable {
    case empty
    case point(x: Float, y: Float)
    case scroll(x: Float, y: Float, contentWidth: Float = 0, contentHeight: Float = 0)
    case tableText(table: Key64, event: UInt32, text: String)
    case tableWords(table: Key64, event: UInt32, p0: UInt32 = 0, p1: UInt32 = 0, p2: UInt32 = 0, p3: UInt32 = 0, p4: UInt32 = 0, p5: UInt32 = 0)
    case layout(x: Float = 0, y: Float = 0, width: Float, height: Float)
    case binValue(Data)
    case key(key: String, code: String = "", modifiers: UInt8 = 0, keyCode: UInt32 = 0, isComposing: Bool = false)
    case pointer(x: Float, y: Float, modifiers: UInt8 = 0, flags: UInt8 = 0)
    case wheel(deltaX: Float, deltaY: Float, modifiers: UInt8 = 0)
    /// `magnify` (`delta`: scale multiplier) / `rotate` (`delta`: clockwise radians) at the focal
    /// point, with its `nvTrackpadPhase*` value.
    case trackpad(x: Float, y: Float, delta: Float, phase: UInt32, modifiers: UInt8 = 0)

    /// Zero-copy view over `.binValue(Data)` payloads encoded in `NvBinValue` format.
    public func withBinValueView<R>(_ body: (NvBinValueView) throws -> R) throws -> R? {
        guard case let .binValue(data) = self, !data.isEmpty else {
            return nil
        }
        return try NvBinValueView.withParsed(data, body)
    }
}

/// Decoded outbound or inbound NV event with strongly typed payload (binary).
public struct NvEvent: Sendable, Equatable {
    public let surfaceId: UInt32
    public let nodeId: UInt32
    public let timestampUs: UInt64
    public let kind: NvEventKind
    public let name: String?
    public let payload: NvEventPayload

    public init(
        surfaceId: UInt32,
        nodeId: UInt32,
        timestampUs: UInt64,
        kind: NvEventKind,
        name: String? = nil,
        payload: NvEventPayload = .empty
    ) {
        self.surfaceId = surfaceId
        self.nodeId = nodeId
        self.timestampUs = timestampUs
        self.kind = kind
        self.name = name
        self.payload = payload
    }

    /// Wall-clock timestamp in microseconds for host-originated events.
    public static func nowUs() -> UInt64 { UInt64(Date().timeIntervalSince1970 * 1_000_000) }

    /// Borrows a zero-copy ``NvBinValueView`` if `payload` holds a valid `NvBinValue` buffer.
    public func withBinValueView<R>(_ body: (NvBinValueView) throws -> R) throws -> R? {
        try payload.withBinValueView(body)
    }
}

// MARK: - `NativeViewHost.EventBatchBuilder` / `EventBatchReader` Bridge

public extension EventBatchBuilder {
    /// Builds a reusable uniform 64-byte event batch from Swift ``NvEvent`` values.
    init(events: [NvEvent]) {
        self.init(eventCapacity: events.count)
        for event in events {
            push(event)
        }
    }

    /// Appends a high-level ``NvEvent`` using `NativeViewHost`'s typed `EventBatchBuilder` encoders.
    mutating func push(_ event: NvEvent) {
        let s = event.surfaceId
        let n = event.nodeId
        let ts = event.timestampUs
        switch event.kind {
        case .press:
            let (x, y) = pointPayload(event.payload)
            pushPress(surface: s, node: n, timestamp: ts, x: x, y: y)
        case .contextMenu:
            let (x, y) = pointPayload(event.payload)
            pushContextMenu(surface: s, node: n, timestamp: ts, x: x, y: y)
        case .focus:
            pushFocus(surface: s, node: n, timestamp: ts)
        case .blur:
            pushBlur(surface: s, node: n, timestamp: ts)
        case .keyDown, .keyUp:
            let id: InteractionEventId = event.kind == .keyDown ? .keyDown : .keyUp
            if case let .key(key, code, modifiers, keyCode, isComposing) = event.payload {
                var flags = EventFlags(rawValue: UInt32(modifiers) & EventFlags.modMask.rawValue)
                if isComposing { flags.insert(.composing) }
                pushKey(surface: s, node: n, timestamp: ts, event: id, key: key, code: code, flags: flags, keyCode: keyCode)
            } else {
                pushKey(surface: s, node: n, timestamp: ts, event: id, key: "")
            }
        case .pointerDown, .pointerMove, .pointerUp, .pointerEnter, .pointerLeave, .pointerCancel,
             .gotPointerCapture, .lostPointerCapture:
            let id: InteractionEventId
            switch event.kind {
            case .pointerDown: id = .pointerDown
            case .pointerMove: id = .pointerMove
            case .pointerUp: id = .pointerUp
            case .pointerEnter: id = .pointerEnter
            case .pointerCancel: id = .pointerCancel
            case .gotPointerCapture: id = .gotPointerCapture
            case .lostPointerCapture: id = .lostPointerCapture
            default: id = .pointerLeave
            }
            if case let .pointer(x, y, modifiers, pflags) = event.payload {
                var flags = EventFlags(rawValue: UInt32(modifiers) & EventFlags.modMask.rawValue)
                    .withPointerButton(pflags & 0x07)
                if (pflags & 0x08) != 0 { flags.insert(.capture) }
                pushPointer(surface: s, node: n, timestamp: ts, event: id, x: x, y: y, flags: flags)
            } else {
                pushPointer(surface: s, node: n, timestamp: ts, event: id, x: 0, y: 0)
            }
        case .wheel:
            if case let .wheel(dx, dy, modifiers) = event.payload {
                let flags = EventFlags(rawValue: UInt32(modifiers) & EventFlags.modMask.rawValue)
                pushWheel(surface: s, node: n, timestamp: ts, deltaX: dx, deltaY: dy, flags: flags)
            } else {
                pushWheel(surface: s, node: n, timestamp: ts, deltaX: 0, deltaY: 0)
            }
        case .magnify, .rotate:
            guard case let .trackpad(x, y, delta, phase, modifiers) = event.payload else { return }
            let flags = EventFlags(rawValue: UInt32(modifiers)).intersection([.modMeta, .modCtrl, .modShift, .modAlt])
            pushTrackpad(surface: s, node: n, timestamp: ts, event: event.kind == .magnify ? .magnify : .rotate,
                         x: x, y: y, delta: delta, phase: phase, flags: flags)
        case .tableEvent:
            if case let .tableText(table, eventId, text) = event.payload {
                pushTableEventText(table: table, surface: s, node: n, timestamp: ts, event: eventId, text: text)
            } else if case let .tableWords(table, eventId, p0, p1, p2, p3, p4, p5) = event.payload {
                pushTableEvent(table: table, surface: s, node: n, timestamp: ts, event: eventId, p0: p0, p1: p1, p2: p2, p3: p3, p4: p4, p5: p5)
            }
        case .scroll:
            if case let .scroll(x, y, cw, ch) = event.payload {
                pushScroll(surface: s, node: n, timestamp: ts, x: x, y: y, contentWidth: cw, contentHeight: ch)
            } else {
                pushScroll(surface: s, node: n, timestamp: ts, x: 0, y: 0)
            }
        case .scrollSnap:
            if case let .scroll(x, y, cw, ch) = event.payload {
                pushScrollSnap(surface: s, node: n, timestamp: ts, x: x, y: y, contentWidth: cw, contentHeight: ch)
            } else {
                pushScrollSnap(surface: s, node: n, timestamp: ts, x: 0, y: 0)
            }
        case .scrollPrepare:
            if case let .scroll(x, y, w, h) = event.payload {
                pushScrollPrepare(surface: s, node: n, timestamp: ts, x: x, y: y, width: w, height: h)
            } else {
                pushScrollPrepare(surface: s, node: n, timestamp: ts, x: 0, y: 0, width: 0, height: 0)
            }
        case .layout:
            if case let .layout(x, y, w, h) = event.payload {
                pushLayout(surface: s, node: n, timestamp: ts, x: x, y: y, width: w, height: h)
            } else {
                pushLayout(surface: s, node: n, timestamp: ts, x: 0, y: 0, width: 0, height: 0)
            }
        case .custom:
            let data: Data
            if case let .binValue(d) = event.payload { data = d } else { data = Data() }
            pushCustom(surface: s, node: n, timestamp: ts, name: event.name ?? "", data: data)
        }
    }

    /// Encodes a structured ``NvBinValue`` payload and pushes a named custom event.
    mutating func pushCustomEvent(
        surfaceId: UInt32,
        nodeId: UInt32 = 1,
        timestampUs: UInt64 = NvEvent.nowUs(),
        name: String,
        value: NvBinValue
    ) throws {
        let encoded = try value.encode()
        try encoded.withUnsafeBytes { raw in
            try tryPushCustom(surface: surfaceId, node: nodeId, timestamp: timestampUs, name: name, data: raw)
        }
    }

    private func pointPayload(_ payload: NvEventPayload) -> (Float, Float) {
        if case let .point(x, y) = payload { return (x, y) }
        return (0, 0)
    }

}

public extension EventBatchReader {
    /// Decodes a single validated 64-byte record into a high-level ``NvEvent`` (`nil` for unrecognized records).
    func decodeEvent(at index: Int) -> NvEvent? {
        guard let rec = record(at: index) else { return nil }
        if rec.table.value == nvTableCustom {
            let name = rec.flags.contains(.customNamed) ? customName(at: index) : ""
            return NvEvent(
                surfaceId: rec.surface,
                nodeId: rec.node,
                timestampUs: rec.timestamp,
                kind: .custom,
                name: name,
                payload: .binValue(Data(customData(at: index)))
            )
        }
        if let id = rec.interaction {
            let kind: NvEventKind
            let payload: NvEventPayload
            switch id {
            case .press:
                kind = .press
                payload = .point(x: rec.x, y: rec.y)
            case .contextMenu:
                kind = .contextMenu
                payload = .point(x: rec.x, y: rec.y)
            case .focus:
                kind = .focus
                payload = .empty
            case .blur:
                kind = .blur
                payload = .empty
            case .keyDown, .keyUp:
                kind = (id == .keyDown) ? .keyDown : .keyUp
                payload = .key(
                    key: key(at: index),
                    code: code(at: index),
                    modifiers: UInt8(rec.flags.rawValue & EventFlags.modMask.rawValue),
                    keyCode: rec.keyCode,
                    isComposing: rec.flags.isComposing
                )
            case .pointerDown, .pointerMove, .pointerUp, .pointerEnter, .pointerLeave, .pointerCancel,
                 .gotPointerCapture, .lostPointerCapture:
                switch id {
                case .pointerDown: kind = .pointerDown
                case .pointerMove: kind = .pointerMove
                case .pointerUp: kind = .pointerUp
                case .pointerEnter: kind = .pointerEnter
                case .pointerCancel: kind = .pointerCancel
                case .gotPointerCapture: kind = .gotPointerCapture
                case .lostPointerCapture: kind = .lostPointerCapture
                default: kind = .pointerLeave
                }
                let pflags = rec.flags.pointerButton | (rec.flags.isCapture ? 0x08 : 0)
                payload = .pointer(
                    x: rec.x,
                    y: rec.y,
                    modifiers: UInt8(rec.flags.rawValue & EventFlags.modMask.rawValue),
                    flags: pflags
                )
            case .wheel:
                kind = .wheel
                payload = .wheel(
                    deltaX: rec.deltaX,
                    deltaY: rec.deltaY,
                    modifiers: UInt8(rec.flags.rawValue & EventFlags.modMask.rawValue)
                )
            case .magnify, .rotate:
                kind = id == .magnify ? .magnify : .rotate
                payload = .trackpad(
                    x: rec.x, y: rec.y, delta: rec.width, phase: rec.p3,
                    modifiers: UInt8(rec.flags.rawValue & EventFlags.modMask.rawValue)
                )
            }
            return NvEvent(surfaceId: rec.surface, nodeId: rec.node, timestampUs: rec.timestamp, kind: kind, payload: payload)
        }
        if let scrollEvent = rec.scrollEvent {
            let kind: NvEventKind = switch scrollEvent {
            case .scroll: .scroll
            case .snap: .scrollSnap
            case .prepare: .scrollPrepare
            }
            return NvEvent(
                surfaceId: rec.surface,
                nodeId: rec.node,
                timestampUs: rec.timestamp,
                kind: kind,
                payload: .scroll(x: rec.x, y: rec.y, contentWidth: rec.width, contentHeight: rec.height)
            )
        }
        if rec.layoutEvent == .layout {
            return NvEvent(
                surfaceId: rec.surface,
                nodeId: rec.node,
                timestampUs: rec.timestamp,
                kind: .layout,
                payload: .layout(x: rec.x, y: rec.y, width: rec.width, height: rec.height)
            )
        }
        if rec.flags.contains(.utf8Bytes) {
            return NvEvent(surfaceId: rec.surface, nodeId: rec.node, timestampUs: rec.timestamp, kind: .tableEvent,
                           payload: .tableText(table: rec.table, event: rec.event, text: text(at: index)))
        }
        if rec.bytesLen == 0 && rec.flags.rawValue == 0 &&
            rec.table.value != nvTableInteraction && rec.table.value != nvTableScroll && rec.table.value != nvTableLayout {
            return NvEvent(surfaceId: rec.surface, nodeId: rec.node, timestampUs: rec.timestamp, kind: .tableEvent,
                           payload: .tableWords(table: rec.table, event: rec.event, p0: rec.p0, p1: rec.p1, p2: rec.p2, p3: rec.p3, p4: rec.p4, p5: rec.p5))
        }
        return nil
    }

    /// Decodes all recognized events in this validated batch into ``NvEvent`` values.
    func decodeEvents() -> [NvEvent] {
        var events: [NvEvent] = []
        events.reserveCapacity(count)
        for i in 0 ..< count {
            if let ev = decodeEvent(at: i) {
                events.append(ev)
            }
        }
        return events
    }
}
