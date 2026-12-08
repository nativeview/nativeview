import NativeViewDesktopMenuApple
import SwiftUI

public struct DesktopMenuShowcaseView: View {
    @ObservedObject private var controller: DesktopMenuShowcaseController

    public init(controller: DesktopMenuShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                capabilitiesSection
                appMenuSection
                contextAndValidationSection
                traySection
                eventLogSection
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("NativeView Desktop Menu — macOS Showcase")
                    .font(.title2.bold())
                Spacer()
                Text(controller.applyToNSApp ? "Live NSApp Menu" : "Isolated Test Host")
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
        GroupBox("Capabilities (NvDesktopMenuAppleHost)") {
            let caps = controller.capabilities
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 170), spacing: 8)], alignment: .leading, spacing: 8) {
                capabilityPill("App Menu Bar", caps.hasAppMenuBar)
                capabilityPill("Window Menu Bar", caps.hasWindowMenuBar)
                capabilityPill("Native Context Menu", caps.hasNativeContextMenu)
                capabilityPill("System Tray", caps.hasSystemTray)
                capabilityPill("Tray Title", caps.hasTrayTitle)
                capabilityPill("Tray Anchor Rect", caps.hasTrayAnchorRect)
                capabilityPill("Tray Split Clicks", caps.hasTraySplitClicks)
            }
            .padding(.top, 4)
        }
    }

    private var appMenuSection: some View {
        GroupBox("App Menu Bar (setAppMenu + O(1) updateItem)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    Button(controller.appMenuInstalled ? "Reinstall App Menu" : "Install App Menu") {
                        controller.installAppMenu()
                    }
                    .buttonStyle(.borderedProminent)

                    Button("Toggle Auto Save (\(controller.autoSaveChecked ? "On" : "Off"))") {
                        controller.toggleAutoSave()
                    }

                    Button("Toggle Export (\(controller.exportEnabled ? "Enabled" : "Disabled"))") {
                        controller.toggleExportEnabled()
                    }

                    Button("Toggle Save* (\(controller.dirtySaveLabel ? "Dirty" : "Clean"))") {
                        controller.toggleDirtySaveLabel()
                    }
                }
                HStack(spacing: 8) {
                    Text("Radio Zoom Group:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    zoomButton("100%", id: ShowcaseMenuIDs.zoom100Item)
                    zoomButton("125%", id: ShowcaseMenuIDs.zoom125Item)
                    zoomButton("150%", id: ShowcaseMenuIDs.zoom150Item)
                }
            }
            .padding(.top, 4)
        }
    }

    private var contextAndValidationSection: some View {
        GroupBox("Context Menu & Contract Validation") {
            HStack(spacing: 10) {
                Button("Show Context Menu") {
                    controller.openContextMenu()
                }
                Button("Probe Embedded-NUL Label") {
                    controller.probeInvalidNulLabel()
                }
                Button("Probe Embedded-NUL Tray Patch") {
                    controller.probeInvalidTrayPatch()
                }
            }
            .padding(.top, 4)
        }
    }

    private var traySection: some View {
        GroupBox("System Tray / NSStatusItem (Retina 1x+2x + Anchor Rect)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    Button(controller.trayInstalled ? "Reinstall (Split Click)" : "Install Tray (Split Click)") {
                        controller.installTrayIcon(menuOnLeftClick: false)
                    }
                    .buttonStyle(.borderedProminent)

                    Button("Install (Menu on Left Click)") {
                        controller.installTrayIcon(menuOnLeftClick: true)
                    }

                    Button("Bump Badge (\(controller.trayTitle))") {
                        controller.bumpTrayBadge()
                    }
                    .disabled(!controller.trayInstalled)

                    Button(controller.trayVisible ? "Hide Tray" : "Show Tray") {
                        controller.toggleTrayVisibility()
                    }
                    .disabled(!controller.trayInstalled)

                    Button("Query Anchor") {
                        controller.refreshTrayAnchor()
                    }
                    .disabled(!controller.trayInstalled)

                    Button("Remove Tray", role: .destructive) {
                        controller.removeTrayIcon()
                    }
                    .disabled(!controller.trayInstalled)
                }
                if let anchor = controller.trayAnchor {
                    Text(
                        "Anchor: x=\(Int(anchor.x)), y=\(Int(anchor.y)), "
                            + "w=\(Int(anchor.width)), h=\(Int(anchor.height)), "
                            + "scale=\(String(format: "%.1f", anchor.scaleFactor)), "
                            + "display=\(anchor.displayId), exact=\(anchor.isExact)"
                    )
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                } else {
                    Text(controller.trayInstalled ? "Anchor: unavailable (tray hidden or off-screen)" : "Tray not installed")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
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
                    Text("No events recorded yet. Trigger menu actions, context menus, or tray clicks.")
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

    private func zoomButton(_ title: String, id: UInt32) -> some View {
        Button(title) {
            controller.selectZoom(id)
        }
        .buttonStyle(.bordered)
        .tint(controller.selectedZoomId == id ? .accentColor : .secondary)
    }
}
