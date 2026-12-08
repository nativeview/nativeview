import NativeViewNotificationsApple
import SwiftUI

/// Reusable Apple SwiftUI showcase (macOS & iOS) exercising `NativeViewNotificationsApple` permission queries,
/// instant & delayed notification delivery, action buttons, cancellation, C11 policy validation,
/// and live `NotificationEventRecord` inspection.
public struct NotificationsShowcaseView: View {
    @ObservedObject private var controller: NotificationsShowcaseController

    public init(controller: NotificationsShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                statusBanner
                permissionSection
                composerSection
                activeNotificationsSection
                eventLogSection
            }
            #if os(iOS)
            .padding(14)
            #else
            .padding(20)
            #endif
        }
        .clipped()
        #if os(iOS)
        .scrollDismissesKeyboard(.interactively)
        #elseif os(macOS)
        .frame(minWidth: 740, minHeight: 640)
        #endif
        .onAppear {
            controller.checkPermission()
        }
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center) {
                    Text("NativeView Notifications (Apple SwiftUI)")
                        .font(.title2.weight(.semibold))
                    Spacer()
                    backendPicker
                        .frame(maxWidth: 280)
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("NativeView Notifications (Apple SwiftUI)")
                        .font(.title3.weight(.semibold))
                    backendPicker
                }
            }

            #if os(iOS)
            VStack(alignment: .leading, spacing: 6) {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 6)], alignment: .leading, spacing: 6) {
                    badge(
                        label: "Perm: \(permissionDisplayName(controller.permission))",
                        color: permissionColor(controller.permission)
                    )
                    badge(
                        label: controller.isBundled ? "Bundled .app" : "Unbundled CLI",
                        color: controller.isBundled ? .green : .orange
                    )
                    badge(
                        label: "Active: \(controller.activeNotifications.count)",
                        color: .blue
                    )
                    badge(
                        label: "Scheduled: \(controller.pendingDelayedIds.count)",
                        color: .purple
                    )
                    badge(
                        label: "Events: \(controller.eventLog.count)",
                        color: .secondary
                    )
                }
                Text(controller.lastOperation)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            #else
            HStack(spacing: 8) {
                badge(
                    label: "Permission: \(permissionDisplayName(controller.permission))",
                    color: permissionColor(controller.permission)
                )
                badge(
                    label: controller.isBundled ? "Bundled .app" : "Unbundled CLI",
                    color: controller.isBundled ? .green : .orange
                )
                badge(
                    label: "Active: \(controller.activeNotifications.count)",
                    color: .blue
                )
                badge(
                    label: "Scheduled: \(controller.pendingDelayedIds.count)",
                    color: .purple
                )
                badge(
                    label: "Events: \(controller.eventLog.count)",
                    color: .secondary
                )
                Spacer()
                Text(controller.lastOperation)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            #endif
        }
    }

    private var backendPicker: some View {
        Picker(
            "Backend",
            selection: Binding(
                get: { controller.backendMode },
                set: { controller.selectBackendMode($0) }
            )
        ) {
            ForEach(NotificationsBackendMode.allCases) { mode in
                Text(mode.rawValue).tag(mode)
            }
        }
        .pickerStyle(.segmented)
    }

    @ViewBuilder
    private var statusBanner: some View {
        if let err = controller.lastError {
            VStack(alignment: .leading, spacing: 4) {
                Text(err)
                    .font(.callout)
                    .foregroundStyle(.red)
                if !controller.validationErrors.isEmpty {
                    ForEach(controller.validationErrors, id: \.self) { msg in
                        Text("• \(msg)")
                            .font(.caption)
                            .foregroundStyle(.red)
                    }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
        }
    }

    private var permissionSection: some View {
        GroupBox("Authorization") {
            #if os(iOS)
            VStack(alignment: .leading, spacing: 8) {
                permissionButtons
                Text("Delivered total: \(controller.deliveredCount)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(.top, 4)
            #else
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    permissionButtons
                    Spacer()
                    Text("Delivered total: \(controller.deliveredCount)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                VStack(alignment: .leading, spacing: 8) {
                    permissionButtons
                    Text("Delivered total: \(controller.deliveredCount)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.top, 4)
            #endif
        }
    }

    private var permissionButtons: some View {
        #if os(iOS)
        LazyVGrid(columns: twoColumnGrid, spacing: 8) {
            gridButton("Check Permission") { controller.checkPermission() }
                .buttonStyle(.bordered)
            gridButton("Request Permission") { controller.requestPermission() }
                .buttonStyle(.borderedProminent)
        }
        #else
        HStack(spacing: 10) {
            Button("Check Permission") {
                controller.checkPermission()
            }
            .buttonStyle(.bordered)
            Button("Request Permission") {
                controller.requestPermission()
            }
            .buttonStyle(.borderedProminent)
        }
        #endif
    }

    private var composerSection: some View {
        GroupBox("Compose & Deliver") {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 12) {
                    TextField("ID (<= \(NotificationsPolicyLimits.maxIdBytes)B)", text: $controller.draftId)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.done)
                        #endif
                    TextField("Tag (optional)", text: $controller.draftTag)
                        #if os(iOS)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.done)
                        #endif
                }
                .textFieldStyle(.roundedBorder)

                HStack(spacing: 12) {
                    TextField("Title (<= \(NotificationsPolicyLimits.maxTitleBytes)B)", text: $controller.draftTitle)
                    TextField("Subtitle (optional)", text: $controller.draftSubtitle)
                }
                .textFieldStyle(.roundedBorder)
                #if os(iOS)
                .submitLabel(.done)
                #endif

                TextField("Body (<= \(NotificationsPolicyLimits.maxBodyBytes)B)", text: $controller.draftBody)
                    .textFieldStyle(.roundedBorder)
                    #if os(iOS)
                    .submitLabel(.done)
                    #endif

                #if os(iOS)
                VStack(alignment: .leading, spacing: 10) {
                    Picker("Urgency", selection: $controller.draftUrgency) {
                        Text(urgencyDisplayName(.low)).tag(NotificationUrgency.low)
                        Text(urgencyDisplayName(.normal)).tag(NotificationUrgency.normal)
                        Text(urgencyDisplayName(.critical)).tag(NotificationUrgency.critical)
                    }
                    .pickerStyle(.segmented)

                    Toggle("Silent", isOn: $controller.draftSilent)

                    Stepper(
                        "Delay: \(controller.draftDelaySeconds)s",
                        value: $controller.draftDelaySeconds,
                        in: 0...30
                    )
                }
                #else
                HStack(spacing: 16) {
                    Picker("Urgency", selection: $controller.draftUrgency) {
                        Text(urgencyDisplayName(.low)).tag(NotificationUrgency.low)
                        Text(urgencyDisplayName(.normal)).tag(NotificationUrgency.normal)
                        Text(urgencyDisplayName(.critical)).tag(NotificationUrgency.critical)
                    }
                    .frame(maxWidth: 200)

                    Toggle("Silent", isOn: $controller.draftSilent)

                    Stepper(
                        "Delay: \(controller.draftDelaySeconds)s",
                        value: $controller.draftDelaySeconds,
                        in: 0...30
                    )
                    Spacer()
                }
                #endif

                VStack(alignment: .leading, spacing: 6) {
                    HStack {
                        Text("Action Buttons (\(controller.draftActionLabels.count)/\(NotificationsPolicyLimits.maxActionLabels))")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Button("Add Action") {
                            controller.addActionLabel()
                        }
                        #if os(iOS)
                        .buttonStyle(.bordered)
                        #endif
                        .disabled(controller.draftActionLabels.count >= NotificationsPolicyLimits.maxActionLabels)
                    }
                    ForEach(Array(controller.draftActionLabels.enumerated()), id: \.offset) { idx, _ in
                        HStack {
                            TextField(
                                "Action #\(idx + 1)",
                                text: Binding(
                                    get: {
                                        controller.draftActionLabels.indices.contains(idx)
                                            ? controller.draftActionLabels[idx]
                                            : ""
                                    },
                                    set: { newValue in
                                        if controller.draftActionLabels.indices.contains(idx) {
                                            controller.draftActionLabels[idx] = newValue
                                        }
                                    }
                                )
                            )
                            .textFieldStyle(.roundedBorder)
                            #if os(iOS)
                            .submitLabel(.done)
                            #endif
                            Button("Remove") {
                                controller.removeActionLabel(at: idx)
                            }
                            #if os(iOS)
                            .buttonStyle(.bordered)
                            #endif
                        }
                    }
                }

                HStack(spacing: 10) {
                    Button(controller.draftDelaySeconds > 0 ? "Schedule (+\(controller.draftDelaySeconds)s)" : "Send Now") {
                        controller.sendDraft()
                    }
                    .buttonStyle(.borderedProminent)

                    Button("Validate Only") {
                        controller.validateDraft()
                    }
                    #if os(iOS)
                    .buttonStyle(.bordered)
                    #endif
                    Spacer()
                }

                Divider()

                #if os(iOS)
                VStack(alignment: .leading, spacing: 6) {
                    Text("Presets:")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.secondary)
                    LazyVGrid(columns: twoColumnGrid, spacing: 6) {
                        ForEach(NotificationsPreset.all) { preset in
                            gridButton(preset.buttonLabel, caption: true) { controller.sendPreset(preset) }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 6) {
                    Text("C11 Validation Probes:")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.secondary)
                    LazyVGrid(columns: twoColumnGrid, spacing: 6) {
                        ForEach(InvalidPayloadCase.allCases) { probe in
                            gridButton(probe.rawValue, caption: true) { controller.runInvalidPayloadProbe(probe) }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                        }
                    }
                }
                #else
                HStack(spacing: 8) {
                    Text("Presets:")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.secondary)
                    ForEach(NotificationsPreset.all) { preset in
                        Button(preset.buttonLabel) {
                            controller.sendPreset(preset)
                        }
                        .controlSize(.small)
                    }
                }

                HStack(spacing: 8) {
                    Text("C11 Validation Probes:")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(.secondary)
                    ForEach(InvalidPayloadCase.allCases) { probe in
                        Button(probe.rawValue) {
                            controller.runInvalidPayloadProbe(probe)
                        }
                        .controlSize(.small)
                    }
                }
                #endif
            }
            .padding(.top, 4)
        }
    }

    private var activeNotificationsSection: some View {
        GroupBox("Active & Scheduled Notifications") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                VStack(alignment: .leading, spacing: 8) {
                    TextField("Cancel by ID", text: $controller.cancelIdInput)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.done)
                    LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                        gridButton("Cancel ID") { controller.cancelNotification(id: controller.cancelIdInput) }
                            .buttonStyle(.bordered)
                        gridButton("Cancel All", role: .destructive) { controller.cancelAll() }
                            .buttonStyle(.bordered)
                    }
                }
                #else
                HStack(spacing: 8) {
                    TextField("Cancel by ID", text: $controller.cancelIdInput)
                        .textFieldStyle(.roundedBorder)
                    Button("Cancel ID") {
                        controller.cancelNotification(id: controller.cancelIdInput)
                    }
                    Button("Cancel All", role: .destructive) {
                        controller.cancelAll()
                    }
                }
                #endif

                if !controller.pendingDelayedIds.isEmpty {
                    #if os(iOS)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Scheduled:")
                            .font(.caption.weight(.medium))
                        LazyVGrid(columns: twoColumnGrid, spacing: 6) {
                            ForEach(controller.pendingDelayedIds, id: \.self) { id in
                                gridButton("Cancel \(id)") { controller.cancelNotification(id: id) }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                            }
                        }
                    }
                    #else
                    HStack(spacing: 6) {
                        Text("Scheduled:")
                            .font(.caption.weight(.medium))
                        ForEach(controller.pendingDelayedIds, id: \.self) { id in
                            Button("Cancel \(id)") {
                                controller.cancelNotification(id: id)
                            }
                            .controlSize(.small)
                        }
                    }
                    #endif
                }

                if controller.activeNotifications.isEmpty {
                    Text("No active notifications.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.activeNotifications) { item in
                        #if os(iOS)
                        VStack(alignment: .leading, spacing: 8) {
                            notificationSummary(item)
                            LazyVGrid(columns: twoColumnGrid, spacing: 6) {
                                if controller.activeSimulatedHost != nil {
                                    gridButton("Click") {
                                        controller.simulateAndPollEvent(id: item.id, kind: .clicked)
                                    }
                                    if !item.actionLabels.isEmpty {
                                        gridButton("Action #0") {
                                            controller.simulateAndPollEvent(id: item.id, kind: .clicked, actionIndex: 0)
                                        }
                                    }
                                    gridButton("Dismiss") {
                                        controller.simulateAndPollEvent(id: item.id, kind: .dismissed)
                                    }
                                }
                                gridButton("Cancel", role: .destructive) {
                                    controller.cancelNotification(id: item.id)
                                }
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(8)
                        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
                        #else
                        HStack(alignment: .top) {
                            notificationSummary(item)
                            Spacer()
                            if controller.activeSimulatedHost != nil {
                                Button("Click") {
                                    controller.simulateAndPollEvent(id: item.id, kind: .clicked)
                                }
                                .controlSize(.small)
                                if !item.actionLabels.isEmpty {
                                    Button("Action #0") {
                                        controller.simulateAndPollEvent(id: item.id, kind: .clicked, actionIndex: 0)
                                    }
                                    .controlSize(.small)
                                }
                                Button("Dismiss") {
                                    controller.simulateAndPollEvent(id: item.id, kind: .dismissed)
                                }
                                .controlSize(.small)
                            }
                            Button("Cancel") {
                                controller.cancelNotification(id: item.id)
                            }
                            .controlSize(.small)
                        }
                        .padding(8)
                        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 6))
                        #endif
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var eventLogSection: some View {
        GroupBox("Live Event Log (NotificationEventRecord)") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Button("Poll Events") {
                        controller.pollEvents()
                    }
                    #if os(iOS)
                    .buttonStyle(.bordered)
                    #endif
                    Button("Clear Log") {
                        controller.clearEventLog()
                    }
                    #if os(iOS)
                    .buttonStyle(.bordered)
                    #endif
                    .disabled(controller.eventLog.isEmpty)
                    Spacer()
                    Text("Queue cap: \(NotificationsPolicyLimits.maxPendingEvents)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                if controller.eventLog.isEmpty {
                    Text("No events polled yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.eventLog) { entry in
                        HStack {
                            Text("#\(entry.id)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                            Text(entry.summary)
                                .font(.callout)
                            Spacer()
                        }
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    #if os(iOS)
    private var twoColumnGrid: [GridItem] {
        [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)]
    }

    private func gridButton(
        _ title: String,
        role: ButtonRole? = nil,
        caption: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(role: role, action: action) {
            Text(title)
                .font(caption ? .caption.weight(.medium) : nil)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .frame(maxWidth: .infinity)
        }
    }
    #endif

    private func notificationSummary(_ item: DeliveredNotificationEntry) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("\(item.title) [\(item.id)]")
                .font(.callout.weight(.medium))
            Text(item.body)
                .font(.caption)
                .foregroundStyle(.secondary)
            if !item.actionLabels.isEmpty {
                Text("Actions: \(item.actionLabels.joined(separator: ", "))")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func badge(label: String, color: Color) -> some View {
        Text(label)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .minimumScaleFactor(0.85)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(color.opacity(0.16), in: Capsule())
            .foregroundStyle(color)
    }

    private func permissionColor(_ permission: NotificationPermission) -> Color {
        switch permission {
        case .granted, .provisional: return .green
        case .denied: return .red
        case .notDetermined: return .secondary
        }
    }
}
