import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebViewApple

/// Formats `DirectError` and Swift errors into readable status strings with exact status codes.
public func formatWebViewError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        switch code {
        case ModStatus.invalidArg.rawValue:
            return "InvalidArg (status \(code))"
        case ModStatus.unsupported.rawValue:
            return "Unsupported (status \(code))"
        case ModStatus.permissionDenied.rawValue:
            return "PermissionDenied (status \(code))"
        case ModStatus.notFound.rawValue:
            return "NotFound (status \(code))"
        case ModStatus.cancelled.rawValue:
            return "Cancelled (status \(code))"
        case ModStatus.internalError.rawValue:
            return "InternalError (status \(code))"
        case ModStatus.codec.rawValue:
            return "Codec (status \(code))"
        default:
            return "DirectError (status \(code))"
        }
    }
    return error.localizedDescription
}

/// Decoded wire-level push event emitted by `AppleWebViewHost` through `NvDirectEventSink`.
public enum DecodedWebViewPushEvent: Equatable, Sendable {
    case loadStart(WebViewLoadStartEvent)
    case loadEnd(WebViewLoadEndEvent)
    case error(WebViewErrorEvent)
    case message(WebViewMessageEvent)
}

/// Category badge for entries shown in the live showcase event log.
public enum LogEventKind: String, Sendable {
    case loadStart = "loadStart"
    case loadEnd = "loadEnd"
    case error = "error"
    case message = "message"
    case control = "control"
    case rejected = "rejected"
}

/// One wire-decoded push event or control-plane action recorded in the live showcase log.
public struct LogEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let kind: LogEventKind
    public let summary: String
    public let detail: String

    public init(id: Int, kind: LogEventKind, summary: String, detail: String) {
        self.id = id
        self.kind = kind
        self.summary = summary
        self.detail = detail
    }
}

/// Decodes a raw `NvDirectEventSink` wire payload emitted by `WebViewHostRegistration`
/// using the generated `decodeWire` codecs.
public func decodeWebViewWireEvent(eventId: UInt32, bytes: [UInt8]) -> DecodedWebViewPushEvent? {
    var reader = WireReader(bytes)
    do {
        switch eventId {
        case WebViewDirectConstants.event_loadStart:
            let ev = try WebViewLoadStartEvent.decodeWire(from: &reader)
            try reader.requireEnd()
            return .loadStart(ev)
        case WebViewDirectConstants.event_loadEnd:
            let ev = try WebViewLoadEndEvent.decodeWire(from: &reader)
            try reader.requireEnd()
            return .loadEnd(ev)
        case WebViewDirectConstants.event_error:
            let ev = try WebViewErrorEvent.decodeWire(from: &reader)
            try reader.requireEnd()
            return .error(ev)
        case WebViewDirectConstants.event_message:
            let ev = try WebViewMessageEvent.decodeWire(from: &reader)
            try reader.requireEnd()
            return .message(ev)
        default:
            return nil
        }
    } catch {
        return nil
    }
}

/// Thread-safe bridge forwarding `NvDirectEventSink` wire callbacks to the showcase controller.
final class EventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (DecodedWebViewPushEvent) -> Void)?

    func setHandler(_ handler: (@Sendable (DecodedWebViewPushEvent) -> Void)?) {
        lock.withLock { self.handler = handler }
    }

    func receive(serviceId: UInt32, eventId: UInt32, bytes: [UInt8]) -> Int32 {
        guard serviceId == WebViewDirectConstants.serviceId else {
            return ModStatus.ok.rawValue
        }
        guard let decoded = decodeWebViewWireEvent(eventId: eventId, bytes: bytes) else {
            return ModStatus.codec.rawValue
        }
        let current = lock.withLock { handler }
        current?(decoded)
        return ModStatus.ok.rawValue
    }
}

let webViewSinkTrampoline: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, _, payloadPtr, payloadLen in
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    let bytes: [UInt8]
    if let payloadPtr, payloadLen > 0 {
        bytes = Array(UnsafeBufferPointer(start: payloadPtr, count: payloadLen))
    } else {
        bytes = []
    }
    let bridge = Unmanaged<EventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    return bridge.receive(serviceId: serviceId, eventId: eventId, bytes: bytes)
}
