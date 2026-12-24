import Foundation
import NativeViewHost
@_exported import NativeViewWidgetsSharedApple
#if canImport(SwiftUI)
import SwiftUI
#endif

/// Eagerly lowered Dynamic Island snapshot covering all 7 Dynamic Island slots for one revision (`rev`).
public struct NvDynamicIslandSnapshot: Equatable, Sendable {
    public let kind: String
    public let instanceId: String
    public let rev: UInt64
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
        self.compactLeading = compactLeading
        self.compactTrailing = compactTrailing
        self.minimal = minimal
        self.expandedLeading = expandedLeading
        self.expandedTrailing = expandedTrailing
        self.expandedCenter = expandedCenter
        self.expandedBottom = expandedBottom
    }

    /// Empty fallback snapshot for all 7 Dynamic Island regions.
    public static func empty(kind: String, instanceId: String, rev: UInt64) -> NvDynamicIslandSnapshot {
        NvDynamicIslandSnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            compactLeading: NvWidgetScene(family: .liveActivityDynamicIslandCompactLeading, root: .empty),
            compactTrailing: NvWidgetScene(family: .liveActivityDynamicIslandCompactTrailing, root: .empty),
            minimal: NvWidgetScene(family: .liveActivityDynamicIslandMinimal, root: .empty),
            expandedLeading: NvWidgetScene(family: .liveActivityDynamicIslandExpandedLeading, root: .empty),
            expandedTrailing: NvWidgetScene(family: .liveActivityDynamicIslandExpandedTrailing, root: .empty),
            expandedCenter: NvWidgetScene(family: .liveActivityDynamicIslandExpandedCenter, root: .empty),
            expandedBottom: NvWidgetScene(family: .liveActivityDynamicIslandExpandedBottom, root: .empty)
        )
    }

    /// Returns the lowered scene for a Dynamic Island region family, or `nil` otherwise.
    public func scene(for family: NvWidgetFamily) -> NvWidgetScene? {
        switch family {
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

    /// First explicit deep-link URL attached to the Dynamic Island regions (compact/minimal hoisted
    /// `widgetURL`s take precedence, falling back to expanded `widgetURL` or root link URLs).
    public var widgetURL: URL? {
        let regions = [
            compactLeading,
            compactTrailing,
            minimal,
            expandedBottom,
            expandedCenter,
            expandedLeading,
            expandedTrailing,
        ]
        for scene in regions {
            if let url = scene.widgetURL {
                return url
            }
        }
        for scene in [expandedBottom, expandedCenter, expandedLeading, expandedTrailing] {
            if let url = scene.root.nodeStyle?.linkURL {
                return url
            }
        }
        return nil
    }
}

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

    public init(lockScreen: NvWidgetScene, dynamicIsland: NvDynamicIslandSnapshot) {
        self.init(
            kind: dynamicIsland.kind,
            instanceId: dynamicIsland.instanceId,
            rev: dynamicIsland.rev,
            lockScreen: lockScreen,
            compactLeading: dynamicIsland.compactLeading,
            compactTrailing: dynamicIsland.compactTrailing,
            minimal: dynamicIsland.minimal,
            expandedLeading: dynamicIsland.expandedLeading,
            expandedTrailing: dynamicIsland.expandedTrailing,
            expandedCenter: dynamicIsland.expandedCenter,
            expandedBottom: dynamicIsland.expandedBottom
        )
    }

    /// Empty fallback snapshot for every Live Activity region.
    public static func empty(kind: String, instanceId: String, rev: UInt64) -> NvLiveActivitySnapshot {
        NvLiveActivitySnapshot(
            lockScreen: NvWidgetScene(family: .liveActivityLockScreen, root: .empty),
            dynamicIsland: .empty(kind: kind, instanceId: instanceId, rev: rev)
        )
    }

    /// Dynamic Island 7-slot projection of this snapshot.
    public var dynamicIsland: NvDynamicIslandSnapshot {
        NvDynamicIslandSnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            compactLeading: compactLeading,
            compactTrailing: compactTrailing,
            minimal: minimal,
            expandedLeading: expandedLeading,
            expandedTrailing: expandedTrailing,
            expandedCenter: expandedCenter,
            expandedBottom: expandedBottom
        )
    }

    /// Returns the lowered scene for a Live Activity region family, or `nil` for non-Live-Activity families.
    public func scene(for family: NvWidgetFamily) -> NvWidgetScene? {
        if family == .liveActivityLockScreen {
            return lockScreen
        }
        return dynamicIsland.scene(for: family)
    }

    /// First explicit deep-link URL attached to the Lock Screen or Dynamic Island regions.
    public var widgetURL: URL? {
        lockScreen.widgetURL
            ?? lockScreen.root.nodeStyle?.linkURL
            ?? dynamicIsland.widgetURL
    }
}

