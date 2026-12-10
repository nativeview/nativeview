import Foundation
import NativeViewWidgetsHostApple
import NativeViewWidgetsProviderApple
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif
#if canImport(ActivityKit) && os(iOS)
import ActivityKit
#endif

@main
struct NvWidgetsDemoApp: App {
    init() {
        _ = DemoWidgetBootstrap.ensureInitialized()
        DemoLiveActivitySync.installActionHook()
    }

    var body: some Scene {
        WindowGroup {
            DemoWidgetsGalleryView()
        }
    }
}

/// Coordinates ActivityKit Live Activity lifecycle and synchronizes active Live Activities in place
/// whenever a Lock Screen or Dynamic Island `NvLiveActivityActionIntent` mutates Rust state.
private enum DemoLiveActivitySync {
    #if canImport(ActivityKit) && os(iOS)
    static let liveBridge: any NvLiveActivityBridge = ActivityKitLiveActivityBridge()
    #else
    static let liveBridge: any NvLiveActivityBridge = UnsupportedLiveActivityBridge()
    #endif
    static let eventEmitter = NvWidgetsEventEmitter()

    static func installActionHook() {
        DemoWidgetBootstrap.setOnActionDispatched {
            Task.detached(priority: .userInitiated) {
                await syncActiveCelestialActivitiesFromRust()
                await MainActor.run {
                    NotificationCenter.default.post(
                        name: DemoWidgetBootstrap.didUpdateStateNotification,
                        object: nil
                    )
                }
            }
        }
    }

    static func latestCelestialStateBytes() -> [UInt8] {
        let bridge = DemoWidgetBootstrap.ensureInitialized()
        guard let meta = try? bridge.getTimeline(
            kind: DemoWidgetBootstrap.kindCelestial,
            family: .liveActivityLockScreen
        ),
            let first = meta.entries.first
        else {
            return []
        }
        return first.stateBytes
    }

    static func start(rev: UInt64, stateBytes: [UInt8]) throws -> String {
        let stateB64 = try NvLiveActivityPayload.encodeStateB64(stateBytes)
        let req = LiveActivityStartRequest(
            kind: DemoWidgetBootstrap.kindCelestial,
            instanceId: "celestial-main",
            rev: rev,
            stateBytes: stateBytes,
            staleDateEpochS: nil,
            relevanceScore: 90.0,
            summary: nil
        )
        return try liveBridge.start(req: req, stateB64: stateB64, emitter: eventEmitter)
    }

    static func updateAsync(activityId: String, rev: UInt64, stateBytes: [UInt8]) async throws {
        try await Task.detached(priority: .userInitiated) {
            let stateB64 = try NvLiveActivityPayload.encodeStateB64(stateBytes)
            let req = LiveActivityUpdateRequest(
                activityId: activityId,
                rev: rev,
                stateBytes: stateBytes,
                staleDateEpochS: nil,
                relevanceScore: 90.0,
                summary: nil
            )
            try liveBridge.update(req: req, stateB64: stateB64)
        }.value
    }

    static func endAsync(activityId: String, finalRev: UInt64, stateBytes: [UInt8]) async throws {
        try await Task.detached(priority: .userInitiated) {
            let finalStateB64 = try NvLiveActivityPayload.encodeStateB64(stateBytes)
            let req = LiveActivityEndRequest(
                activityId: activityId,
                finalRev: finalRev,
                finalStateBytes: stateBytes,
                dismissalPolicy: .immediate,
                dismissAfterEpochS: nil,
                summary: nil
            )
            try liveBridge.end(req: req, finalStateB64: finalStateB64)
        }.value
    }

    static func syncActiveCelestialActivitiesFromRust() async {
        #if canImport(ActivityKit) && os(iOS)
        let stateBytes = latestCelestialStateBytes()
        guard !stateBytes.isEmpty,
              let stateB64 = try? NvLiveActivityPayload.encodeStateB64(stateBytes)
        else {
            return
        }
        for activity in Activity<NvLiveActivityAttributes>.activities
        where activity.attributes.kind == DemoWidgetBootstrap.kindCelestial {
            if activity.content.state.stateB64 == stateB64 {
                continue
            }
            let nextRev = max(1, activity.content.state.rev &+ 1)
            let content = ActivityContent(
                state: NvLiveActivityAttributes.ContentState(rev: nextRev, stateB64: stateB64),
                staleDate: nil,
                relevanceScore: 90.0
            )
            await activity.update(content)
        }
        #endif
    }

