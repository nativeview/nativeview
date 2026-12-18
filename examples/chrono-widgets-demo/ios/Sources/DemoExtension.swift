import AppIntents
import NativeViewWidgetsChronoExperimentalApple
import SwiftUI
import WidgetKit

/// Declares `NvChronoExperimentalAppIntentsPackage` so `appintentsmetadataprocessor` embeds
/// `NvChronoActionIntent` in this `.appex` bundle's `Metadata.appintents`.
struct NvChronoDemoExtensionAppIntentsPackage: AppIntentsPackage {
    static var includedPackages: [any AppIntentsPackage.Type] {
        [NvChronoExperimentalAppIntentsPackage.self]
    }
}

struct ChronoEmptyEntry: TimelineEntry {
    let date: Date
}

struct ChronoEmptyProvider: TimelineProvider {
    func placeholder(in context: Context) -> ChronoEmptyEntry {
        ChronoEmptyEntry(date: Date())
    }

    func getSnapshot(in context: Context, completion: @escaping (ChronoEmptyEntry) -> Void) {
        completion(ChronoEmptyEntry(date: Date()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<ChronoEmptyEntry>) -> Void) {
        // Zero timeline reloads needed: continuous 60/120fps animations run natively inside
        // SpringBoard's `_ArchivedViewHost` via `DisplayList.Effect.animation` (tag 11).
        completion(Timeline(entries: [ChronoEmptyEntry(date: Date())], policy: .never))
    }
}

@main
struct NvChronoWidgetsDemoBundle: WidgetBundle {
    init() {
        _ = ChronoDemoBootstrap.ensureInstalled()
    }

    var body: some Widget {
        HoloStudioWidget()
        LiveGlassWidget()
        MetaballsWidget()
    }
}

private struct HoloStudioWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: ChronoDemoBootstrap.kindHolo, provider: ChronoEmptyProvider()) { _ in
            NvChronoEmptyShellView()
        }
        .configurationDisplayName("NV Holo Studio")
        .description("Full NativeView Flexbox + CATransform3D m34 + 120fps animations + interactive tabs.")
        .supportedFamilies([.systemMedium])
        .contentMarginsDisabled()
    }
}

private struct LiveGlassWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: ChronoDemoBootstrap.kindGlass, provider: ChronoEmptyProvider()) { _ in
            NvChronoEmptyShellView()
        }
        .configurationDisplayName("NV Live Glass")
        .description("Live CABackdropLayer refraction + VariableBlurStyle over drifting orbs.")
        .supportedFamilies([.systemSmall])
        .contentMarginsDisabled()
    }
}

private struct MetaballsWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: ChronoDemoBootstrap.kindMetaballs, provider: ChronoEmptyProvider()) { _ in
            NvChronoEmptyShellView()
        }
        .configurationDisplayName("NV Liquid Metaballs")
        .description("CompositingGroup + Gaussian blur + alphaThreshold real-time metaballs.")
        .supportedFamilies([.systemSmall])
        .contentMarginsDisabled()
    }
}
