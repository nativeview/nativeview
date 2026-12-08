import NativeViewCameraApple
import SwiftUI

/// Main macOS SwiftUI view for the standalone Camera showcase.
public struct CameraShowcaseView: View {
    @ObservedObject var controller: CameraShowcaseController

    public init(controller: CameraShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        HSplitView {
            previewColumn
                .frame(minWidth: 440, idealWidth: 540, maxWidth: .infinity, maxHeight: .infinity)
            controlsColumn
                .frame(minWidth: 380, idealWidth: 440, maxWidth: 520, maxHeight: .infinity)
        }
        .padding(14)
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var previewColumn: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("NativeView Camera Showcase")
                    .font(.title2.bold())
                Spacer()
                statusBadge
            }

            ZStack(alignment: .topLeading) {
                CameraPreviewSurface(
                    host: controller.host,
                    sessionId: controller.sessionId,
                    fit: controller.fit,
                    mirror: controller.mirror,
                    orientationLock: controller.orientationLock
                )
                .frame(minHeight: 320, maxHeight: .infinity)
                .overlay(
                    RoundedRectangle(cornerRadius: 10)
                        .strokeBorder(Color.secondary.opacity(0.35), lineWidth: 1)
                )

                if controller.sessionId == 0 {
                    VStack(spacing: 8) {
                        Text(controller.devices.isEmpty ? "No Camera Hardware Detected" : "Preview Idle")
                            .font(.headline)
                            .foregroundStyle(.white)
                        Text(
                            controller.devices.isEmpty
                                ? "Hardware discovery and error paths remain active on headless hosts."
                                : "Click Start Session to attach AVCaptureVideoPreviewLayer."
                        )
                        .font(.caption)
                        .foregroundStyle(.white.opacity(0.75))
                        .multilineTextAlignment(.center)
                    }
                    .padding(20)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }

                hudOverlay
                    .padding(10)
            }

