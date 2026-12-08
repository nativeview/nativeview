import SwiftUI

/// Interactive Apple SwiftUI showcase view (macOS & iOS) for `NativeViewLinkingApple`.
/// Mount `.onOpenURL { controller.receiveSystemOpenUrl($0) }` on the enclosing `WindowGroup` root.
public struct LinkingShowcaseView: View {
    @ObservedObject private var controller: LinkingShowcaseController

    public init(controller: LinkingShowcaseController) {
        self.controller = controller
    }

    #if os(iOS)
    private static let headerTitle = "Linking Showcase (iOS SwiftUI)"
    #else
    private static let headerTitle = "Linking Showcase (macOS SwiftUI)"
    #endif

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerCard
                outgoingUrlCard
                validationProbesCard
                inboundQueueCard
                eventLogCard
            }
            #if os(iOS)
            .padding(14)
            #else
            .padding(20)
            #endif
            .frame(maxWidth: 920, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        #if os(iOS)
        .scrollDismissesKeyboard(.interactively)
        #endif
        .clipped()
        #if os(macOS)
        .frame(minWidth: 740, minHeight: 700)
        #endif
    }

    private var driverPicker: some View {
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
        .labelsHidden()
    }

    private var headerCard: some View {
        GroupBox(Self.headerTitle) {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                driverPicker
                    .frame(maxWidth: .infinity)

                HStack(spacing: 8) {
                    badge("Opened: \(controller.openedCount)", tint: .blue)
                    badge("Wake-ups: \(controller.wakeCount)", tint: .purple)
                    Spacer()
                }

                VStack(alignment: .leading, spacing: 4) {
                    Text("Status: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true)
                    Text(
                        "Policy cap: \(LinkingPolicyLimits.maxUrlBytes) B URL / \(LinkingPolicyLimits.maxQueueDepth) queued"
                    )
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                }
                #else
                HStack {
                    driverPicker
                        .frame(maxWidth: 340)

                    Spacer()

                    badge("Opened: \(controller.openedCount)", tint: .blue)
                    badge("Wake-ups: \(controller.wakeCount)", tint: .purple)
                }

                HStack(spacing: 12) {
                    Text("Status: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .lineLimit(3)
                        .truncationMode(.middle)
                    Spacer()
                    Text(
                        "Policy cap: \(LinkingPolicyLimits.maxUrlBytes) B URL / \(LinkingPolicyLimits.maxQueueDepth) queued"
                    )
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                }
                #endif

                if let error = controller.lastError {
                    Text("Host Error: \(error)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }

                if let validation = controller.validationError {
                    Text("Validation: \(validation.message)")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                }
            }
            .padding(4)
        }
    }

    private var outgoingUrlCard: some View {
        GroupBox("Outgoing URLs (canOpenUrl & openUrl)") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                LazyVGrid(
                    columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)],
                    spacing: 8
                ) {
                    ForEach(UrlPreset.all) { preset in
                        Button {
                            controller.selectPreset(preset)
                        } label: {
                            Text(preset.label)
                                .font(.caption.weight(.medium))
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                #else
                HStack(spacing: 8) {
                    ForEach(UrlPreset.all) { preset in
                        Button(preset.label) {
                            controller.selectPreset(preset)
                        }
                    }
                }
                #endif

                urlTextField("https://nativeview.org/docs", text: $controller.draftUrl)

                #if os(iOS)
                HStack(spacing: 8) {
                    Button {
                        controller.checkCanOpenUrl(controller.draftUrl)
                    } label: {
                        Text("Check canOpenUrl")
                            .font(.subheadline.weight(.medium))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)

                    Button {
                        controller.openUrl(controller.draftUrl)
                    } label: {
                        Text("Open URL")
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                }

                if let checked = controller.lastCanOpenResult {
                    badge(
                        checked ? "canOpenUrl: Allowed" : "canOpenUrl: Denied",
                        tint: checked ? .green : .orange
                    )
                }
                #else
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
                #endif

                if let checkedUrl = controller.lastCanOpenUrl {
                    Text("Last probe: \(checkedUrl)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                        .truncationMode(.middle)
                }
            }
            .padding(4)
        }
    }

    private var validationProbesCard: some View {
        GroupBox("Policy Validation Rejection Probes") {
            #if os(iOS)
            LazyVGrid(
                columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)],
                spacing: 8
            ) {
                ForEach(InvalidUrlProbe.allCases) { probe in
                    Button {
                        controller.runInvalidUrlProbe(probe)
                    } label: {
                        Text(probe.rawValue)
                            .font(.caption.weight(.medium))
                            .multilineTextAlignment(.center)
                            .lineLimit(2)
                            .frame(maxWidth: .infinity, minHeight: 28)
                    }
                    .buttonStyle(.bordered)
                }
            }
            .padding(4)
            #else
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 165))], alignment: .leading, spacing: 8) {
                ForEach(InvalidUrlProbe.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runInvalidUrlProbe(probe)
                    }
                }
            }
            .padding(8)
            #endif
        }
    }

    private var inboundQueueCard: some View {
        GroupBox("Inbound Deep-Link Queue, initialUrl & pollDeepLinks") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                VStack(alignment: .leading, spacing: 6) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text("initialUrl:")
                            .font(.caption.weight(.semibold))
                            .fixedSize()
                        Text(controller.initialUrl ?? "<none>")
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(4)
                            .truncationMode(.middle)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    Button("Simulate Launch URL") {
                        controller.simulateInitialUrl("nvdemo://launch/welcome-1")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                #else
                HStack(spacing: 8) {
                    Text("initialUrl:")
                        .font(.caption.weight(.semibold))
                        .fixedSize()
                    Text(controller.initialUrl ?? "<none>")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(4)
                        .truncationMode(.middle)
                        .textSelection(.enabled)
                    Spacer()
                    Button("Simulate Launch URL") {
                        controller.simulateInitialUrl("nvdemo://launch/welcome-1")
                    }
                }
                #endif

                urlTextField("nvdemo://workspace/item/42", text: $controller.draftDeepLink)

                #if os(iOS)
                Picker("Target", selection: $controller.targetSurfaceId) {
                    Text("Broadcast (0)").tag(UInt32(0))
                    Text("Surface #1").tag(LinkingShowcaseController.activeSurfaceId)
                    Text("Surface #2").tag(LinkingShowcaseController.backgroundSurfaceId)
                }
                .pickerStyle(.segmented)
                .labelsHidden()

                Button {
                    controller.simulateIncomingDeepLink(controller.draftDeepLink)
                } label: {
                    Text("Enqueue Incoming")
                        .font(.subheadline.weight(.semibold))
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)

                HStack(spacing: 8) {
                    Button {
                        controller.takeNextDeepLink()
                    } label: {
                        Text("Drain Next")
                            .font(.subheadline.weight(.medium))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)

                    Button {
                        controller.pollDeepLinks()
                    } label: {
                        Text("Poll All")
                            .font(.subheadline.weight(.medium))
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                }

                Button(role: .destructive) {
                    controller.discardSurface(LinkingShowcaseController.backgroundSurfaceId)
                } label: {
                    Text("Discard Surface #2")
                        .font(.subheadline.weight(.medium))
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.bordered)
                #else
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
                #endif

                VStack(alignment: .leading, spacing: 4) {
                    Text("Last drained: \(controller.lastDrainedUrl ?? "<none>")")
                        .font(.caption.monospaced())
                        .lineLimit(4)
                        .truncationMode(.middle)
                        .fixedSize(horizontal: false, vertical: true)
                        .textSelection(.enabled)
                    if !controller.drainedUrls.isEmpty {
                        Text("Recent drained (\(controller.drainedUrls.count)): \(controller.drainedUrls.prefix(4).joined(separator: "  |  "))")
                            .font(.caption2.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(3)
                    }
                }
            }
            .padding(4)
        }
    }

    private var eventLogCard: some View {
        GroupBox("Live Event Log (\(controller.events.count))") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .center, spacing: 8) {
                    Text("Records outgoing probes, policy rejections, url_received wake-ups, and queue drains.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 4)
                    Button("Clear Log") {
                        controller.clearEventLog()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(controller.events.isEmpty)
                }

                if controller.events.isEmpty {
                    Text("No events recorded yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, 8)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(controller.events.prefix(16)) { entry in
                            #if os(iOS)
                            VStack(alignment: .leading, spacing: 3) {
                                HStack(spacing: 6) {
                                    badge(entry.outcome.rawValue, tint: tint(for: entry.outcome))
                                    Text(entry.action)
                                        .font(.caption.monospaced().weight(.semibold))
                                    Spacer(minLength: 0)
                                }
                                Text(entry.detail)
                                    .font(.caption.monospaced())
                                    .foregroundStyle(.primary)
                                    .lineLimit(4)
                                    .truncationMode(.middle)
                                    .fixedSize(horizontal: false, vertical: true)
                                if let err = entry.error {
                                    Text(err)
                                        .font(.caption2)
                                        .foregroundStyle(.red)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                            .padding(.vertical, 2)
                            #else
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
                            #endif
                        }
                    }
                }
            }
            .padding(4)
        }
    }

    @ViewBuilder
    private func urlTextField(_ placeholder: String, text: Binding<String>) -> some View {
        #if os(iOS)
        TextField(placeholder, text: text)
            .textFieldStyle(.roundedBorder)
            .font(.callout.monospaced())
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled(true)
            .keyboardType(.URL)
            .submitLabel(.done)
        #else
        TextField(placeholder, text: text)
            .textFieldStyle(.roundedBorder)
            .font(.body.monospaced())
        #endif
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
