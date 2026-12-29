import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewHost

/// Structured camera event decoded from a Direct-FFI wire payload.
public enum DecodedCameraEvent: Equatable, Sendable {
    case deviceListChanged
    case sessionStateChanged(CameraSessionStateChangedEvent)
    case interrupted(CameraInterruptedEvent)
    case thermalStateChanged(CameraThermalStateChangedEvent)
    case recordingProgress(CameraRecordingProgressEvent)
    case error(CameraErrorEvent)
    case videoEffectsChanged(CameraVideoEffectsChangedEvent)

    public var kindLabel: String {
        switch self {
        case .deviceListChanged: return "deviceListChanged"
        case .sessionStateChanged: return "sessionStateChanged"
        case .interrupted: return "interrupted"
        case .thermalStateChanged: return "thermalStateChanged"
        case .recordingProgress: return "recordingProgress"
        case .error: return "error"
        case .videoEffectsChanged: return "videoEffectsChanged"
        }
    }

    public var summary: String {
        switch self {
        case .deviceListChanged:
            return "Camera device list updated"
        case let .sessionStateChanged(ev):
            return "Session #\(ev.sessionId) -> \(formatSessionState(ev.state))"
        case let .interrupted(ev):
            return "Session #\(ev.sessionId) interrupted (\(formatInterruptionReason(ev.reason)))"
        case let .thermalStateChanged(ev):
            return "Thermal state -> \(formatThermalState(ev.state))"
        case let .recordingProgress(ev):
            let kb = ev.bytesWritten / 1024
            return "Session #\(ev.sessionId) rec \(formatDurationMs(ev.durationMs)) (\(kb) KiB)"
        case let .error(ev):
            return "Session #\(ev.sessionId) error \(formatErrorCode(ev.code)): \(ev.message)"
        case let .videoEffectsChanged(ev):
            return "Session #\(ev.sessionId) effects (CS=\(ev.state.centerStageActive), Portrait=\(ev.state.portraitActive))"
        }
    }
}

/// Decodes a Direct-FFI camera push event payload using generated `WireReader` codecs.
public func decodeDirectCameraEvent(eventId: UInt32, payload: [UInt8]) throws -> DecodedCameraEvent {
    var reader = WireReader(payload)
    let decoded: DecodedCameraEvent
    switch eventId {
    case CameraDirectConstants.eventDeviceListChanged:
        _ = try CameraDeviceListChangedEvent.decodeWire(from: &reader)
        decoded = .deviceListChanged
    case CameraDirectConstants.eventSessionStateChanged:
        decoded = .sessionStateChanged(try CameraSessionStateChangedEvent.decodeWire(from: &reader))
    case CameraDirectConstants.eventInterrupted:
        decoded = .interrupted(try CameraInterruptedEvent.decodeWire(from: &reader))
    case CameraDirectConstants.eventThermalStateChanged:
        decoded = .thermalStateChanged(try CameraThermalStateChangedEvent.decodeWire(from: &reader))
    case CameraDirectConstants.eventRecordingProgress:
        decoded = .recordingProgress(try CameraRecordingProgressEvent.decodeWire(from: &reader))
    case CameraDirectConstants.eventError:
        decoded = .error(try CameraErrorEvent.decodeWire(from: &reader))
    case CameraDirectConstants.eventVideoEffectsChanged:
        decoded = .videoEffectsChanged(try CameraVideoEffectsChangedEvent.decodeWire(from: &reader))
    default:
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
    try reader.requireEnd()
    return decoded
}

/// One wire-decoded event entry shown in the showcase event log.
public struct CameraEventLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let surfaceId: UInt32
    public let event: DecodedCameraEvent

    public init(id: Int, surfaceId: UInt32, event: DecodedCameraEvent) {
        self.id = id
        self.surfaceId = surfaceId
        self.event = event
    }
}

/// Thread-safe event sink bridge forwarding `NvDirectEventSink` callbacks with explicit invalidation.
public final class CameraEventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (NvSurfaceToken, DecodedCameraEvent) -> Void)?
    private var invalidated = false

    public init() {}

    public func setHandler(_ handler: (@Sendable (NvSurfaceToken, DecodedCameraEvent) -> Void)?) {
        lock.lock()
        if !invalidated {
            self.handler = handler
        }
        lock.unlock()
    }

    @discardableResult
    public func invalidate() -> Bool {
        lock.lock()
        let first = !invalidated
        invalidated = true
        handler = nil
        lock.unlock()
        return first
    }

    public var isInvalidated: Bool {
        lock.lock()
        let state = invalidated
        lock.unlock()
        return state
    }

    func receive(target: NvSurfaceToken, eventId: UInt32, payload: [UInt8]) -> Int32 {
        lock.lock()
        if invalidated {
            lock.unlock()
            return ModStatus.ok.rawValue
        }
        let current = handler
        lock.unlock()

        guard let decoded = try? decodeDirectCameraEvent(eventId: eventId, payload: payload) else {
            return ModStatus.codec.rawValue
        }
        current?(target, decoded)
        return ModStatus.ok.rawValue
    }
}

