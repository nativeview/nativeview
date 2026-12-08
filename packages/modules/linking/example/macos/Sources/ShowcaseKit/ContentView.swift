import SwiftUI

/// Interactive macOS SwiftUI showcase view for `NativeViewLinkingApple`.
public struct LinkingShowcaseView: View {
    @ObservedObject private var controller: LinkingShowcaseController

    public init(controller: LinkingShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerCard
                outgoingUrlCard
                validationProbesCard
                inboundQueueCard
                eventLogCard
            }
            .padding(20)
        }
        .frame(minWidth: 740, minHeight: 700)
        .onOpenURL { url in
            controller.receiveSystemOpenUrl(url)
        }
    }

    private var headerCard: some View {
        GroupBox("Linking Showcase (macOS SwiftUI)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Picker(
                        "Driver",
                        selection: Binding(
                            get: { controller.mode },
                            set: { controller.switchMode($0) }
                        )
                    ) {
                        ForEach(LinkingBackendMode.allCases) { mode in
                            Text(mode.rawValue).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 340)

                    Spacer()

                    badge("Opened: \(controller.openedCount)", tint: .blue)
                    badge("Wake-ups: \(controller.wakeCount)", tint: .purple)
                }

                HStack(spacing: 12) {
                    Text("Status: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text(
                        "Policy cap: \(LinkingPolicyLimits.maxUrlBytes) B URL / \(LinkingPolicyLimits.maxQueueDepth) queued"
                    )
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                }

                if let error = controller.lastError {
                    Text("Host Error: \(error)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.red)
                        .textSelection(.enabled)
                }

                if let validation = controller.validationError {
                    Text("Validation: \(validation.message)")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .textSelection(.enabled)
                }
            }
            .padding(8)
        }
    }

    private var outgoingUrlCard: some View {
        GroupBox("Outgoing URLs (canOpenUrl & openUrl)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(UrlPreset.all) { preset in
                        Button(preset.label) {
                            controller.selectPreset(preset)
                        }
                    }
                }

                TextField("https://nativeview.org/docs", text: $controller.draftUrl)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospaced())

                HStack(spacing: 10) {
                    Button("Check canOpenUrl") {
                        controller.checkCanOpenUrl(controller.draftUrl)
                    }
                    Button("Open URL") {
                        controller.openUrl(controller.draftUrl)
                    }
                    .buttonStyle(.borderedProminent)

                    Spacer()

                    if let checked = controller.lastCanOpenResult {
                        badge(
                            checked ? "canOpenUrl: Allowed" : "canOpenUrl: Denied",
                            tint: checked ? .green : .orange
                        )
                    }
                }

                if let checkedUrl = controller.lastCanOpenUrl {
                    Text("Last probe: \(checkedUrl)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
            }
            .padding(8)
        }
    }

    private var validationProbesCard: some View {
        GroupBox("Policy Validation Rejection Probes") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 165))], alignment: .leading, spacing: 8) {
                ForEach(InvalidUrlProbe.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runInvalidUrlProbe(probe)
                    }
                }
            }
            .padding(8)
        }
    }

    private var inboundQueueCard: some View {
        GroupBox("Inbound Deep-Link Queue, initialUrl & pollDeepLinks") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("initialUrl:")
                        .font(.caption.weight(.semibold))
                    Text(controller.initialUrl ?? "<none>")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                    Spacer()
                    Button("Simulate Launch URL") {
                        controller.simulateInitialUrl("nvdemo://launch/welcome-1")
                    }
                }

                TextField("nvdemo://workspace/item/42", text: $controller.draftDeepLink)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospaced())

                HStack(spacing: 10) {
                    Picker("Target", selection: $controller.targetSurfaceId) {
                        Text("Broadcast (0)").tag(UInt32(0))
                        Text("Active Surface #1").tag(LinkingShowcaseController.activeSurfaceId)
                        Text("Other Surface #2").tag(LinkingShowcaseController.backgroundSurfaceId)
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 360)

                    Spacer()

                    Button("Enqueue Incoming") {
                        controller.simulateIncomingDeepLink(controller.draftDeepLink)
                    }
                    .buttonStyle(.borderedProminent)
                }

                HStack(spacing: 8) {
                    Button("Drain Next (takePendingUrl)") {
                        controller.takeNextDeepLink()
                    }
                    Button("Poll All (pollDeepLinks)") {
                        controller.pollDeepLinks()
                    }
                    Button("Discard Surface #2", role: .destructive) {
                        controller.discardSurface(LinkingShowcaseController.backgroundSurfaceId)
                    }
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("Last drained: \(controller.lastDrainedUrl ?? "<none>")")
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                    if !controller.drainedUrls.isEmpty {
                        Text("Recent drained (\(controller.drainedUrls.count)): \(controller.drainedUrls.prefix(4).joined(separator: "  |  "))")
                            .font(.caption2.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
            }
            .padding(8)
        }
    }

    private var eventLogCard: some View {
        GroupBox("Live Event Log (\(controller.events.count))") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Records outgoing probes, policy rejections, url_received wake-ups, and queue drains.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Clear Log") {
                        controller.clearEventLog()
                    }
                    .disabled(controller.events.isEmpty)
                }

                if controller.events.isEmpty {
                    Text("No events recorded yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, 8)
                } else {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(controller.events.prefix(16)) { entry in
                            HStack(alignment: .top, spacing: 8) {
                                badge(entry.outcome.rawValue, tint: tint(for: entry.outcome))
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(entry.action): \(entry.detail)")
                                        .font(.caption.monospaced())
                                        .lineLimit(2)
                                    if let err = entry.error {
                                        Text(err)
                                            .font(.caption2)
                                            .foregroundStyle(.red)
                                    }
                                }
                                Spacer()
                            }
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private func tint(for outcome: LinkingEventOutcome) -> Color {
        switch outcome {
        case .ok: return .green
        case .denied: return .orange
        case .rejected: return .red
        case .wake: return .purple
        }
    }

    private func badge(_ title: String, tint: Color) -> some View {
        Text(title)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(tint.opacity(0.16))
            .foregroundStyle(tint)
            .clipShape(Capsule())
    }
}
