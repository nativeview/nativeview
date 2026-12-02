import AppIntents
import NveWidgetsProviderApple
import SwiftUI
import WidgetKit

/// Declares `NveWidgetsAppIntentsPackage` so `appintentsmetadataprocessor` includes
/// `NveWidgetActionIntent`, `NveWidgetOpenAppActionIntent`, and `NveWidgetEntityConfigIntent`
/// in this `.appex` bundle's `Metadata.appintents`.
struct NveWidgetsDemoExtensionAppIntentsPackage: AppIntentsPackage {
    static var includedPackages: [any AppIntentsPackage.Type] {
        [NveWidgetsAppIntentsPackage.self]
    }
}

@main
struct NveWidgetsDemoBundle: WidgetBundle {
    init() {
        _ = DemoWidgetBootstrap.ensureInitialized()
    }

    var body: some Widget {
        NveTodosDemoWidget()
        NveFocusDemoWidget()
        NveStatusDemoWidget()
    }
}

private struct NveTodosDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindTodos,
            intent: NveWidgetEntityConfigIntent.self,
            provider: NveWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindTodos)
        ) { entry in
            NveWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NVE Tasks")
        .description("Interactive task checklist powered by NVE Dioxus widgets.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular])
        .contentMarginsDisabled()
    }
}

private struct NveFocusDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindFocus,
            intent: NveWidgetEntityConfigIntent.self,
            provider: NveWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindFocus)
        ) { entry in
            NveWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NVE Deep Focus")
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

private struct NveStatusDemoWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(
            kind: DemoWidgetBootstrap.kindStatus,
            intent: NveWidgetEntityConfigIntent.self,
            provider: NveWidgetTimelineProvider(kind: DemoWidgetBootstrap.kindStatus)
        ) { entry in
            NveWidgetRootView(scene: entry.scene)
        }
        .configurationDisplayName("NVE Status")
        .description("System status gauges powered by NVE Gauge and SVG primitives.")
        .supportedFamilies([.systemSmall, .systemMedium])
        .contentMarginsDisabled()
    }
}
