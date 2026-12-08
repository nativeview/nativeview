import CNvAbi
import Foundation
import NativeViewHost
import NativeViewVideoApple

/// Structured video event decoded from a Direct-FFI wire payload.
public enum DecodedVideoEvent: Equatable, Sendable {
    case ready(VideoReadyEvent)
    case stateChanged(VideoStateChangedEvent)
    case progress(VideoProgressEvent)
    case ended(VideoEndedEvent)
    case error(VideoErrorEvent)

    public var kindLabel: String {
        switch self {
        case .ready: return "ready"
        case .stateChanged: return "stateChanged"
        case .progress: return "progress"
        case .ended: return "ended"
        case .error: return "error"
        }
    }

    public var summary: String {
        switch self {
        case let .ready(ev):
            return "session #\(ev.sessionId) ready (\(formatDurationMs(ev.durationMs)), \(ev.width)x\(ev.height))"
        case let .stateChanged(ev):
            return "session #\(ev.sessionId) -> \(formatPlaybackState(ev.state))"
        case let .progress(ev):
            return "session #\(ev.sessionId) pos=\(formatDurationMs(ev.positionMs)) / \(formatDurationMs(ev.durationMs)) (buf \(formatDurationMs(ev.bufferedMs)))"
        case let .ended(ev):
            return "session #\(ev.sessionId) ended"
        case let .error(ev):
            return "session #\(ev.sessionId) error(\(ev.code)): \(ev.message)"
        }
    }
}

/// Decodes a Direct-FFI video push event payload using the generated `WireReader` codecs.
public func decodeDirectVideoEvent(eventId: UInt32, payload: [UInt8]) throws -> DecodedVideoEvent {
    var reader = WireReader(payload)
    let decoded: DecodedVideoEvent
    switch eventId {
    case VideoDirectConstants.event_ready:
        decoded = .ready(try VideoReadyEvent.decodeWire(from: &reader))
    case VideoDirectConstants.event_stateChanged:
        decoded = .stateChanged(try VideoStateChangedEvent.decodeWire(from: &reader))
    case VideoDirectConstants.event_progress:
        decoded = .progress(try VideoProgressEvent.decodeWire(from: &reader))
    case VideoDirectConstants.event_ended:
        decoded = .ended(try VideoEndedEvent.decodeWire(from: &reader))
    case VideoDirectConstants.event_error:
        decoded = .error(try VideoErrorEvent.decodeWire(from: &reader))
    default:
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
    try reader.requireEnd()
    return decoded
}

/// One wire-decoded event entry shown in the showcase event log.
public struct VideoEventLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let event: DecodedVideoEvent
}

/// Thread-safe bridge forwarding `NvDirectEventSink` callbacks into `VideoShowcaseController`.
final class VideoEventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (NvSurfaceToken, DecodedVideoEvent) -> Void)?

    func setHandler(_ handler: (@Sendable (NvSurfaceToken, DecodedVideoEvent) -> Void)?) {
        lock.withLock { self.handler = handler }
    }

    func receive(target: NvSurfaceToken, eventId: UInt32, payload: [UInt8]) -> Int32 {
        guard let decoded = try? decodeDirectVideoEvent(eventId: eventId, payload: payload) else {
            return ModStatus.codec.rawValue
        }
        let current = lock.withLock { handler }
        current?(target, decoded)
        return ModStatus.ok.rawValue
    }
}

let videoDirectEventSinkTrampoline: NvDirectEventSinkFn = { ctx, target, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    guard serviceId == VideoDirectConstants.serviceId else { return ModStatus.ok.rawValue }
    if len < 0 || (len > 0 && ptr == nil) { return ModStatus.invalidArg.rawValue }
    let bytes: [UInt8] = len > 0 ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    let bridge = Unmanaged<VideoEventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    return bridge.receive(target: target, eventId: eventId, payload: bytes)
}

/// Formats `DirectError` and Swift errors into structured user-facing status feedback.
public func formatVideoError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        switch code {
        case ModStatus.invalidArg.rawValue:
            return "Invalid Argument (status \(code))"
        case ModStatus.notFound.rawValue:
            return "Not Found (status \(code))"
        case ModStatus.unsupported.rawValue:
            return "Unsupported (status \(code))"
        case ModStatus.permissionDenied.rawValue:
            return "Permission Denied (status \(code))"
        case ModStatus.ioError.rawValue:
            return "I/O Error (status \(code))"
        case ModStatus.codec.rawValue:
            return "Codec Error (status \(code))"
        case ModStatus.cancelled.rawValue:
            return "Cancelled (status \(code))"
        default:
            return "Direct Error (status \(code))"
        }
    }
    return error.localizedDescription
}

/// Formats `VideoPlaybackState` for display.
public func formatPlaybackState(_ state: VideoPlaybackState) -> String {
    switch state {
    case .idle: return "Idle"
    case .loading: return "Loading"
    case .ready: return "Ready"
    case .playing: return "Playing"
    case .paused: return "Paused"
    case .buffering: return "Buffering"
    case .ended: return "Ended"
    case .failed: return "Failed"
    }
}

/// Formats milliseconds into `mm:ss.d` for the transport readout.
public func formatDurationMs(_ ms: UInt64) -> String {
    let totalSeconds = ms / 1000
    let tenths = (ms % 1000) / 100
    let minutes = totalSeconds / 60
    let seconds = totalSeconds % 60
    return String(format: "%02llu:%02llu.%llu", minutes, seconds, tenths)
}
