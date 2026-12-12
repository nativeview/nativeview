import Foundation
import NativeViewHost
#if canImport(WidgetKit)
import WidgetKit
#endif

/// Platform-neutral lowered timeline entry produced synchronously inside one `NvWidgetBatch`.
public struct NvWidgetLoweredEntry: Equatable, Sendable {
    public let effectiveEpochS: Int64
    public let relevanceScore: Float
    public let scene: NvWidgetScene

    public init(effectiveEpochS: Int64, relevanceScore: Float, scene: NvWidgetScene) {
        self.effectiveEpochS = effectiveEpochS
        self.relevanceScore = relevanceScore
        self.scene = scene
    }

    public var date: Date {
        Date(timeIntervalSince1970: Double(effectiveEpochS))
    }
}

/// Complete lowered timeline batch result (all scenes eagerly lowered; `NvWidgetBatch` already closed).
public struct NvWidgetLoweredTimeline: Equatable, Sendable {
    public let entries: [NvWidgetLoweredEntry]
    public let reloadPolicy: NvWidgetReloadPolicy

    public init(entries: [NvWidgetLoweredEntry], reloadPolicy: NvWidgetReloadPolicy) {
        self.entries = entries
        self.reloadPolicy = reloadPolicy
    }
}

/// Synchronous, single-thread timeline batch builder (`batchBegin` -> eager lower per entry -> `batchEnd`).
///
/// Guarantees `0` idle `.appex` RSS because the `!Send` Rust `NvWidgetBatch` is always opened,
/// rendered across all entries, eagerly lowered into `Sendable` `NvWidgetScene`s, and destroyed
/// on the exact same thread before returning.
public struct NvWidgetTimelineBatchBuilder: Sendable {
    public let bridge: NvWidgetCBridge
    public let lowerer: NvWidgetSceneLowerer

    public init(
        bridge: NvWidgetCBridge,
        lowerer: NvWidgetSceneLowerer = NvWidgetSceneLowerer()
    ) {
        self.bridge = bridge
        self.lowerer = lowerer
    }

    /// Computes timeline metadata and eagerly lowers every entry inside one scoped `NvWidgetBatch`.
    public func buildTimeline(
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8] = []
    ) throws -> NvWidgetLoweredTimeline {
        let meta = try bridge.getTimeline(kind: kind, family: family, config: config)
        guard !meta.entries.isEmpty else {
            return NvWidgetLoweredTimeline(entries: [], reloadPolicy: meta.reloadPolicy)
        }
        let entries: [NvWidgetLoweredEntry] = try bridge.withBatch(
            kind: kind,
            family: family,
            config: config
        ) { batch in
            var out: [NvWidgetLoweredEntry] = []
            out.reserveCapacity(meta.entries.count)
            for item in meta.entries {
                var scene = try batch.renderEntry(
                    effectiveEpochS: item.effectiveEpochS,
                    stateBytes: item.stateBytes
                ) { reader, resources in
                    lowerer.lower(reader: reader, family: family, resources: resources)
                }
                scene.effectiveEpochS = item.effectiveEpochS
                out.append(NvWidgetLoweredEntry(
                    effectiveEpochS: item.effectiveEpochS,
                    relevanceScore: item.relevanceScore,
                    scene: scene
                ))
            }
            return out
        }
        return NvWidgetLoweredTimeline(entries: entries, reloadPolicy: meta.reloadPolicy)
    }

    /// Renders a single snapshot/placeholder entry inside a scoped `NvWidgetBatch`.
    public func buildSingleEntry(
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8] = [],
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateBytes: [UInt8] = []
    ) throws -> NvWidgetLoweredEntry {
        var scene = try bridge.withBatch(kind: kind, family: family, config: config) { batch in
            try batch.renderEntry(effectiveEpochS: effectiveEpochS, stateBytes: stateBytes) { reader, resources in
                lowerer.lower(reader: reader, family: family, resources: resources)
            }
        }
        scene.effectiveEpochS = effectiveEpochS
        return NvWidgetLoweredEntry(
            effectiveEpochS: effectiveEpochS,
            relevanceScore: 0,
            scene: scene
        )
    }
}

#if canImport(WidgetKit)
/// Concrete WidgetKit `TimelineEntry` holding an eagerly lowered `Sendable` `NvWidgetScene`.
@available(iOS 17, macOS 14, watchOS 10, visionOS 26.0, *)
public struct NvWidgetTimelineEntry: TimelineEntry, Sendable {
    public let date: Date
    public let relevanceScore: Float
    public let scene: NvWidgetScene

    public var relevance: TimelineEntryRelevance? {
        relevanceScore > 0 ? TimelineEntryRelevance(score: relevanceScore) : nil
    }

    public init(
        date: Date,
        relevanceScore: Float = 0,
        scene: NvWidgetScene
    ) {
        self.date = date
        self.relevanceScore = relevanceScore
        self.scene = scene
    }

    public init(lowered: NvWidgetLoweredEntry) {
        self.init(
            date: lowered.date,
            relevanceScore: lowered.relevanceScore,
            scene: lowered.scene
        )
    }
}