let cameraDirectEventSinkTrampoline: NvDirectEventSinkFn = { ctx, target, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    guard serviceId == CameraDirectConstants.serviceId else { return ModStatus.ok.rawValue }
    if len < 0 || (len > 0 && ptr == nil) { return ModStatus.invalidArg.rawValue }
    let bytes: [UInt8] = len > 0 ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    let bridge = Unmanaged<CameraEventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    return bridge.receive(target: target, eventId: eventId, payload: bytes)
}

public func formatCameraStatus(_ code: Int32) -> String {
    switch code {
    case ModStatus.ok.rawValue: return "OK (0)"
    case ModStatus.invalidArg.rawValue: return "Invalid Argument (\(code))"
    case ModStatus.notFound.rawValue: return "Not Found (\(code))"
    case ModStatus.unsupported.rawValue: return "Unsupported (\(code))"
    case ModStatus.permissionDenied.rawValue: return "Permission Denied (\(code))"
    case ModStatus.ioError.rawValue: return "I/O Error (\(code))"
    case ModStatus.codec.rawValue: return "Codec Error (\(code))"
    case ModStatus.cancelled.rawValue: return "Cancelled (\(code))"
    case ModStatus.nullHandle.rawValue: return "Null Handle (\(code))"
    default: return "Status \(code)"
    }
}

public func formatCameraError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        return formatCameraStatus(code)
    }
    return error.localizedDescription
}

public func formatPermissionState(_ state: CameraPermissionState) -> String {
    switch state {
    case .notDetermined: return "Not Determined"
    case .granted: return "Granted"
    case .denied: return "Denied"
    case .restricted: return "Restricted"
    }
}

public func formatSessionState(_ state: CameraSessionState) -> String {
    switch state {
    case .idle: return "Idle"
    case .ready: return "Ready"
    case .active: return "Active"
    case .interrupted: return "Interrupted"
    case .closed: return "Closed"
    }
}

public func formatPosition(_ pos: CameraPosition) -> String {
    switch pos {
    case .back: return "Back"
    case .front: return "Front"
    case .external: return "External"
    case .unknown: return "Unknown"
    }
}

public func formatLensKind(_ lens: CameraLensKind) -> String {
    switch lens {
    case .wide: return "Wide"
    case .ultraWide: return "Ultra-Wide"
    case .telephoto: return "Telephoto"
    case .dual: return "Dual"
    case .dualWide: return "Dual-Wide"
    case .triple: return "Triple"
    case .trueDepth: return "TrueDepth"
    case .external: return "External"
    case .unknown: return "Unknown"
    }
}

public func formatResizeMode(_ mode: NvCameraTables.Values.CameraResizeMode) -> String {
    switch mode {
    case .cover: return "Cover"
    case .contain: return "Contain"
    case .fill: return "Fill"
    case .none_: return "None"
    case .scaleDown: return "Scale Down"
    }
}

public func formatMirrorMode(_ mode: NvCameraTables.Values.CameraMirrorMode) -> String {
    switch mode {
    case .auto: return "Auto"
    case .never: return "Never"
    case .always: return "Always"
    }
}

public func formatOrientationLock(_ lock: NvCameraTables.Values.CameraOrientationLock) -> String {
    switch lock {
    case .auto: return "Auto"
    case .portrait: return "Portrait"
    case .landscapeLeft: return "Landscape Left"
    case .landscapeRight: return "Landscape Right"
    case .portraitUpsideDown: return "Upside Down"
    }
}

public func formatTorchMode(_ mode: CameraTorchMode) -> String {
    switch mode {
    case .off: return "Off"
    case .on: return "On"
    case .auto: return "Auto"
    }
}

public func formatWhiteBalanceMode(_ mode: CameraWhiteBalanceMode) -> String {
    switch mode {
    case .auto: return "Auto"
    case .manual: return "Manual"
    case .locked: return "Locked"
    }
}

public func formatInterruptionReason(_ reason: CameraInterruptionReason) -> String {
    switch reason {
    case .backgrounded: return "Backgrounded"
    case .inUseByAnotherClient: return "In Use"
    case .audioDeviceInUse: return "Audio In Use"
    case .systemPressure: return "System Pressure"
    case .deviceDisconnected: return "Disconnected"
    case .unknown: return "Unknown"
    }
}

public func formatThermalState(_ state: CameraThermalState) -> String {
    switch state {
    case .nominal: return "Nominal"
    case .fair: return "Fair"
    case .serious: return "Serious"
    case .critical: return "Critical"
    }
}

public func formatErrorCode(_ code: UInt32) -> String {
    guard let known = CameraErrorCode(rawValue: code) else { return "#\(code)" }
    switch known {
    case .diskFull: return "DiskFull(\(code))"
    case .thermalShutdown: return "ThermalShutdown(\(code))"
    case .hardwareDisconnected: return "HardwareDisconnected(\(code))"
    case .unsupportedFormat: return "UnsupportedFormat(\(code))"
    case .manualControlUnsupported: return "ManualControlUnsupported(\(code))"
    }
}

public func formatDurationMs(_ ms: UInt64) -> String {
    let totalSec = ms / 1000
    let tenths = (ms % 1000) / 100
    return String(format: "%02llu:%02llu.%llu", totalSec / 60, totalSec % 60, tenths)
}