    static func firstActionDescriptor(in node: NvWidgetNode) -> NvWidgetActionDescriptor? {
        switch node {
        case .empty, .spacer:
            return nil
        case let .vStack(_, _, children, overlays, style),
             let .hStack(_, _, children, overlays, style),
             let .zStack(_, children, overlays, style):
            if let action = style.action {
                return action
            }
            for child in children {
                if let found = firstActionDescriptor(in: child) {
                    return found
                }
            }
            for overlay in overlays {
                if let found = firstActionDescriptor(in: overlay.node) {
                    return found
                }
            }
            return nil
        case let .text(_, _, style),
             let .image(_, style),
             let .separator(_, _, _, style),
             let .leaf(_, style):
            return style.action
        }
    }
}

private struct DemoWidgetsGalleryView: View {
    @State private var darkMode = false
    @State private var revision = 0
    @State private var celestialRev: UInt64 = 1
    @State private var lastCelestialStateBytes: [UInt8] = []
    @State private var activeActivityId: String?
    @State private var liveActivityStatus = "Live Activity idle"
    @State private var scenes: [String: NvWidgetScene] = [:]
    @State private var statusMessage = "Ready"

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    controlsBar
                    liveActivitySection
                    widgetCard(
                        title: "Todos (Medium)",
                        key: "todos-medium",
                        size: CGSize(width: 329, height: 155)
                    )
                    HStack(spacing: 14) {
                        widgetCard(
                            title: "Focus (Small)",
                            key: "focus-small",
                            size: CGSize(width: 155, height: 155)
                        )
                        widgetCard(
                            title: "Status (Small)",
                            key: "status-small",
                            size: CGSize(width: 155, height: 155)
                        )
                    }
                    widgetCard(
                        title: "Status (Medium)",
                        key: "status-medium",
                        size: CGSize(width: 329, height: 155)
                    )
                    Text(statusMessage)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                .padding(16)
            }
            .navigationTitle("NV Widgets Demo")
        }
        .preferredColorScheme(darkMode ? .dark : .light)
        .onAppear {
            DemoLiveActivitySync.installActionHook()
            lastCelestialStateBytes = DemoLiveActivitySync.latestCelestialStateBytes()
            reloadScenes()
        }
        .onChange(of: revision) { _, _ in reloadScenes() }
        .onReceive(NotificationCenter.default.publisher(for: DemoWidgetBootstrap.didUpdateStateNotification)) { _ in
            let latest = DemoLiveActivitySync.latestCelestialStateBytes()
            if latest != lastCelestialStateBytes {
                lastCelestialStateBytes = latest
                celestialRev &+= 1
            }
            reloadScenes()
        }
    }

    private var controlsBar: some View {
        HStack(spacing: 12) {
            Toggle("Dark", isOn: $darkMode)
                .labelsHidden()
            Text(darkMode ? "Dark Mode" : "Light Mode")
                .font(.subheadline.weight(.medium))
            Spacer()
            Button("Refresh") {
                revision += 1
                #if canImport(WidgetKit)
                WidgetCenter.shared.reloadAllTimelines()
                #endif
            }
            .buttonStyle(.borderedProminent)
        }
    }

    private var liveActivitySection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Live Activity (Daytime / Moon)")
                .font(.headline)

            // Dynamic Island Compact pill inline preview
            HStack(spacing: 12) {
                if let leading = scenes["celestial-compact-leading"],
                   let trailing = scenes["celestial-compact-trailing"]
                {
                    HStack(spacing: 18) {
                        NvWidgetRootView(
                            scene: leading,
                            renderInlineContainerBackground: true,
                            animationRev: celestialRev
                        )
                        .frame(width: 44, height: 34)
                        NvWidgetRootView(
                            scene: trailing,
                            renderInlineContainerBackground: true,
                            animationRev: celestialRev
                        )
                        .frame(width: 64, height: 34)
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 3)
                    .background(Color.black, in: Capsule())
                }
                Spacer()
                Text("rev \(celestialRev)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }

            // Lock Screen banner inline preview
            Group {
                if let lockScene = scenes["celestial-lock"] {
                    NvWidgetRootView(
                        scene: lockScene,
                        renderInlineContainerBackground: true,
                        animationRev: celestialRev
                    )
                } else {
                    Text("Loading Live Activity...")
                        .font(.caption)
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 124)
            .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 22, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.18), lineWidth: 1)
            )

            HStack(spacing: 8) {
                Button("Start Live Activity") {
                    startLiveActivity()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                Button("Toggle Daytime / Moon") {
                    toggleCelestialMode()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Button("End Live Activity") {
                    endLiveActivity()
                }
                .buttonStyle(.bordered)
                .tint(.red)
                .controlSize(.small)
                .disabled(activeActivityId == nil)
            }

            Text(liveActivityStatus)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .padding(12)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    @ViewBuilder
    private func widgetCard(title: String, key: String, size: CGSize) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            Group {
                if let scene = scenes[key] {
                    NvWidgetRootView(scene: scene, renderInlineContainerBackground: true)
                } else {
                    Text("Loading...")
                        .font(.caption)
                }
            }
            .frame(width: size.width, height: size.height)
            .clipShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 20, style: .continuous)
                    .strokeBorder(Color.secondary.opacity(0.25), lineWidth: 1)
            )
        }
    }

    private func startLiveActivity() {
        let stateBytes = DemoLiveActivitySync.latestCelestialStateBytes()
        do {
            let id = try DemoLiveActivitySync.start(rev: celestialRev, stateBytes: stateBytes)
            activeActivityId = id
            lastCelestialStateBytes = stateBytes
            liveActivityStatus = "Live Activity active (id: \(id.prefix(8))..., rev \(celestialRev))"
        } catch {
            liveActivityStatus = "Start failed: \(error)"
        }
    }

    private func toggleCelestialMode() {
        let bridge = DemoWidgetBootstrap.ensureInitialized()
        guard let lockScene = scenes["celestial-lock"],
              let action = DemoLiveActivitySync.firstActionDescriptor(in: lockScene.root)
        else {
            liveActivityStatus = "Toggle action not found in celestial scene"
            return
        }
        let payloadBytes: [UInt8] = action.payloadB64.isEmpty
            ? []
            : Array(Data(base64Encoded: action.payloadB64) ?? Data())
        let req = NvWidgetActionRequest(
            actionId: action.actionId,
            schemaHash: action.schemaHash,
            payload: payloadBytes,
            toggleValue: nil,
            nowNs: 0
        )
        do {
            _ = try bridge.dispatchAction(req)
        } catch {
            liveActivityStatus = "Toggle dispatch failed: \(error)"
            return
        }

        celestialRev &+= 1
        let nextRev = celestialRev
        let stateBytes = DemoLiveActivitySync.latestCelestialStateBytes()
        lastCelestialStateBytes = stateBytes
        reloadScenes()

        if let activityId = activeActivityId {
            Task { @MainActor in
                do {
                    try await DemoLiveActivitySync.updateAsync(
                        activityId: activityId,
                        rev: nextRev,
                        stateBytes: stateBytes
                    )
                    liveActivityStatus = "Updated Live Activity (rev \(nextRev))"
                } catch {
                    liveActivityStatus = "Update failed: \(error)"
                }
            }
        } else {
            liveActivityStatus = "Toggled inline preview (rev \(nextRev))"
        }
    }

    private func endLiveActivity() {
        guard let activityId = activeActivityId else { return }
        celestialRev &+= 1
        let finalRev = celestialRev
        let stateBytes = DemoLiveActivitySync.latestCelestialStateBytes()
        Task { @MainActor in
            do {
                try await DemoLiveActivitySync.endAsync(
                    activityId: activityId,
                    finalRev: finalRev,
                    stateBytes: stateBytes
                )
                activeActivityId = nil
                liveActivityStatus = "Ended Live Activity"
            } catch {
                liveActivityStatus = "End failed: \(error)"
            }
        }
    }

    private func reloadScenes() {
        let bridge = DemoWidgetBootstrap.ensureInitialized()
        let builder = NvWidgetTimelineBatchBuilder(bridge: bridge)
        var next: [String: NvWidgetScene] = [:]
        let specs: [(String, String, NvWidgetFamily)] = [
            ("celestial-lock", DemoWidgetBootstrap.kindCelestial, .liveActivityLockScreen),
            ("celestial-compact-leading", DemoWidgetBootstrap.kindCelestial, .liveActivityDynamicIslandCompactLeading),
            ("celestial-compact-trailing", DemoWidgetBootstrap.kindCelestial, .liveActivityDynamicIslandCompactTrailing),
            ("todos-medium", DemoWidgetBootstrap.kindTodos, .systemMedium),
            ("focus-small", DemoWidgetBootstrap.kindFocus, .systemSmall),
            ("status-small", DemoWidgetBootstrap.kindStatus, .systemSmall),
            ("status-medium", DemoWidgetBootstrap.kindStatus, .systemMedium),
        ]
        var rendered = 0
        for (key, kind, family) in specs {
            if let tl = try? builder.buildTimeline(kind: kind, family: family),
               let first = tl.entries.first {
                next[key] = first.scene
                rendered += 1
            }
        }
        scenes = next
        statusMessage = "Rendered \(rendered)/\(specs.count) Rust scenes (rev \(revision), celestial rev \(celestialRev))"
    }
}