extension NvWidgetTimelineBatchBuilder {
    private func renderLiveActivityRegion(
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8],
        effectiveEpochS: Int64,
        stateBytes: [UInt8]
    ) throws -> NvWidgetScene {
        do {
            return try buildSingleEntry(
                kind: kind,
                family: family,
                config: config,
                effectiveEpochS: effectiveEpochS,
                stateBytes: stateBytes
            ).scene
        } catch NvWidgetBridgeError.status(.unsupported) {
            return NvWidgetScene(family: family, root: .empty, effectiveEpochS: effectiveEpochS)
        }
    }

    /// Renders ONLY the Lock Screen Live Activity region (`.liveActivityLockScreen`, 1 FFI batch).
    public func buildLockScreenScene(
        kind: String,
        instanceId: String = "",
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateBytes: [UInt8]
    ) throws -> NvWidgetScene {
        let resolvedConfig = config ?? Array(instanceId.utf8)
        return try renderLiveActivityRegion(
            kind: kind,
            family: .liveActivityLockScreen,
            config: resolvedConfig,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
    }

    /// Decodes `stateB64` and renders ONLY the Lock Screen Live Activity region (1 FFI batch).
    public func buildLockScreenScene(
        kind: String,
        instanceId: String = "",
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateB64: String
    ) throws -> NvWidgetScene {
        guard let stateBytes = NvLiveActivityPayload.decodeStateB64(stateB64) else {
            throw NvWidgetBridgeError.status(.invalidArg)
        }
        return try buildLockScreenScene(
            kind: kind,
            instanceId: instanceId,
            config: config,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
    }

    /// Renders ONLY the 7 Dynamic Island Live Activity regions (`8...14`, 7 FFI batches).
    public func buildDynamicIslandSnapshot(
        kind: String,
        instanceId: String = "",
        rev: UInt64 = 0,
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateBytes: [UInt8]
    ) throws -> NvDynamicIslandSnapshot {
        let resolvedConfig = config ?? Array(instanceId.utf8)
        func renderRegion(_ family: NvWidgetFamily) throws -> NvWidgetScene {
            try renderLiveActivityRegion(
                kind: kind,
                family: family,
                config: resolvedConfig,
                effectiveEpochS: effectiveEpochS,
                stateBytes: stateBytes
            )
        }
        return NvDynamicIslandSnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            compactLeading: try renderRegion(.liveActivityDynamicIslandCompactLeading),
            compactTrailing: try renderRegion(.liveActivityDynamicIslandCompactTrailing),
            minimal: try renderRegion(.liveActivityDynamicIslandMinimal),
            expandedLeading: try renderRegion(.liveActivityDynamicIslandExpandedLeading),
            expandedTrailing: try renderRegion(.liveActivityDynamicIslandExpandedTrailing),
            expandedCenter: try renderRegion(.liveActivityDynamicIslandExpandedCenter),
            expandedBottom: try renderRegion(.liveActivityDynamicIslandExpandedBottom)
        )
    }

    /// Decodes `stateB64` and renders ONLY the 7 Dynamic Island Live Activity regions (7 FFI batches).
    public func buildDynamicIslandSnapshot(
        kind: String,
        instanceId: String = "",
        rev: UInt64 = 0,
        config: [UInt8]? = nil,
        effectiveEpochS: Int64 = Int64(Date().timeIntervalSince1970),
        stateB64: String
    ) throws -> NvDynamicIslandSnapshot {
        guard let stateBytes = NvLiveActivityPayload.decodeStateB64(stateB64) else {
            throw NvWidgetBridgeError.status(.invalidArg)
        }
        return try buildDynamicIslandSnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            config: config,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
    }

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
        let lockScreen = try buildLockScreenScene(
            kind: kind,
            instanceId: instanceId,
            config: config,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
        let island = try buildDynamicIslandSnapshot(
            kind: kind,
            instanceId: instanceId,
            rev: rev,
            config: config,
            effectiveEpochS: effectiveEpochS,
            stateBytes: stateBytes
        )
        return NvLiveActivitySnapshot(lockScreen: lockScreen, dynamicIsland: island)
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

#if canImport(SwiftUI)
/// Lock Screen root presentation policy deciding between inline rendering (for gradients, blur
/// materials, borders, and explicit corner radii that `.activityBackgroundTint(_:)` cannot express)
/// and adaptive `.activityBackgroundTint(_:)` for plain solid/adaptive backgrounds.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public enum NvLiveActivityLockScreenStyle {
    /// `true` when the Lock Screen root must render its background/border/clip inline rather than
    /// delegating solely to `.activityBackgroundTint(_:)`.
    public static func usesInlineRootBackground(for scene: NvWidgetScene) -> Bool {
        guard let rootBg = scene.rootBackground else { return false }
        if rootBg.glassSurface != nil { return true }
        if rootBg.borderWidth > 0 && rootBg.borderColor != nil { return true }
        if rootBg.cornerRadius > 0 || rootBg.containerRelativeShape { return true }
        if let fill = rootBg.backgroundFill {
            switch fill {
            case .linear, .radial, .conic:
                return true
            case .solid, .wideSolid:
                break
            }
        }
        return false
    }

    /// Resolves `.activityBackgroundTint(_:)` using the active `ColorScheme` (never hardcoding `.dark`).
    ///
    /// Returns `.clear` when an inline gradient/blur/styled fill paints the Lock Screen surface
    /// directly (preventing muddy platter double-tinting), `nil` when no background fill is present
    /// (preserving the default system platter, including border-only outlines), and the resolved
    /// solid/adaptive `Color` for plain solid backgrounds.
    public static func backgroundTint(for scene: NvWidgetScene, colorScheme: ColorScheme) -> Color? {
        guard let rootBg = scene.rootBackground else { return nil }
        if usesInlineRootBackground(for: scene) {
            return hasVisibleFill(rootBg) ? .clear : nil
        }
        if let fill = rootBg.backgroundFill, let color = nvWidgetPrimaryColor(for: fill) {
            return color
        }
        if let bg = rootBg.background {
            return bg.swiftUIColor(for: colorScheme)
        }
        return nil
    }

    private static func hasVisibleFill(_ rootBg: NvWidgetRootBackground) -> Bool {
        if rootBg.glassSurface != nil { return true }
        if let fill = rootBg.backgroundFill {
            switch fill {
            case let .solid(rgba):
                if rgba.a > 0 { return true }
            case let .wideSolid(wc):
                if wc.isVisible { return true }
            case let .linear(_, stops), let .radial(_, _, _, stops), let .conic(_, _, _, stops):
                if !stops.isEmpty { return true }
            }
        }
        return rootBg.background != nil
    }
}
#endif

#if canImport(WidgetKit) && canImport(ActivityKit) && os(iOS)
import ActivityKit
import WidgetKit

@available(iOS 17, *)
private struct NvLiveActivityLockScreenView: View {
    let scene: NvWidgetScene
    let animationRev: UInt64
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        NvWidgetRootView(
            scene: scene,
            renderInlineContainerBackground: NvLiveActivityLockScreenStyle.usesInlineRootBackground(for: scene),
            animationRev: animationRev
        )
        .activityBackgroundTint(
            NvLiveActivityLockScreenStyle.backgroundTint(for: scene, colorScheme: colorScheme)
        )
    }
}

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
            let lockScreen = Self.renderLockScreenScene(
                attributes: context.attributes,
                state: context.state,
                runtime: runtime
            )
            NvLiveActivityLockScreenView(
                scene: lockScreen,
                animationRev: context.state.rev
            )
        } dynamicIsland: { context in
            let island = Self.renderDynamicIslandSnapshot(
                attributes: context.attributes,
                state: context.state,
                runtime: runtime
            )
            let rev = context.state.rev
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    NvWidgetRootView(
                        scene: island.expandedLeading,
                        renderInlineContainerBackground: true,
                        animationRev: rev
                    )
                }
                DynamicIslandExpandedRegion(.trailing) {
                    NvWidgetRootView(
                        scene: island.expandedTrailing,
                        renderInlineContainerBackground: true,
                        animationRev: rev
                    )
                }
                DynamicIslandExpandedRegion(.center) {
                    NvWidgetRootView(
                        scene: island.expandedCenter,
                        renderInlineContainerBackground: true,
                        animationRev: rev
                    )
                }
                DynamicIslandExpandedRegion(.bottom) {
                    NvWidgetRootView(
                        scene: island.expandedBottom,
                        renderInlineContainerBackground: true,
                        animationRev: rev
                    )
                }
            } compactLeading: {
                NvWidgetRootView(
                    scene: island.compactLeading,
                    renderInlineContainerBackground: true,
                    animationRev: rev
                )
            } compactTrailing: {
                NvWidgetRootView(
                    scene: island.compactTrailing,
                    renderInlineContainerBackground: true,
                    animationRev: rev
                )
            } minimal: {
                NvWidgetRootView(
                    scene: island.minimal,
                    renderInlineContainerBackground: true,
                    animationRev: rev
                )
            }
            .widgetURL(island.widgetURL)
        }
    }

    private static func renderLockScreenScene(
        attributes: NvLiveActivityAttributes,
        state: NvLiveActivityAttributes.ContentState,
        runtime: NvWidgetProviderRuntime
    ) -> NvWidgetScene {
        guard let bridge = runtime.currentBridge() else {
            return NvWidgetScene(family: .liveActivityLockScreen, root: .empty)
        }
        let builder = NvWidgetTimelineBatchBuilder(
            bridge: bridge,
            lowerer: runtime.currentLowerer()
        )
        do {
            return try builder.buildLockScreenScene(
                kind: attributes.kind,
                instanceId: attributes.instanceId,
                stateB64: state.stateB64
            )
        } catch {
            return NvWidgetScene(family: .liveActivityLockScreen, root: .empty)
        }
    }

    private static func renderDynamicIslandSnapshot(
        attributes: NvLiveActivityAttributes,
        state: NvLiveActivityAttributes.ContentState,
        runtime: NvWidgetProviderRuntime
    ) -> NvDynamicIslandSnapshot {
        guard let bridge = runtime.currentBridge() else {
            return .empty(kind: attributes.kind, instanceId: attributes.instanceId, rev: state.rev)
        }
        let builder = NvWidgetTimelineBatchBuilder(
            bridge: bridge,
            lowerer: runtime.currentLowerer()
        )
        do {
            return try builder.buildDynamicIslandSnapshot(
                kind: attributes.kind,
                instanceId: attributes.instanceId,
                rev: state.rev,
                stateB64: state.stateB64
            )
        } catch {
            return .empty(kind: attributes.kind, instanceId: attributes.instanceId, rev: state.rev)
        }
    }
}
#endif
