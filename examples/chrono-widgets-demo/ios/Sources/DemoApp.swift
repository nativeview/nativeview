import NativeViewWidgetsChronoExperimentalApple
import SwiftUI
import WidgetKit

@main
struct NvChronoWidgetsDemoApp: App {
    init() {
        _ = ChronoDemoBootstrap.ensureInstalled()
    }

    var body: some Scene {
        WindowGroup {
            ChronoControlPanelView()
        }
    }
}

private struct ChronoControlPanelView: View {
    @State private var mode: ChronoDeliveryMode = ChronoDemoBootstrap.currentMode()
    @State private var serverURL: String = ChronoDemoBootstrap.currentServerURLString()
    @State private var stateText: String = ChronoDemoBootstrap.readStateText()
    @State private var statusLine: String = "Ready — add NV Holo Studio, NV Live Glass, and NV Liquid Metaballs to Home Screen."

    var body: some View {
        NavigationStack {
            Form {
                Section("Archive Delivery Mode") {
                    Picker("Compiler Mode", selection: $mode) {
                        ForEach(ChronoDeliveryMode.allCases, id: \.self) { m in
                            Text(m.label).tag(m)
                        }
                    }
                    .pickerStyle(.segmented)
                    .onChange(of: mode) { _, next in
                        ChronoDemoBootstrap.setMode(next)
                        WidgetCenter.shared.reloadAllTimelines()
                        statusLine = "Switched to \(next.label) and requested timeline reload."
                    }

                    if mode == .serverStreaming {
                        TextField("Streaming Server URL", text: $serverURL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .onSubmit {
                                ChronoDemoBootstrap.setServerURLString(serverURL)
                                WidgetCenter.shared.reloadAllTimelines()
                            }
                    }
                }

                Section("Interactive State") {
                    Text(stateText)
                        .font(.system(.footnote, design: .monospaced))
                    HStack {
                        Button("Mint Edition +1") {
                            trigger("mint_edition", "1")
                        }
                        .buttonStyle(.borderedProminent)
                        Button("Toggle Pass/Metrics") {
                            trigger("switch_tab", "toggle")
                        }
                        .buttonStyle(.bordered)
                    }
                    HStack {
                        Button("Refract +1") {
                            trigger("cycle_refract", "next")
                        }
                        .buttonStyle(.bordered)
                        Button("Metaball +1") {
                            trigger("cycle_metaball", "next")
                        }
                        .buttonStyle(.bordered)
                    }
                }

                Section("WidgetKit Actions") {
                    Button("Reload All Timelines") {
                        ChronoDemoBootstrap.setServerURLString(serverURL)
                        WidgetCenter.shared.reloadAllTimelines()
                        stateText = ChronoDemoBootstrap.readStateText()
                        statusLine = "Reloaded timelines (\(mode.label))."
                    }
                    Text(statusLine)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
            .navigationTitle("NV Chrono Widgets")
        }
    }

    private func trigger(_ actionId: String, _ payload: String) {
        Task {
            await ChronoDemoBootstrap.dispatchAction(actionId: actionId, payload: payload)
            if let kind = ChronoDemoBootstrap.reloadKind(for: actionId) {
                WidgetCenter.shared.reloadTimelines(ofKind: kind)
            } else {
                WidgetCenter.shared.reloadAllTimelines()
            }
            await MainActor.run {
                stateText = ChronoDemoBootstrap.readStateText()
                statusLine = "Dispatched \(actionId) (\(mode.label))."
            }
        }
    }
}
