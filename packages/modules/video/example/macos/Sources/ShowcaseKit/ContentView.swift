import NativeViewVideoApple
import SwiftUI

/// Interactive Apple SwiftUI showcase view exercising `NativeViewVideoApple` (`AppleVideoHost`)
/// and `InMemoryVideoHost` on macOS and iOS.
public struct VideoShowcaseView: View {
    @ObservedObject private var controller: VideoShowcaseController

    public init(controller: VideoShowcaseController) {
        self.controller = controller
    }

    private var headerTitle: String {
        #if os(iOS)
        "Video Showcase (iOS SwiftUI)"
        #else
        "Video Showcase (macOS SwiftUI)"
        #endif
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerCard
                capabilitiesCard
                stageCard
                sourceCard
                transportCard
                snapshotCard
                validationProbesCard
                eventLogCard
            }
            .padding(16)
        }
        #if os(macOS)
        .frame(minWidth: 780, minHeight: 740)
        #endif
    }

    private var headerCard: some View {
        GroupBox(headerTitle) {
            VStack(alignment: .leading, spacing: 10) {
                ViewThatFits(in: .horizontal) {
                    HStack {
                        driverPicker
                        Spacer()
                        headerActionButtons
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        driverPicker
                        ScrollView(.horizontal, showsIndicators: false) {
                            headerActionButtons
                        }
                    }
                }

                HStack {
                    Text("Last operation: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text(controller.sessionId == 0 ? "Session: none" : "Session #\(controller.sessionId)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }

                if let error = controller.lastError {
                    Text("Host Error: \(error)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.red)
                }
            }
            .padding(8)
        }
    }

    private var driverPicker: some View {
        Picker(
            "Driver",
            selection: Binding(
                get: { controller.mode },
                set: { controller.switchMode($0) }
            )
        ) {
            ForEach(VideoBackendMode.allCases) { mode in
                Text(mode.rawValue).tag(mode)
            }
        }
        .pickerStyle(.segmented)
        .frame(maxWidth: 320)
    }

    private var headerActionButtons: some View {
        HStack(spacing: 6) {
            Button("Capabilities") { controller.queryCapabilities() }
                .buttonStyle(.bordered)
            Button("Create Session") { controller.createSession() }
                .buttonStyle(.borderedProminent)
            Button("Close Session", role: .destructive) { controller.closeSession() }
                .buttonStyle(.bordered)
                .disabled(controller.sessionId == 0)
        }
        #if os(iOS)
        .font(.caption.weight(.medium))
        .controlSize(.small)
        #endif
    }

    private var capabilitiesCard: some View {
        GroupBox("Host Capabilities") {
            if let caps = controller.capabilities {
                LazyVGrid(
                    columns: [GridItem(.adaptive(minimum: 112), spacing: 6)],
                    alignment: .leading,
                    spacing: 6
                ) {
                    capabilityPill("supported", caps.supported)
                    capabilityPill("hwDecode", caps.supportsHardwareDecode)
                    capabilityPill("extTexture", caps.supportsExternalTexture)
                    capabilityPill("rateControl", caps.supportsRateControl)
                    capabilityPill("pip", caps.supportsPip)
                }
                .padding(8)
            } else {
                Text("Capabilities not queried")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
            }
        }
    }

    private var stageCard: some View {
        GroupBox("Player Surface & Resize Mode") {
            VStack(alignment: .leading, spacing: 10) {
                Group {
                    if controller.mode == .appleHost {
                        ZStack {
                            RoundedRectangle(cornerRadius: 8)
                                .fill(Color.black.opacity(0.85))
                            AppleVideoPlayerSurface(
                                registry: controller.appleRegistryRef,
                                sessionId: controller.sessionId,
                                fit: controller.fit,
                                controls: controller.showControlsHint
                            )
                            .id(ObjectIdentifier(controller))
                            if controller.sessionId == 0 {
                                Text("Create a session to attach AVPlayerLayer")
                                    .font(.callout)
                                    .foregroundStyle(.white.opacity(0.8))
                            }
                        }
                    } else {
                        InMemoryVideoStageView(
                            sessionId: controller.sessionId,
                            activeSource: controller.activeSource,
                            fit: controller.fit,
                            snapshot: controller.snapshot
                        )
                    }
                }
                .frame(height: 180)

                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) {
                        fitPickerRow
                        controlsHintToggle
                        Spacer()
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        fitPickerRow
                        controlsHintToggle
                    }
                }
            }
            .padding(8)
        }
    }

    private var fitPickerRow: some View {
        HStack(spacing: 10) {
            Text("Fit:")
                .font(.callout.weight(.medium))
            Picker(
                "Resize Mode",
                selection: Binding(
                    get: { controller.fit },
                    set: { controller.setFit($0) }
                )
            ) {
                ForEach(NvVideoTables.Values.VideoResizeMode.allCases, id: \.rawValue) { mode in
                    Text(videoResizeModeLabel(mode)).tag(mode)
                }
            }
            .pickerStyle(.segmented)
            .frame(maxWidth: 260)
        }
    }

    @ViewBuilder
    private var controlsHintToggle: some View {
        #if os(macOS)
        Toggle("Controls Hint", isOn: $controller.showControlsHint)
            .toggleStyle(.checkbox)
        #else
        Toggle("Controls Hint", isOn: $controller.showControlsHint)
            .fixedSize()
        #endif
    }

    private var sourceCard: some View {
        GroupBox("Media Source URI") {
            VStack(alignment: .leading, spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(VideoSourcePreset.all) { preset in
                            Button(preset.label) {
                                controller.draftUri = preset.uri
                                controller.setSource(preset.uri)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                }

                HStack(spacing: 8) {
                    TextField("https:// or file:// media URI", text: $controller.draftUri)
                        .textFieldStyle(.roundedBorder)
                    Button("Apply Source") {
                        controller.setSource(controller.draftUri)
                    }
                    .buttonStyle(.borderedProminent)
                }

                Text("Active source: \(controller.activeSource.isEmpty ? "(none)" : controller.activeSource)")
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            .padding(8)
        }
    }

    private var transportCard: some View {
        GroupBox("Playback Transport, Audio & Speed") {
            VStack(alignment: .leading, spacing: 12) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        Button("Play") { controller.play() }
                            .buttonStyle(.borderedProminent)
                        Button("Pause") { controller.pause() }
                            .buttonStyle(.bordered)
                        Button("Seek 0s") { controller.seekMs(0) }
                            .buttonStyle(.bordered)
                        Button("Seek 15s") { controller.seekMs(VideoShowcaseController.demoSeekTargetMs) }
                            .buttonStyle(.bordered)
                        Button("Seek 60s") { controller.seekMs(60_000) }
                            .buttonStyle(.bordered)
                        Button("Refresh State") { controller.refreshPlaybackState() }
                            .buttonStyle(.bordered)
                    }
                    .disabled(controller.sessionId == 0)
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 16) {
                        HStack(spacing: 8) {
                            Text("Volume:")
                                .font(.callout)
                            Slider(
                                value: Binding(
                                    get: { controller.volumeDraft },
                                    set: { newValue in
                                        controller.volumeDraft = newValue
                                        if controller.sessionId != 0 {
                                            controller.setVolume(Float(newValue))
                                        }
                                    }
                                ),
                                in: 0.0...1.0
                            )
                            .frame(width: 140)
                            Text("\(Int((controller.volumeDraft * 100).rounded()))%")
                                .font(.caption.monospacedDigit())
                                .frame(width: 36, alignment: .trailing)
                        }

                        Toggle(
                            "Muted",
                            isOn: Binding(
                                get: { controller.snapshot?.muted ?? false },
                                set: { controller.setMuted($0) }
                            )
                        )
                        .fixedSize()
                        .disabled(controller.sessionId == 0)

                        Toggle(
                            "Looping",
                            isOn: Binding(
                                get: { controller.snapshot?.looping ?? false },
                                set: { controller.setLooping($0) }
                            )
                        )
                        .fixedSize()
                        .disabled(controller.sessionId == 0)

                        Toggle(
                            "Background Audio",
                            isOn: Binding(
                                get: { controller.snapshot?.allowBackgroundAudio ?? false },
                                set: { controller.setAllowBackgroundAudio($0) }
                            )
                        )
                        .fixedSize()
                        .disabled(controller.sessionId == 0)
                    }
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        Text("Rate:")
                            .font(.callout)
                        ForEach(speedOptions, id: \.self) { rate in
                            let selected = abs((controller.snapshot?.playbackRate ?? 0) - rate) < 0.01
                            Button(String(format: "%.1fx", rate)) {
                                controller.setPlaybackRate(rate)
                            }
                            .buttonStyle(.bordered)
                            .tint(selected ? .accentColor : .secondary)
                        }
                        .disabled(controller.sessionId == 0)

                        if controller.mode == .inMemory {
                            Divider().frame(height: 18)
                            Group {
                                Button("Sim Progress") { controller.simulateInMemoryProgress() }
                                Button("Sim Ended") { controller.simulateInMemoryEnded() }
                                Button("Sim Error") { controller.simulateInMemoryError() }
                            }
                            .buttonStyle(.bordered)
                            .disabled(controller.sessionId == 0)
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private var snapshotCard: some View {
        GroupBox("Playback State Snapshot") {
            VStack(alignment: .leading, spacing: 6) {
                if let snap = controller.snapshot {
                    readoutRow("State", formatPlaybackState(snap.state))
                    readoutRow(
                        "Position",
                        "\(formatDurationMs(snap.positionMs)) / \(formatDurationMs(snap.durationMs)) (buffered \(formatDurationMs(snap.bufferedMs)))"
                    )
                    readoutRow(
                        "Audio",
                        String(
                            format: "volume=%.2f, muted=%@, looping=%@, bgAudio=%@",
                            snap.volume,
                            snap.muted ? "true" : "false",
                            snap.looping ? "true" : "false",
                            snap.allowBackgroundAudio ? "true" : "false"
                        )
                    )
                    readoutRow(
                        "Speed",
                        String(format: "%.2fx • Dimensions: %ux%u", snap.playbackRate, snap.videoWidth, snap.videoHeight)
                    )
                } else {
                    Text("No active session snapshot")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(8)
        }
    }

    private var validationProbesCard: some View {
        GroupBox("Validation Rejection Probes (Preserves Active Session)") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 145))], alignment: .leading, spacing: 8) {
                ForEach(VideoValidationProbe.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runValidationProbe(probe)
                    }
                }
            }
            .padding(8)
        }
    }

    private var eventLogCard: some View {
        GroupBox("Live Wire-Decoded Events (\(controller.eventLog.count))") {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Decoded via WireReader (ready, stateChanged, progress, ended, error)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Clear Log") { controller.clearEventLog() }
                        .disabled(controller.eventLog.isEmpty)
                }

                if controller.eventLog.isEmpty {
                    Text("No events received yet")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.eventLog.prefix(12)) { entry in
                        HStack(alignment: .top, spacing: 8) {
                            Text(entry.event.kindLabel)
                                .font(.caption2.weight(.semibold).monospaced())
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.accentColor.opacity(0.15))
                                .clipShape(Capsule())
                            Text(entry.event.summary)
                                .font(.caption.monospaced())
                            Spacer()
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private func capabilityPill(_ title: String, _ active: Bool) -> some View {
        Text("\(title): \(active ? "yes" : "no")")
            .font(.caption.weight(.medium))
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(active ? Color.accentColor.opacity(0.2) : Color.secondary.opacity(0.12))
            .foregroundStyle(active ? Color.accentColor : .secondary)
            .clipShape(Capsule())
    }

    private func readoutRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text("\(label):")
                .font(.caption.weight(.semibold))
                .frame(width: 68, alignment: .trailing)
            Text(value)
                .font(.caption.monospaced())
                .textSelection(.enabled)
            Spacer()
        }
    }
}