#if canImport(AppIntents)
/// Generic WidgetKit `AppIntentTimelineProvider` backed by `NvWidgetTimelineBatchBuilder`.
///
/// Uses a dedicated synchronous render closure per call so `batchBegin` -> `batchRender*` ->
/// `batchEnd` executes strictly on one OS thread with zero cross-thread hops and zero idle RSS.
@available(iOS 17, macOS 14, watchOS 10, visionOS 26.0, *)
public struct NvWidgetTimelineProvider: AppIntentTimelineProvider, Sendable {
    public typealias Entry = NvWidgetTimelineEntry
    public typealias Intent = NvWidgetEntityConfigIntent

    public let kind: String
    public let runtime: NvWidgetProviderRuntime

    public init(kind: String, runtime: NvWidgetProviderRuntime = .shared) {
        self.kind = kind
        self.runtime = runtime
    }

    public func placeholder(in context: Context) -> Entry {
        let family = Self.mapFamily(context.family)
        let nowS = Int64(Date().timeIntervalSince1970)
        if let bridge = runtime.currentBridge(),
           let entry = try? NvWidgetTimelineBatchBuilder(
               bridge: bridge,
               lowerer: runtime.currentLowerer()
           ).buildSingleEntry(kind: kind, family: family, effectiveEpochS: nowS)
        {
            return Entry(lowered: entry)
        }
        return Entry(date: Date(), scene: NvWidgetScene(family: family, root: .empty))
    }

    public func snapshot(for configuration: Intent, in context: Context) async -> Entry {
        let family = Self.mapFamily(context.family)
        let configBytes = configuration.encodedConfigBytes
        let nowS = Int64(Date().timeIntervalSince1970)
        guard let bridge = runtime.currentBridge() else {
            return Entry(date: Date(), scene: NvWidgetScene(family: family, root: .empty))
        }
        let lowerer = runtime.currentLowerer()
        let kindCopy = kind
        // Run synchronously inside one Task body without suspending between `batchBegin` and `batchEnd`.
        let lowered = try? Self.renderSingleSynchronously(
            bridge: bridge,
            lowerer: lowerer,
            kind: kindCopy,
            family: family,
            config: configBytes,
            effectiveEpochS: nowS
        )
        if let lowered {
            return Entry(lowered: lowered)
        }
        return Entry(date: Date(), scene: NvWidgetScene(family: family, root: .empty))
    }

    public func timeline(for configuration: Intent, in context: Context) async -> Timeline<Entry> {
        let family = Self.mapFamily(context.family)
        let configBytes = configuration.encodedConfigBytes
        guard let bridge = runtime.currentBridge() else {
            let empty = Entry(date: Date(), scene: NvWidgetScene(family: family, root: .empty))
            return Timeline(entries: [empty], policy: .atEnd)
        }
        let lowerer = runtime.currentLowerer()
        let kindCopy = kind
        do {
            let built = try Self.renderTimelineSynchronously(
                bridge: bridge,
                lowerer: lowerer,
                kind: kindCopy,
                family: family,
                config: configBytes
            )
            let entries = built.entries.map(Entry.init(lowered:))
            return Timeline(entries: entries, policy: Self.mapReloadPolicy(built.reloadPolicy))
        } catch {
            let fallback = Entry(date: Date(), scene: NvWidgetScene(family: family, root: .empty))
            return Timeline(entries: [fallback], policy: .atEnd)
        }
    }

    #if os(watchOS)
    public func recommendations() -> [AppIntentRecommendation<Intent>] {
        []
    }
    #endif

    /// Synchronous helper ensuring Swift Concurrency never suspends mid-batch.
    private static func renderTimelineSynchronously(
        bridge: NvWidgetCBridge,
        lowerer: NvWidgetSceneLowerer,
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8]
    ) throws -> NvWidgetLoweredTimeline {
        try NvWidgetTimelineBatchBuilder(bridge: bridge, lowerer: lowerer)
            .buildTimeline(kind: kind, family: family, config: config)
    }

    private static func renderSingleSynchronously(
        bridge: NvWidgetCBridge,
        lowerer: NvWidgetSceneLowerer,
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8],
        effectiveEpochS: Int64
    ) throws -> NvWidgetLoweredEntry {
        try NvWidgetTimelineBatchBuilder(bridge: bridge, lowerer: lowerer)
            .buildSingleEntry(kind: kind, family: family, config: config, effectiveEpochS: effectiveEpochS)
    }

    public static func mapFamily(_ family: WidgetFamily) -> NvWidgetFamily {
        switch family {
        case .systemSmall: return .systemSmall
        case .systemMedium: return .systemMedium
        case .systemLarge: return .systemLarge
        case .systemExtraLarge: return .systemExtraLarge
        case .accessoryCircular: return .accessoryCircular
        case .accessoryRectangular: return .accessoryRectangular
        #if !os(visionOS)
        case .accessoryInline: return .accessoryInline
        #endif
        default: return .systemExtraLarge
        }
    }

    public static func mapReloadPolicy(_ policy: NvWidgetReloadPolicy) -> TimelineReloadPolicy {
        switch policy {
        case .atEnd:
            return .atEnd
        case .afterEpochS(let epochS):
            return .after(Date(timeIntervalSince1970: Double(epochS)))
        case .never:
            return .never
        }
    }
}
#endif
#endif
