import AppIntents
import Foundation
import NveWidgetsProviderApple
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif

struct NveWidgetsDemoAppIntentsPackage: AppIntentsPackage {
    static var includedPackages: [any AppIntentsPackage.Type] {
        [NveWidgetsAppIntentsPackage.self]
    }
}

@main
struct NveWidgetsDemoApp: App {
    init() {
        _ = DemoWidgetBootstrap.ensureInitialized()
    }

    var body: some Scene {
        WindowGroup {
            DemoWidgetsGalleryView()
        }
    }
}

private struct DemoWidgetsGalleryView: View {
    @State private var darkMode = false
    @State private var revision = 0
    @State private var scenes: [String: NveWidgetScene] = [:]
    @State private var statusMessage = "Ready"

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    controlsBar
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
            .navigationTitle("NVE Widgets Demo")
        }
        .preferredColorScheme(darkMode ? .dark : .light)
        .onAppear { reloadScenes() }
        .onChange(of: revision) { _, _ in reloadScenes() }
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

    @ViewBuilder
    private func widgetCard(title: String, key: String, size: CGSize) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            Group {
                if let scene = scenes[key] {
                    NveWidgetRootView(scene: scene, renderInlineContainerBackground: true)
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

    private func reloadScenes() {
        let bridge = DemoWidgetBootstrap.ensureInitialized()
        let builder = NveWidgetTimelineBatchBuilder(bridge: bridge)
        var next: [String: NveWidgetScene] = [:]
        let specs: [(String, String, NveWidgetFamily)] = [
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
        statusMessage = "Rendered \(rendered)/\(specs.count) Rust Dioxus widget scenes (rev \(revision))"
    }
}
