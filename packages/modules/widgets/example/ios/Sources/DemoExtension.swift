import AppIntents
import NativeViewWidgetsProviderApple
import SwiftUI
import WidgetKit

/// Declares `NvWidgetsAppIntentsPackage` so `appintentsmetadataprocessor` includes
/// `NvWidgetActionIntent`, `NvLiveActivityActionIntent`, `NvWidgetOpenAppActionIntent`,
/// and `NvWidgetEntityConfigIntent` in this `.appex` bundle's `Metadata.appintents`.
struct NvWidgetsDemoExtensionAppIntentsPackage: AppIntentsPackage {
    static var includedPackages: [any AppIntentsPackage.Type] {
        [NvWidgetsAppIntentsPackage.self]
    }
}

@main
struct NvWidgetsDemoBundle: WidgetBundle {
    init() {
        _ = DemoWidgetBootstrap.ensureInitialized()
    }

    var body: some Widget {
        NvTodosDemoWidget()
        NvFocusDemoWidget()
        NvStatusDemoWidget()
        #if canImport(ActivityKit) && os(iOS)
        NvLiveActivityWidget()
        #endif
    }
}

private struct NvTodosDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindTodos,
            intent: NvWidgetEntityConfigIntent.self,
            provider: NvWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindTodos)
        ) { entry in
            NvWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NV Tasks")
        .description("Interactive task checklist powered by NV widgets.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular])
        .contentMarginsDisabled()
    }
}

private struct NvFocusDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindFocus,
            intent: NvWidgetEntityConfigIntent.self,
            provider: NvWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindFocus)
        ) { entry in
            NvWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NV Deep Focus")
        .description("Live countdown timer using native DateText, Progress, and SVG.")
        .supportedFamilies([
            .systemSmall,
            .systemMedium,
            .accessoryCircular,
            .accessoryRectangular,
            .accessoryInline,
        ])
        .contentMarginsDisabled()
    }
}

private struct NvStatusDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindStatus,
            intent: NvWidgetEntityConfigIntent.self,
            provider: NvWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindStatus)
        ) { entry in
            NvWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NV Status")
        .description("System status gauges powered by NV Gauge and SVG primitives.")
        .supportedFamilies([.systemSmall, .systemMedium])
        .contentMarginsDisabled()
    }
}
