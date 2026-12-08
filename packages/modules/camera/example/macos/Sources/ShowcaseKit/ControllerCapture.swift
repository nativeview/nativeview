import CNvAbi
import Foundation
import NativeViewCameraApple
import NativeViewHost

/// Optics, 3A, still capture, and video recording actions for `CameraShowcaseController`.
extension CameraShowcaseController {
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
        let reqId = beginPendingRequest()
        let outUrl = makeTempOutputURL(prefix: "snapshot", reqId: reqId, ext: "jpg")
        // quality = 0 defers to the generated policy default (NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY).
        let opts = SnapshotOptions(quality: 0, outputPath: outUrl.path, format: .jpeg)
        opsClient.takeSnapshot(surface: surface, requestId: reqId, sessionId: sessionId, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown else { return }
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
        let reqId = beginPendingRequest()
        let outUrl = makeTempOutputURL(prefix: "photo", reqId: reqId, ext: "jpg")
        let opts = PhotoCaptureOptions(
            flash: .auto,
            quality: 90,
            enableHdr: false,
            enableShutterSound: false,
            outputPath: outUrl.path,
            format: .jpeg,
            preserveExif: true
        )
        opsClient.takePhoto(surface: surface, requestId: reqId, sessionId: sessionId, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown else { return }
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
        guard !isShutDown, !isRecording, !isStartingRecording, !isStoppingRecording else { return }
        let reqId = beginPendingRequest()
        let outUrl = makeTempOutputURL(prefix: "clip", reqId: reqId, ext: "mp4")
        let opts = RecordingOptions(
            outputPath: outUrl.path,
            enableAudio: includeAudioPermission,
            maxDurationMs: 0,
            maxFileSizeBytes: 0,
            videoBitrateBps: 4_000_000
        )
        let sid = sessionId
        activeStartRecordingRequestId = reqId
        isStartingRecording = true
        lastOperation = "Starting recording..."
        opsClient.startRecording(surface: surface, requestId: reqId, sessionId: sid, opts: opts) {
            [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown,
                      self.sessionId == sid,
                      self.activeStartRecordingRequestId == reqId
                else { return }
                self.activeStartRecordingRequestId = 0
                self.isStartingRecording = false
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
        guard !isShutDown, !isStartingRecording, !isStoppingRecording else { return }
        let reqId = beginPendingRequest()
        let sid = sessionId
        activeStopRecordingRequestId = reqId
        isStoppingRecording = true
        lastOperation = "Stopping recording..."
        opsClient.stopRecording(surface: surface, requestId: reqId, sessionId: sid) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.endPendingRequest(reqId)
                guard !self.isShutDown,
                      self.sessionId == sid,
                      self.activeStopRecordingRequestId == reqId
                else { return }
                self.activeStopRecordingRequestId = 0
                self.isStoppingRecording = false
                self.isRecording = false
                self.isRecordingPaused = false
                switch result {
                case let .success(clip):
                    let kb = clip.bytesWritten / 1024
                    self.lastRecordingSummary =
                        "\(clip.width)x\(clip.height) \(formatDurationMs(clip.durationMs)) (\(kb) KiB) -> \(clip.filePath)"
                    self.lastError = nil
                    self.lastStatusCode = ModStatus.ok.rawValue
                    self.lastOperation = "Recording saved"
                case let .failure(err):
                    self.recordError(action: "Stop recording", error: err)
                }
            }
        }
    }
}
