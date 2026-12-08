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
    @Published public internal(set) var devices: [CameraDeviceInfo] = []
    @Published public internal(set) var selectedDeviceIndex: Int = 0
    @Published public private(set) var formats: [CameraFormatInfo] = []

    @Published public internal(set) var sessionId: UInt32 = 0
    @Published public private(set) var sessionState: CameraSessionState = .idle
    @Published public internal(set) var isOpeningSession: Bool = false
    @Published public private(set) var isSwitchingDevice: Bool = false
    @Published public internal(set) var isStartingRecording: Bool = false
    @Published public internal(set) var isStoppingRecording: Bool = false
    @Published public internal(set) var isRecording: Bool = false
    @Published public internal(set) var isRecordingPaused: Bool = false

    @Published public var fit: NvCameraTables.Values.CameraResizeMode = .cover
    @Published public var mirror: NvCameraTables.Values.CameraMirrorMode = .auto
    @Published public var orientationLock: NvCameraTables.Values.CameraOrientationLock = .auto

    @Published public internal(set) var zoom: Float = 1.0
    @Published public internal(set) var exposureBias: Float = 0.0
    @Published public internal(set) var torchMode: CameraTorchMode = .off
    @Published public internal(set) var whiteBalanceMode: CameraWhiteBalanceMode = .auto
    @Published public internal(set) var wbTemperatureK: Float = 5600.0
    @Published public internal(set) var lockAf: Bool = false
    @Published public internal(set) var lockAe: Bool = false
    @Published public internal(set) var lockAwb: Bool = false

    @Published public internal(set) var lastCaptureSummary: String?
    @Published public internal(set) var lastRecordingSummary: String?
    @Published public internal(set) var lastOperation: String = "Ready"
    @Published public internal(set) var lastError: String?
    @Published public internal(set) var lastStatusCode: Int32?
    @Published public private(set) var eventLog: [CameraEventLogEntry] = []
    @Published public private(set) var isShutDown: Bool = false

    public let host: AppleCameraHost
    public let opsClient: AppleCameraOpsClient
    public let surface: NvSurfaceToken
    private let sinkBridge = CameraEventSinkBridge()
    private var nextRequestId: UInt64 = 1
    private var nextEventId: Int = 1
    internal var pendingRequestIds: Set<UInt64> = []
    private var activeSwitchRequestId: UInt64 = 0
    internal var activeStartRecordingRequestId: UInt64 = 0
    internal var activeStopRecordingRequestId: UInt64 = 0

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
        if sinkBridge.invalidate() {
            host.clearEventSink(ifContextMatches: UnsafeRawPointer(Unmanaged.passUnretained(sinkBridge).toOpaque()))
            opsClient.onSurfaceTeardown(surface: surface)
        }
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
        let reqId = beginPendingRequest()
        lastOperation = "Requesting camera permission..."
        opsClient.requestPermission(surface: surface, requestId: reqId, includeAudio: includeAudioPermission) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown else { return }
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

        // Re-query OS permission live in case the user changed System Settings after launch.
        if let freshPerm = try? opsClient.checkPermission(surface: surface, includeAudio: includeAudioPermission) {
            permissionState = freshPerm
        }
        if permissionState == .denied || permissionState == .restricted {
            lastStatusCode = ModStatus.permissionDenied.rawValue
            lastError = "Camera permission is \(formatPermissionState(permissionState)); grant access in System Settings."
            lastOperation = "Start session blocked (permission)"
            return
        }

        let config = makeSessionConfig(for: device)
        let reqId = beginPendingRequest()
        isOpeningSession = true
        lastOperation = "Opening session on \(device.name)..."
        opsClient.openSession(surface: surface, requestId: reqId, config: config) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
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
            isStartingRecording = false
            isStoppingRecording = false
            isRecording = false
            isRecordingPaused = false
            activeSwitchRequestId = 0
            isSwitchingDevice = false
            activeStartRecordingRequestId = 0
            activeStopRecordingRequestId = 0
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
        guard !isOpeningSession else { return }
        guard activeSwitchRequestId == 0 else { return }
        guard !devices.isEmpty else {
            lastStatusCode = ModStatus.notFound.rawValue
            lastError = "No camera devices discovered."
            lastOperation = "Switch device unavailable"
            return
        }
        let nextIndex = (selectedDeviceIndex + 1) % devices.count
        let nextDevice = devices[nextIndex]

        if sessionId == 0 {
            selectedDeviceIndex = nextIndex
            formats = (try? opsClient.listFormats(surface: surface, deviceId: nextDevice.id)) ?? []
            zoom = max(nextDevice.neutralZoom, 1.0)
            lastOperation = "Selected \(nextDevice.name) (\(formats.count) format(s))"
            lastError = nil
            lastStatusCode = ModStatus.ok.rawValue
            return
        }

        let sid = sessionId
        let reqId = beginPendingRequest()
        activeSwitchRequestId = reqId
        isSwitchingDevice = true
        let config = makeSessionConfig(for: nextDevice)
        lastOperation = "Switching session #\(sid) to \(nextDevice.name)..."
        opsClient.configureSession(surface: surface, requestId: reqId, sessionId: sid, config: config) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown, self.sessionId == sid, self.activeSwitchRequestId == reqId else { return }
                self.activeSwitchRequestId = 0
                self.isSwitchingDevice = false
                switch result {
                case .success:
                    if let updatedIdx = self.devices.firstIndex(where: { $0.id == nextDevice.id }) {
                        self.selectedDeviceIndex = updatedIdx
                    } else if nextIndex < self.devices.count {
                        self.selectedDeviceIndex = nextIndex
                    }
                    self.formats = (try? self.opsClient.listFormats(surface: self.surface, deviceId: nextDevice.id)) ?? []
                    self.zoom = max(nextDevice.neutralZoom, 1.0)
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Switched session #\(sid) to \(nextDevice.name)"
                case let .failure(err):
                    self.recordError(action: "Switch device", error: err)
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

    public func clearEventLog() {
        eventLog.removeAll()
        lastOperation = "Cleared event log"
    }

    /// Deterministically invalidates the bridge, drains the event sink, cancels in-flight requests, and tears down.
    public func shutdown() {
        guard !isShutDown else { return }
        isShutDown = true
        if sinkBridge.invalidate() {
            host.clearEventSink(ifContextMatches: UnsafeRawPointer(Unmanaged.passUnretained(sinkBridge).toOpaque()))
        }
        let toCancel = pendingRequestIds
        pendingRequestIds.removeAll()
        activeSwitchRequestId = 0
        isSwitchingDevice = false
        activeStartRecordingRequestId = 0
        activeStopRecordingRequestId = 0
        for reqId in toCancel {
            opsClient.cancel(surface: surface, requestId: reqId)
        }
        if sessionId != 0 {
            try? opsClient.closeSession(surface: surface, sessionId: sessionId)
            sessionId = 0
        }
        opsClient.onSurfaceTeardown(surface: surface)
        sessionState = .closed
        isStartingRecording = false
        isStoppingRecording = false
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

    internal func beginPendingRequest() -> UInt64 {
        let id = nextRequestId
        nextRequestId &+= 1
        if nextRequestId == 0 { nextRequestId = 1 }
        pendingRequestIds.insert(id)
        return id
    }

    internal func endPendingRequest(_ reqId: UInt64) {
        pendingRequestIds.remove(reqId)
    }

    internal func makeTempOutputURL(prefix: String, reqId: UInt64, ext: String) -> URL {
        FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-camera-\(prefix)-\(reqId)-\(UUID().uuidString).\(ext)")
    }

    internal func recordError(action: String, error: Error) {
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
                isStartingRecording = false
                isStoppingRecording = false
                isRecording = false
                isRecordingPaused = false
                activeSwitchRequestId = 0
                isSwitchingDevice = false
                activeStartRecordingRequestId = 0
                activeStopRecordingRequestId = 0
            }
        case let .error(ev) where ev.sessionId == sessionId || ev.sessionId == 0:
            lastError = "Event \(formatErrorCode(ev.code)): \(ev.message)"
        default:
            break
        }
    }
}
