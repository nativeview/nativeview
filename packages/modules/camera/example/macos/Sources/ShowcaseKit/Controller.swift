import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewHost

/// Testable SwiftUI controller driving live `AppleCameraHost` (`NvModCameraHostOps`) and preview layout state.
@MainActor
public final class CameraShowcaseController: ObservableObject {
    public static let activeSurfaceId: UInt32 = 1
    private static let maxEventLogEntries = 80

    @Published public private(set) var capabilities: CameraCapabilities?
    @Published public private(set) var permissionState: CameraPermissionState = .notDetermined
    @Published public var includeAudioPermission: Bool = false
    @Published public private(set) var devices: [CameraDeviceInfo] = []
    @Published public private(set) var selectedDeviceIndex: Int = 0
    @Published public private(set) var formats: [CameraFormatInfo] = []

    @Published public private(set) var sessionId: UInt32 = 0
    @Published public private(set) var sessionState: CameraSessionState = .idle
    @Published public private(set) var isOpeningSession: Bool = false
    @Published public private(set) var isRecording: Bool = false
    @Published public private(set) var isRecordingPaused: Bool = false

    @Published public var fit: NvCameraTables.Values.CameraResizeMode = .cover
    @Published public var mirror: NvCameraTables.Values.CameraMirrorMode = .auto
    @Published public var orientationLock: NvCameraTables.Values.CameraOrientationLock = .auto

    @Published public private(set) var zoom: Float = 1.0
    @Published public private(set) var exposureBias: Float = 0.0
    @Published public private(set) var torchMode: CameraTorchMode = .off
    @Published public private(set) var whiteBalanceMode: CameraWhiteBalanceMode = .auto
    @Published public private(set) var wbTemperatureK: Float = 5600.0
    @Published public private(set) var lockAf: Bool = false
    @Published public private(set) var lockAe: Bool = false
    @Published public private(set) var lockAwb: Bool = false

    @Published public private(set) var lastCaptureSummary: String?
    @Published public private(set) var lastRecordingSummary: String?
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var lastStatusCode: Int32?
    @Published public private(set) var eventLog: [CameraEventLogEntry] = []
    @Published public private(set) var isShutDown: Bool = false

    public let host: AppleCameraHost
    public let opsClient: AppleCameraOpsClient
    public let surface: NvSurfaceToken
    private let sinkBridge = CameraEventSinkBridge()
    private var nextRequestId: UInt64 = 1
    private var nextEventId: Int = 1

