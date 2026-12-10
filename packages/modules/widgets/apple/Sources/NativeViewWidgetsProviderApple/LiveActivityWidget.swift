import Foundation
import NativeViewHost
@_exported import NativeViewWidgetsSharedApple

/// Complete eagerly lowered Live Activity snapshot covering Lock Screen + all 7 Dynamic Island
/// regions for one content revision (`rev`).
public struct NvLiveActivitySnapshot: Equatable, Sendable {
    public let kind: String
    public let instanceId: String
    public let rev: UInt64
    public let lockScreen: NvWidgetScene
    public let compactLeading: NvWidgetScene
    public let compactTrailing: NvWidgetScene
    public let minimal: NvWidgetScene
    public let expandedLeading: NvWidgetScene
    public let expandedTrailing: NvWidgetScene
    public let expandedCenter: NvWidgetScene
    public let expandedBottom: NvWidgetScene

    public init(
        kind: String,
        instanceId: String,
        rev: UInt64,
        lockScreen: NvWidgetScene,
        compactLeading: NvWidgetScene,
        compactTrailing: NvWidgetScene,
        minimal: NvWidgetScene,
        expandedLeading: NvWidgetScene,
        expandedTrailing: NvWidgetScene,
        expandedCenter: NvWidgetScene,
        expandedBottom: NvWidgetScene
    ) {
        self.kind = kind
        self.instanceId = instanceId
        self.rev = rev
        self.lockScreen = lockScreen
        self.compactLeading = compactLeading
        self.compactTrailing = compactTrailing
        self.minimal = minimal
        self.expandedLeading = expandedLeading
        self.expandedTrailing = expandedTrailing
        self.expandedCenter = expandedCenter
        self.expandedBottom = expandedBottom
    }

    /// Empty fallback snapshot for every Live Activity region.
    public static func empty(kind: String, instanceId: String, rev: UInt64) -> NvLiveActivitySnapshot {
        NvLiveActivitySnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            lockScreen: NvWidgetScene(family: .liveActivityLockScreen, root: .empty),
            compactLeading: NvWidgetScene(family: .liveActivityDynamicIslandCompactLeading, root: .empty),
            compactTrailing: NvWidgetScene(family: .liveActivityDynamicIslandCompactTrailing, root: .empty),
            minimal: NvWidgetScene(family: .liveActivityDynamicIslandMinimal, root: .empty),
            expandedLeading: NvWidgetScene(family: .liveActivityDynamicIslandExpandedLeading, root: .empty),
            expandedTrailing: NvWidgetScene(family: .liveActivityDynamicIslandExpandedTrailing, root: .empty),
            expandedCenter: NvWidgetScene(family: .liveActivityDynamicIslandExpandedCenter, root: .empty),
            expandedBottom: NvWidgetScene(family: .liveActivityDynamicIslandExpandedBottom, root: .empty)
        )
    }

    /// Returns the lowered scene for a Live Activity region family, or `nil` for non-Live-Activity families.
    public func scene(for family: NvWidgetFamily) -> NvWidgetScene? {
        switch family {
        case .liveActivityLockScreen: return lockScreen
        case .liveActivityDynamicIslandCompactLeading: return compactLeading
        case .liveActivityDynamicIslandCompactTrailing: return compactTrailing
        case .liveActivityDynamicIslandMinimal: return minimal
        case .liveActivityDynamicIslandExpandedLeading: return expandedLeading
        case .liveActivityDynamicIslandExpandedTrailing: return expandedTrailing
        case .liveActivityDynamicIslandExpandedCenter: return expandedCenter
        case .liveActivityDynamicIslandExpandedBottom: return expandedBottom
        default: return nil
        }
    }

    /// First explicit deep-link URL attached to the Lock Screen or Dynamic Island regions.
    public var widgetURL: URL? {
        lockScreen.widgetURL
            ?? expandedBottom.widgetURL
            ?? expandedCenter.widgetURL
            ?? expandedLeading.widgetURL
            ?? expandedTrailing.widgetURL
            ?? compactLeading.widgetURL
            ?? compactTrailing.widgetURL
            ?? minimal.widgetURL
    }
}