            if let err = controller.lastError {
                Text(err)
                    .font(.caption.monospaced())
                    .foregroundStyle(.red)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.10), in: RoundedRectangle(cornerRadius: 6))
            }

            eventLogSection
        }
    }

    private var statusBadge: some View {
        let label: String
        let color: Color
        if controller.isRecording {
            label = controller.isRecordingPaused ? "PAUSED" : "REC"
            color = controller.isRecordingPaused ? .orange : .red
        } else if controller.sessionId != 0 {
            label = "LIVE #\(controller.sessionId)"
            color = .green
        } else {
            label = formatSessionState(controller.sessionState).uppercased()
            color = .secondary
        }
        return Text(label)
            .font(.caption.bold().monospaced())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(color.opacity(0.2), in: Capsule())
            .foregroundStyle(color)
    }

    private var hudOverlay: some View {
        HStack(spacing: 8) {
            Text(controller.selectedDevice?.name ?? "No Device")
                .font(.caption.bold())
            Text(String(format: "%.1fx", controller.zoom))
                .font(.caption.monospacedDigit())
            Text("Fit: \(formatResizeMode(controller.fit))")
                .font(.caption)
            Text("Mirror: \(formatMirrorMode(controller.mirror))")
                .font(.caption)
        }
        .foregroundStyle(.white)
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .background(Color.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 6))
    }

    private var controlsColumn: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                hardwareCard
                sessionCard
                previewCard
                opticsCard
                captureCard
            }
            .padding(.trailing, 4)
        }
    }

    private var hardwareCard: some View {
        GroupBox("Hardware & Permissions") {
            VStack(alignment: .leading, spacing: 6) {
                if let caps = controller.capabilities {
                    Text(
                        "hasCamera=\(caps.hasCamera) photo=\(caps.supportsPhoto) video=\(caps.supportsVideoRecording) "
                            + "torch=\(caps.supportsTorch) hdr=\(caps.supportsHdr) raw=\(caps.supportsRaw) "
                            + "maxSessions=\(caps.maxConcurrentSessions)"
                    )
                    .font(.caption.monospaced())
                }
                Text("Permission: \(formatPermissionState(controller.permissionState))")
                    .font(.caption.monospaced())
                Text("Devices: \(controller.devices.count)  Formats: \(controller.formats.count)")
                    .font(.caption.monospaced())
                if let dev = controller.selectedDevice {
                    Text(
                        "Selected: \(dev.name) [\(formatPosition(dev.position)) / \(formatLensKind(dev.lensKind))] "
                            + "zoom \(String(format: "%.1f..%.1fx", dev.minZoom, dev.maxZoom))"
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
                Toggle("Include Audio Permission", isOn: $controller.includeAudioPermission)
                    .font(.caption)
                HStack {
                    Button("Refresh Hardware") { controller.refreshHardware() }
                    Button("Request Permission") { controller.requestPermission() }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private var sessionCard: some View {
        GroupBox("Session & Device") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Button("Start Session") { controller.startSession() }
                        .disabled(controller.isOpeningSession)
                    Button("Stop Session") { controller.stopSession() }
                    Button("Switch Device") { controller.switchDevice() }
                        .disabled(controller.isOpeningSession || controller.isSwitchingDevice)
                }
                Text("Last Op: \(controller.lastOperation)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private var previewCard: some View {
        GroupBox("Preview Presentation (NvCameraTables)") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Fit").font(.caption).frame(width: 72, alignment: .leading)
                    ForEach(NvCameraTables.Values.CameraResizeMode.allCases, id: \.self) { mode in
                        Button(formatResizeMode(mode)) { controller.setFit(mode) }
                    }
                }
                HStack {
                    Text("Mirror").font(.caption).frame(width: 72, alignment: .leading)
                    ForEach(NvCameraTables.Values.CameraMirrorMode.allCases, id: \.self) { mode in
                        Button(formatMirrorMode(mode)) { controller.setMirror(mode) }
                    }
                }
                HStack {
                    Text("Orientation").font(.caption).frame(width: 72, alignment: .leading)
                    Menu(formatOrientationLock(controller.orientationLock)) {
                        ForEach(NvCameraTables.Values.CameraOrientationLock.allCases, id: \.self) { lock in
                            Button(formatOrientationLock(lock)) { controller.setOrientationLock(lock) }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private var opticsCard: some View {
        GroupBox("Optics & 3A Controls") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Zoom").font(.caption).frame(width: 56, alignment: .leading)
                    Button("1.0x") { controller.setZoom(1.0) }
                    Button("2.0x") { controller.setZoom(2.0) }
                    Button("Ramp 3x") { controller.rampZoom(to: 3.0, rate: 1.5) }
                    Button("Cancel") { controller.cancelZoomRamp() }
                }
                HStack {
                    Text("EV Bias").font(.caption).frame(width: 56, alignment: .leading)
                    Button("-1.0") { controller.setExposureBias(-1.0) }
                    Button("0.0") { controller.setExposureBias(0.0) }
                    Button("+1.0") { controller.setExposureBias(1.0) }
                    Button("Focus Center") { controller.focusCenter() }
                }
                HStack {
                    Text("Torch").font(.caption).frame(width: 56, alignment: .leading)
                    Button("Off") { controller.setTorch(.off) }
                    Button("On") { controller.setTorch(.on) }
                    Button("Auto") { controller.setTorch(.auto) }
                }
                HStack {
                    Text("WB").font(.caption).frame(width: 56, alignment: .leading)
                    Button("Auto") { controller.setWhiteBalance(mode: .auto) }
                    Button("5600K") { controller.setWhiteBalance(mode: .manual, temperatureK: 5600, tint: 0) }
                    Button("3200K") { controller.setWhiteBalance(mode: .manual, temperatureK: 3200, tint: 0) }
                    Button("Lock") { controller.setWhiteBalance(mode: .locked) }
                }
                HStack {
                    Text("3A Lock").font(.caption).frame(width: 56, alignment: .leading)
                    Button("Lock All") { controller.set3aLock(af: true, ae: true, awb: true) }
                    Button("Unlock All") { controller.set3aLock(af: false, ae: false, awb: false) }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private var captureCard: some View {
        GroupBox("Still Capture & Recording") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Button("Snapshot") { controller.takeSnapshot() }
                    Button("Take Photo") { controller.takePhoto() }
                }
                HStack {
                    Button("Start Rec") { controller.startRecording() }
                        .disabled(controller.isRecording || controller.isStartingRecording || controller.isStoppingRecording)
                    Button(controller.isRecordingPaused ? "Resume" : "Pause") {
                        controller.togglePauseRecording()
                    }
                    Button("Stop Rec") { controller.stopRecording() }
                        .disabled(controller.isStartingRecording || controller.isStoppingRecording)
                }
                if let cap = controller.lastCaptureSummary {
                    Text(cap).font(.caption.monospaced()).foregroundStyle(.secondary)
                }
                if let rec = controller.lastRecordingSummary {
                    Text(rec).font(.caption.monospaced()).foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
        }
    }

    private var eventLogSection: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Direct-FFI Event Log (\(controller.eventLog.count))")
                        .font(.caption.bold())
                    Spacer()
                    Button("Clear") { controller.clearEventLog() }
                        .controlSize(.small)
                }
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 4) {
                        if controller.eventLog.isEmpty {
                            Text("No camera events received yet.")
                                .font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(controller.eventLog) { entry in
                                Text("#\(entry.id) [s=\(entry.surfaceId) \(entry.event.kindLabel)] \(entry.event.summary)")
                                    .font(.caption.monospaced())
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }
                }
                .frame(height: 130)
            }
            .padding(4)
        }
    }
}