    public init(host: AppleCameraHost = AppleCameraHost(), surfaceId: UInt32 = activeSurfaceId) {
        self.host = host
        self.opsClient = AppleCameraOpsClient(host: host)
        self.surface = NvSurfaceToken(surface_id: surfaceId, reload_gen: 1)

        sinkBridge.setHandler { [weak self] target, decoded in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.handleDecodedEvent(target: target, decoded: decoded)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.handleDecodedEvent(target: target, decoded: decoded)
                }
            }
        }
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(sinkBridge).toOpaque(),
            emit_fn: cameraDirectEventSinkTrampoline
        )
        host.setEventSink(sink)
        refreshHardware()
    }

    deinit {
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        sinkBridge.invalidate()
        opsClient.onSurfaceTeardown(surface: surface)
    }

    public var selectedDevice: CameraDeviceInfo? {
        guard !devices.isEmpty else { return nil }
        let idx = min(max(selectedDeviceIndex, 0), devices.count - 1)
        return devices[idx]
    }

    public var isSinkInvalidated: Bool {
        sinkBridge.isInvalidated
    }

    /// Refreshes live `capabilities()`, `checkPermission(includeAudio:)`, `listDevices()`, and `listFormats(deviceId:)`.
    public func refreshHardware() {
        guard !isShutDown else { return }
        do {
            let caps = try opsClient.capabilities(surface: surface)
            let perm = try opsClient.checkPermission(surface: surface, includeAudio: includeAudioPermission)
            let listed = try opsClient.listDevices(surface: surface)
            capabilities = caps
            permissionState = perm
            devices = listed
            if listed.isEmpty {
                selectedDeviceIndex = 0
                formats = []
            } else {
                selectedDeviceIndex = min(selectedDeviceIndex, listed.count - 1)
                let dev = listed[selectedDeviceIndex]
                formats = (try? opsClient.listFormats(surface: surface, deviceId: dev.id)) ?? []
            }
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "Refreshed hardware (\(listed.count) device(s), \(formats.count) format(s))"
        } catch {
            recordError(action: "Refresh hardware", error: error)
        }
    }

    /// Requests OS camera (and optional microphone) permission asynchronously.
    public func requestPermission() {
        guard !isShutDown else { return }
        let reqId = allocateRequestId()
        lastOperation = "Requesting camera permission..."
        opsClient.requestPermission(surface: surface, requestId: reqId, includeAudio: includeAudioPermission) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, !self.isShutDown else { return }
                switch result {
                case let .success(state):
                    self.permissionState = state
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Permission: \(formatPermissionState(state))"
                    if state == .granted {
                        self.refreshHardware()
                    }
                case let .failure(err):
                    self.recordError(action: "Request permission", error: err)
                }
            }
        }
    }

    /// Opens and activates a live capture session for the selected camera device.
    public func startSession() {
        guard !isShutDown else { return }
        guard !isOpeningSession else { return }
        if sessionId != 0 {
            do {
                try opsClient.setActive(surface: surface, sessionId: sessionId, active: true)
                sessionState = .active
                lastError = nil
                lastStatusCode = ModStatus.ok.rawValue
                lastOperation = "Activated session #\(sessionId)"
            } catch {
                recordError(action: "Activate session", error: error)
            }
            return
        }

        guard let device = selectedDevice else {
            lastStatusCode = ModStatus.notFound.rawValue
            lastError = "No camera hardware available on this host."
            lastOperation = "Start session skipped (no camera)"
            return
        }

        if permissionState == .denied || permissionState == .restricted {
            lastStatusCode = ModStatus.permissionDenied.rawValue
            lastError = "Camera permission is \(formatPermissionState(permissionState)); grant access in System Settings."
            lastOperation = "Start session blocked (permission)"
            return
        }

        let config = makeSessionConfig(for: device)
        let reqId = allocateRequestId()
        isOpeningSession = true
        lastOperation = "Opening session on \(device.name)..."
        opsClient.openSession(surface: surface, requestId: reqId, config: config) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.isOpeningSession = false
                if self.isShutDown {
                    if case let .success(sid) = result {
                        try? self.opsClient.closeSession(surface: self.surface, sessionId: sid)
                    }
                    return
                }
                switch result {
                case let .success(sid):
                    self.sessionId = sid
                    self.sessionState = .active
                    self.zoom = max(device.neutralZoom, 1.0)
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Started session #\(sid) on \(device.name)"
                case let .failure(err):
                    self.recordError(action: "Open session", error: err)
                }
            }
        }
    }

    /// Stops and closes the active capture session cleanly.
    public func stopSession() {
        guard !isShutDown else { return }
        guard sessionId != 0 else {
            lastStatusCode = ModStatus.notFound.rawValue
            lastError = "No active camera session to stop."
            lastOperation = "Stop session requires active session"
            return
        }
        let closing = sessionId
        do {
            try opsClient.closeSession(surface: surface, sessionId: closing)
            sessionId = 0
            sessionState = .idle
            isRecording = false
            isRecordingPaused = false
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "Closed session #\(closing)"
        } catch {
            recordError(action: "Close session", error: error)
        }
    }

    /// Cycles to the next discovered camera device and reconfigures an active session if running.
    public func switchDevice() {
        guard !isShutDown else { return }
        guard !devices.isEmpty else {
            lastStatusCode = ModStatus.notFound.rawValue
            lastError = "No camera devices discovered."
            lastOperation = "Switch device unavailable"
            return
        }
        selectedDeviceIndex = (selectedDeviceIndex + 1) % devices.count
        guard let device = selectedDevice else { return }
        formats = (try? opsClient.listFormats(surface: surface, deviceId: device.id)) ?? []
        lastOperation = "Selected \(device.name) (\(formats.count) format(s))"
        lastError = nil
        lastStatusCode = ModStatus.ok.rawValue

        if sessionId != 0 {
            let sid = sessionId
            let reqId = allocateRequestId()
            let config = makeSessionConfig(for: device)
            opsClient.configureSession(surface: surface, requestId: reqId, sessionId: sid, config: config) {
                [weak self] result in
                Task { @MainActor [weak self] in
                    guard let self, !self.isShutDown else { return }
                    switch result {
                    case .success:
                        self.lastError = nil
                        self.lastStatusCode = ModStatus.ok.rawValue
                        self.lastOperation = "Switched session #\(sid) to \(device.name)"
                    case let .failure(err):
                        self.recordError(action: "Switch device", error: err)
                    }
                }
            }
        }
    }

    public func setFit(_ next: NvCameraTables.Values.CameraResizeMode) {
        fit = next
        lastOperation = "Preview fit: \(formatResizeMode(next))"
    }

    public func setMirror(_ next: NvCameraTables.Values.CameraMirrorMode) {
        mirror = next
        lastOperation = "Preview mirror: \(formatMirrorMode(next))"
    }

    public func setOrientationLock(_ next: NvCameraTables.Values.CameraOrientationLock) {
        orientationLock = next
        lastOperation = "Orientation lock: \(formatOrientationLock(next))"
    }

    public func setZoom(_ target: Float) {
        guard !isShutDown else { return }
        do {
            try opsClient.setZoom(surface: surface, sessionId: sessionId, zoom: target)
            zoom = target
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = String(format: "Zoom set to %.1fx", target)
        } catch {
            recordError(action: "Set zoom", error: error)
        }
    }

    public func rampZoom(to target: Float, rate: Float = 1.5) {
        guard !isShutDown else { return }
        do {
            try opsClient.rampZoom(surface: surface, sessionId: sessionId, zoom: target, rate: rate)
            zoom = target
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = String(format: "Ramping zoom to %.1fx", target)
        } catch {
            recordError(action: "Ramp zoom", error: error)
        }
    }

    public func cancelZoomRamp() {
        guard !isShutDown else { return }
        do {
            try opsClient.cancelZoomRamp(surface: surface, sessionId: sessionId)
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "Cancelled zoom ramp"
        } catch {
            recordError(action: "Cancel zoom ramp", error: error)
        }
    }

    public func setExposureBias(_ ev: Float) {
        guard !isShutDown else { return }
        do {
            try opsClient.setExposureBias(surface: surface, sessionId: sessionId, ev: ev)
            exposureBias = ev
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = String(format: "EV bias set to %+.1f", ev)
        } catch {
            recordError(action: "Set EV bias", error: error)
        }
    }

    public func setTorch(_ mode: CameraTorchMode) {
        guard !isShutDown else { return }
        do {
            try opsClient.setTorch(surface: surface, sessionId: sessionId, mode: mode)
            torchMode = mode
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "Torch: \(formatTorchMode(mode))"
        } catch {
            recordError(action: "Set torch", error: error)
        }
    }

    public func setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float = 5600.0, tint: Float = 0.0) {
        guard !isShutDown else { return }
        do {
            try opsClient.setWhiteBalance(
                surface: surface,
                sessionId: sessionId,
                mode: mode,
                temperatureK: temperatureK,
                tint: tint
            )
            whiteBalanceMode = mode
            wbTemperatureK = temperatureK
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "WB: \(formatWhiteBalanceMode(mode)) (\(Int(temperatureK))K)"
        } catch {
            recordError(action: "Set white balance", error: error)
        }
    }

    public func set3aLock(af: Bool, ae: Bool, awb: Bool) {
        guard !isShutDown else { return }
        do {
            try opsClient.set3aLock(surface: surface, sessionId: sessionId, lockAf: af, lockAe: ae, lockAwb: awb)
            lockAf = af
            lockAe = ae
            lockAwb = awb
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "3A Lock AF=\(af ? "on" : "off") AE=\(ae ? "on" : "off") AWB=\(awb ? "on" : "off")"
        } catch {
            recordError(action: "Set 3A lock", error: error)
        }
    }

    public func focusCenter() {
        guard !isShutDown else { return }
        do {
            try opsClient.focusPoint(surface: surface, sessionId: sessionId, x: 0.5, y: 0.5)
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            lastOperation = "Focused center (0.5, 0.5)"
        } catch {
            recordError(action: "Focus center", error: error)
        }
    }

    public func takeSnapshot() {
        guard !isShutDown else { return }
        let outUrl = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-camera-snapshot-\(Int(Date().timeIntervalSince1970)).jpg")
        let opts = SnapshotOptions(quality: 85, outputPath: outUrl.path, format: .jpeg)
        let reqId = allocateRequestId()
        opsClient.takeSnapshot(surface: surface, requestId: reqId, sessionId: sessionId, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, !self.isShutDown else { return }
                switch result {
                case let .success(photo):
                    self.lastCaptureSummary = "Snapshot \(photo.width)x\(photo.height) -> \(photo.filePath)"
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Captured snapshot"
                case let .failure(err):
                    self.recordError(action: "Take snapshot", error: err)
                }
            }
        }
    }

    public func takePhoto() {
        guard !isShutDown else { return }
        let outUrl = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-camera-photo-\(Int(Date().timeIntervalSince1970)).jpg")
        let opts = PhotoCaptureOptions(
            flash: .auto,
            quality: 90,
            enableHdr: false,
            enableShutterSound: false,
            outputPath: outUrl.path,
            format: .jpeg,
            preserveExif: true
        )
        let reqId = allocateRequestId()
        opsClient.takePhoto(surface: surface, requestId: reqId, sessionId: sessionId, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, !self.isShutDown else { return }
                switch result {
                case let .success(photo):
                    self.lastCaptureSummary = "Photo \(photo.width)x\(photo.height) -> \(photo.filePath)"
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Captured still photo"
                case let .failure(err):
                    self.recordError(action: "Take photo", error: err)
                }
            }
        }
    }

    public func startRecording() {
        guard !isShutDown else { return }
        let outUrl = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-camera-clip-\(Int(Date().timeIntervalSince1970)).mp4")
        let opts = RecordingOptions(
            outputPath: outUrl.path,
            enableAudio: includeAudioPermission,
            maxDurationMs: 0,
            maxFileSizeBytes: 0,
            videoBitrateBps: 4_000_000
        )
        let reqId = allocateRequestId()
        opsClient.startRecording(surface: surface, requestId: reqId, sessionId: sessionId, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, !self.isShutDown else { return }
                switch result {
                case .success:
                    self.isRecording = true
                    self.isRecordingPaused = false
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Recording started"
                case let .failure(err):
                    self.recordError(action: "Start recording", error: err)
                }
            }
        }
    }

    public func togglePauseRecording() {
        guard !isShutDown else { return }
        do {
            if isRecordingPaused {
                try opsClient.resumeRecording(surface: surface, sessionId: sessionId)
                isRecordingPaused = false
                lastOperation = "Recording resumed"
            } else {
                try opsClient.pauseRecording(surface: surface, sessionId: sessionId)
                isRecordingPaused = true
                lastOperation = "Recording paused"
            }
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
        } catch {
            recordError(action: isRecordingPaused ? "Resume recording" : "Pause recording", error: error)
        }
    }

    public func stopRecording() {
        guard !isShutDown else { return }
        let reqId = allocateRequestId()
        opsClient.stopRecording(surface: surface, requestId: reqId, sessionId: sessionId) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self, !self.isShutDown else { return }
                self.isRecording = false
                self.isRecordingPaused = false
                switch result {
                case let .success(clip):
                    let kb = clip.bytesWritten / 1024
                    self.lastRecordingSummary = "\(clip.width)x\(clip.height) \(formatDurationMs(clip.durationMs)) (\(kb) KiB) -> \(clip.filePath)"
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Recording saved"
                case let .failure(err):
                    self.recordError(action: "Stop recording", error: err)
                }
            }
        }
    }

    public func clearEventLog() {
        eventLog.removeAll()
        lastOperation = "Cleared event log"
    }

    /// Deterministically detaches the event sink, invalidates the bridge, and tears down the surface.
    public func shutdown() {
        guard !isShutDown else { return }
        isShutDown = true
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        sinkBridge.invalidate()
        if sessionId != 0 {
            try? opsClient.closeSession(surface: surface, sessionId: sessionId)
            sessionId = 0
        }
        opsClient.onSurfaceTeardown(surface: surface)
        sessionState = .closed
        isRecording = false
        isRecordingPaused = false
        isOpeningSession = false
        lastOperation = "Shut down cleanly"
    }

    private func makeSessionConfig(for device: CameraDeviceInfo) -> CameraSessionConfig {
        CameraSessionConfig(
            deviceId: device.id,
            position: device.position,
            lensKind: device.lensKind,
            formatId: nil,
            constraints: [],
            enablePhoto: true,
            enableVideo: true,
            enableAudio: includeAudioPermission,
            enableFrameProcessor: false,
            targetFps: 30.0,
            zoom: max(device.neutralZoom, 1.0),
            torch: .off,
            stabilization: .auto,
            active: true,
            enableHdr: false,
            enableMultiCam: false,
            photoQualityPrioritization: .balanced,
            maxPhotoDimensions: nil
        )
    }

    private func allocateRequestId() -> UInt64 {
        let id = nextRequestId
        nextRequestId &+= 1
        if nextRequestId == 0 { nextRequestId = 1 }
        return id
    }

    private func recordError(action: String, error: Error) {
        if case let DirectError.status(code) = error {
            lastStatusCode = code
        } else {
            lastStatusCode = ModStatus.internalError.rawValue
        }
        lastError = "\(action): \(formatCameraError(error))"
        lastOperation = "\(action) failed"
    }

    private func handleDecodedEvent(target: NvSurfaceToken, decoded: DecodedCameraEvent) {
        guard !isShutDown else { return }
        let entry = CameraEventLogEntry(id: nextEventId, surfaceId: target.surface_id, event: decoded)
        nextEventId += 1
        eventLog.insert(entry, at: 0)
        if eventLog.count > Self.maxEventLogEntries {
            eventLog.removeLast(eventLog.count - Self.maxEventLogEntries)
        }

        switch decoded {
        case .deviceListChanged:
            refreshHardware()
        case let .sessionStateChanged(ev) where ev.sessionId == sessionId:
            sessionState = ev.state
            if ev.state == .closed {
                sessionId = 0
                isRecording = false
                isRecordingPaused = false
            }
        case let .error(ev) where ev.sessionId == sessionId || ev.sessionId == 0:
            lastError = "Event \(formatErrorCode(ev.code)): \(ev.message)"
        default:
            break
        }
    }
}