extension NvWidgetTimelineBatchBuilder {
    /// Renders all 8 Live Activity regions (Lock Screen + 7 Dynamic Island slots) synchronously
    /// using scoped single-thread batches.
    ///
    /// Regions for which the Rust producer returns `WidgetError::UnsupportedFamily`
    /// (`NvWidgetRuntimeStatus.unsupported`) degrade cleanly to an empty scene so producers only
    /// need to implement the slots they populate.
    public func buildLiveActivitySnapshot(
        kind: String,
        instanceId: String = "",
        rev: UInt64 = 0,
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateBytes: [UInt8]
    ) throws -> NvLiveActivitySnapshot {
        let resolvedConfig = config ?? Array(instanceId.utf8)

        func renderRegion(_ family: NvWidgetFamily) throws -> NvWidgetScene {
            do {
                return try buildSingleEntry(
                    kind: kind,
                    family: family,
                    config: resolvedConfig,
                    effectiveEpochS: effectiveEpochS,
                    stateBytes: stateBytes
                ).scene
            } catch NvWidgetBridgeError.status(.unsupported) {
                return NvWidgetScene(family: family, root: .empty, effectiveEpochS: effectiveEpochS)
            }
        }

        return NvLiveActivitySnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            lockScreen: try renderRegion(.liveActivityLockScreen),
            compactLeading: try renderRegion(.liveActivityDynamicIslandCompactLeading),
            compactTrailing: try renderRegion(.liveActivityDynamicIslandCompactTrailing),
            minimal: try renderRegion(.liveActivityDynamicIslandMinimal),
            expandedLeading: try renderRegion(.liveActivityDynamicIslandExpandedLeading),
            expandedTrailing: try renderRegion(.liveActivityDynamicIslandExpandedTrailing),
            expandedCenter: try renderRegion(.liveActivityDynamicIslandExpandedCenter),
            expandedBottom: try renderRegion(.liveActivityDynamicIslandExpandedBottom)
        )
    }

    /// Decodes a Base64-encoded Live Activity `stateB64` string (rejecting invalid Base64 or
    /// payloads exceeding `NvLiveActivityPayload.maxStateBytes`) and renders all 8 Live Activity regions.
    public func buildLiveActivitySnapshot(
        kind: String,
        instanceId: String = "",
        rev: UInt64 = 0,
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateB64: String
    ) throws -> NvLiveActivitySnapshot {
        guard let stateBytes = NvLiveActivityPayload.decodeStateB64(stateB64) else {
            throw NvWidgetBridgeError.status(.invalidArg)
        }
        return try buildLiveActivitySnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            config: config,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
    }
}

#if canImport(WidgetKit) && canImport(ActivityKit) && os(iOS)
import ActivityKit
import SwiftUI
import WidgetKit

/// Generic WidgetKit `ActivityConfiguration` rendering all 8 Live Activity surfaces
/// (Lock Screen banner + Dynamic Island compact/minimal/expanded regions) from Rust `NvWidgetBatch`.
@available(iOS 17, *)
public struct NvLiveActivityWidget: Widget {
    public let runtime: NvWidgetProviderRuntime

    public init() {
        self.runtime = .shared
    }

    public init(runtime: NvWidgetProviderRuntime) {
        self.runtime = runtime
    }

    public var body: some WidgetConfiguration {
        ActivityConfiguration(for: NvLiveActivityAttributes.self) { context in
            let snapshot = Self.renderSnapshot(
                attributes: context.attributes,
                state: context.state,
                runtime: runtime
            )
            NvWidgetRootView(
                scene: snapshot.lockScreen,
                animationRev: context.state.rev
            )
            .activityBackgroundTint(Self.backgroundTint(for: snapshot.lockScreen))
        } dynamicIsland: { context in
            let snapshot = Self.renderSnapshot(
                attributes: context.attributes,
                state: context.state,
                runtime: runtime
            )
            let rev = context.state.rev
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    NvWidgetRootView(scene: snapshot.expandedLeading, animationRev: rev)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    NvWidgetRootView(scene: snapshot.expandedTrailing, animationRev: rev)
                }
                DynamicIslandExpandedRegion(.center) {
                    NvWidgetRootView(scene: snapshot.expandedCenter, animationRev: rev)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    NvWidgetRootView(scene: snapshot.expandedBottom, animationRev: rev)
                }
            } compactLeading: {
                NvWidgetRootView(scene: snapshot.compactLeading, animationRev: rev)
            } compactTrailing: {
                NvWidgetRootView(scene: snapshot.compactTrailing, animationRev: rev)
            } minimal: {
                NvWidgetRootView(scene: snapshot.minimal, animationRev: rev)
            }
            .widgetURL(snapshot.widgetURL)
        }
    }

    private static func renderSnapshot(
        attributes: NvLiveActivityAttributes,
        state: NvLiveActivityAttributes.ContentState,
        runtime: NvWidgetProviderRuntime
    ) -> NvLiveActivitySnapshot {
        guard let bridge = runtime.currentBridge() else {
            return .empty(kind: attributes.kind, instanceId: attributes.instanceId, rev: state.rev)
        }
        let builder = NvWidgetTimelineBatchBuilder(
            bridge: bridge,
            lowerer: runtime.currentLowerer()
        )
        do {
            return try builder.buildLiveActivitySnapshot(
                kind: attributes.kind,
                instanceId: attributes.instanceId,
                rev: state.rev,
                stateB64: state.stateB64
            )
        } catch {
            return .empty(kind: attributes.kind, instanceId: attributes.instanceId, rev: state.rev)
        }
    }

    private static func backgroundTint(for scene: NvWidgetScene) -> Color? {
        if let bg = scene.rootBackground?.background {
            return bg.swiftUIColor(for: .dark)
        }
        if let fill = scene.rootBackground?.backgroundFill {
            return nvWidgetPrimaryColor(for: fill)
        }
        return nil
    }
}
#endif
