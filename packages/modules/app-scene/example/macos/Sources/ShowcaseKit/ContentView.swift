import NativeViewAppSceneApple
import SwiftUI

public struct AppSceneShowcaseView: View {
    @ObservedObject private var controller: AppSceneShowcaseController

    public init(controller: AppSceneShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                capabilitiesSection
                displaysSection
                presenceAndBadgeSection
                surfacesSection
                selectedSurfaceSection
                validationSection
                eventLogSection
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("NativeView App Scene — macOS Showcase")
                    .font(.title2.bold())
                Spacer()
                Text("NvAppSceneAppleHost")
                    .font(.caption.monospaced())
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Color.accentColor.opacity(0.14), in: Capsule())
            }
            Text(controller.statusMessage)
                .font(.callout)
                .foregroundStyle(.secondary)
            if let error = controller.lastError {
                Text(error)
                    .font(.callout.monospaced())
                    .foregroundStyle(.red)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    private var capabilitiesSection: some View {
        GroupBox("Capabilities (NvAppSceneAppleHost)") {
            let caps = controller.capabilities
            VStack(alignment: .leading, spacing: 8) {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 160), spacing: 8)], alignment: .leading, spacing: 8) {
                    capabilityPill("Multi-Surface", caps.supportsMultiSurface)
                    capabilityPill("Accessory Mode", caps.supportsAccessoryMode)
                    capabilityPill("Anchored Flyout", caps.supportsAnchoredFlyout)
                    capabilityPill("Status Item Anchor", caps.supportsStatusItemAnchor)
                    capabilityPill("Global Positioning", caps.supportsGlobalPositioning)
                    capabilityPill("Modal Sheet", caps.supportsSheet)
                    capabilityPill("Picture-in-Picture", caps.supportsPip)
                    capabilityPill("Backdrop Material", caps.supportsBackdropMaterial)
                    capabilityPill("App Badge", caps.supportsAppBadge)
                }
            }
            .padding(.top, 4)
        }
    }

    private var displaysSection: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Live Displays (NSScreen · \(controller.displays.count))")
                        .font(.headline)
                    Spacer()
                    Button("Refresh Displays") {
                        controller.refreshDisplays()
                    }
                }
                if controller.displays.isEmpty {
                    Text("No active displays reported.")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.displays, id: \.displayId) { d in
                        Text(
                            "#\(d.displayId)\(d.isPrimary ? " [primary]" : "")  "
                                + "bounds=(\(Int(d.boundsX)),\(Int(d.boundsY)) \(Int(d.boundsWidth))x\(Int(d.boundsHeight)))  "
                                + "work=(\(Int(d.workX)),\(Int(d.workY)) \(Int(d.workWidth))x\(Int(d.workHeight)))  "
                                + "@\(String(format: "%.1f", d.scaleFactor))x"
                        )
                        .font(.caption.monospaced())
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }

    private var presenceAndBadgeSection: some View {
        GroupBox("AppPresence & Dock Badge") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("Presence:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    presenceButton(.standard)
                    presenceButton(.accessory)
                    presenceButton(.adaptive)
                    Spacer()
                    Text("NSApp policy: \(ShowcasePresets.activationPolicyLabel(controller.activationPolicyRaw))")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
                HStack(spacing: 8) {
                    Text("Dock Badge:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    TextField("Badge label", text: $controller.badgeDraft)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 180)
                    Button("Set Badge") {
                        controller.applyBadge(controller.badgeDraft)
                    }
                    .buttonStyle(.borderedProminent)
                    Button("Clear Badge") {
                        controller.applyBadge(nil)
                    }
                    Spacer()
                    Text("Current: \(controller.activeBadge ?? "(none)")")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.top, 4)
        }
    }

    private var surfacesSection: some View {
        GroupBox("Surfaces (Secondary, Floating Panel, Anchored Flyout, Sheet)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Button("Open Secondary") { _ = controller.openSecondary() }
                        .buttonStyle(.borderedProminent)
                    Button("Toggle Secondary") { _ = controller.toggleSecondary() }
                    Button("Toggle Floating Panel") { _ = controller.toggleFloatingPanel() }
                    Button("Toggle Flyout") { _ = controller.toggleFlyout() }
                    Button("Reanchor Flyout") { controller.reanchorFlyout() }
                        .disabled(controller.flyoutSurfaceId == nil)
                    Button("Open Sheet") { _ = controller.openSheet() }
                }

                Toggle("Veto CloseRequested (respondCloseRequest(allow: false))", isOn: $controller.vetoCloseRequests)
                    .toggleStyle(.checkbox)

                if controller.surfaces.isEmpty {
                    Text("No surfaces open. Open a secondary window, floating panel, flyout, or sheet.")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.surfaces) { item in
                        HStack {
                            Button {
                                controller.selectedSurfaceId = item.id
                                controller.titleDraft = item.title
                            } label: {
                                Text(
                                    "#\(item.id) [\(ShowcasePresets.roleLabel(item.role))] key=\"\(item.key)\" "
                                        + "title=\"\(item.title)\" state=\(ShowcasePresets.sceneStateLabel(item.state)) "
                                        + "(\(Int(item.bounds.x)),\(Int(item.bounds.y)) \(Int(item.bounds.width))x\(Int(item.bounds.height)))"
                                        + (item.closePending ? " [CLOSE_PENDING]" : "")
                                )
                                .font(.caption.monospaced())
                                .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .buttonStyle(.plain)
                            .padding(6)
                            .background(
                                (controller.selectedSurface?.id == item.id ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.08)),
                                in: RoundedRectangle(cornerRadius: 6)
                            )
                        }
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var selectedSurfaceSection: some View {
        GroupBox("Selected Surface Controls") {
            if let surface = controller.selectedSurface {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        TextField("Surface title", text: $controller.titleDraft)
                            .textFieldStyle(.roundedBorder)
                            .frame(maxWidth: 260)
                        Button("Set Title") {
                            controller.updateTitle(surfaceId: surface.id, title: controller.titleDraft)
                        }
                        Button("Focus") {
                            controller.focusSurface(surface.id)
                        }
                        Button("Bump Bounds") {
                            controller.bumpBounds(surfaceId: surface.id)
                        }
                    }
                    HStack(spacing: 8) {
                        Text("State:")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        Button("Normal") { controller.setSurfaceState(surfaceId: surface.id, state: .normal) }
                        Button("Minimized") { controller.setSurfaceState(surfaceId: surface.id, state: .minimized) }
                        Button("Hibernated") { controller.setSurfaceState(surfaceId: surface.id, state: .hibernated) }
                        Spacer()
                        Button("Request Close") { controller.closeSurface(surfaceId: surface.id, force: false) }
                        Button("Force Close", role: .destructive) {
                            controller.closeSurface(surfaceId: surface.id, force: true)
                        }
                    }
                }
                .padding(.top, 4)
            } else {
                Text("Select or open a surface above to focus, rename, move/resize, change state, or close.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.top, 4)
            }
        }
    }

    private var validationSection: some View {
        GroupBox("Generated APP_SCENE_POLICY & Validation Probes") {
            VStack(alignment: .leading, spacing: 8) {
                let p = controller.policy
                Text(
                    "Policy caps: maxKey=\(p.maxSurfaceKeyBytes)B  maxTitle=\(p.maxWindowTitleBytes)B  "
                        + "maxBadge=\(p.maxAppBadgeBytes)B  flyoutMargin=\(p.flyoutScreenMarginPx)px  "
                        + "anchorGap=\(p.flyoutAnchorGapPx)px  debounce=\(p.trayToggleDebounceMs)ms"
                )
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)

                HStack {
                    Button("Run All \(ValidationProbe.allCases.count) Policy Probes") {
                        _ = controller.runAllValidationProbes()
                    }
                    .buttonStyle(.borderedProminent)
                    if let summary = controller.lastProbeSummary {
                        Text(summary)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                    }
                }

                LazyVGrid(columns: [GridItem(.adaptive(minimum: 155), spacing: 6)], alignment: .leading, spacing: 6) {
                    ForEach(ValidationProbe.allCases) { probe in
                        Button(probe.label) {
                            _ = controller.runValidationProbe(probe)
                        }
                        .font(.caption)
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var eventLogSection: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Live Direct-FFI Event Log (\(controller.events.count))")
                        .font(.headline)
                    Spacer()
                    Button("Clear") {
                        controller.clearEvents()
                    }
                    .disabled(controller.events.isEmpty)
                }
                if controller.events.isEmpty {
                    Text("No events recorded yet.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.events) { entry in
                        Text("#\(entry.id)  \(entry.event.summary)")
                            .font(.caption.monospaced())
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }

    private func capabilityPill(_ title: String, _ supported: Bool) -> some View {
        HStack(spacing: 6) {
            Circle()
                .fill(supported ? Color.green : Color.secondary.opacity(0.4))
                .frame(width: 8, height: 8)
            Text(title)
                .font(.caption)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Color.secondary.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }

    private func presenceButton(_ value: AppPresence) -> some View {
        Button(ShowcasePresets.presenceLabel(value)) {
            controller.setPresence(value)
        }
        .buttonStyle(.bordered)
        .tint(controller.presence == value ? .accentColor : .secondary)
    }
}
