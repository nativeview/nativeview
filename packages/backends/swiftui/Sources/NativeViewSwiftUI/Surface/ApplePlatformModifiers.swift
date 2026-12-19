import Foundation
import SwiftUI

#if os(watchOS)
import WatchKit
#endif

// MARK: - Multi-Apple Platform Profile (`macOS` / `iOS` / `tvOS` / `watchOS` / `visionOS`)

/// Apple platform family supported by `NativeViewSwiftUI`.
public enum NvApplePlatform: String, CaseIterable, Equatable, Hashable, Sendable {
    case macOS, iOS, tvOS, watchOS, visionOS

    public static var current: NvApplePlatform {
        #if os(macOS)
        return .macOS
        #elseif os(tvOS)
        return .tvOS
        #elseif os(watchOS)
        return .watchOS
        #elseif os(visionOS)
        return .visionOS
        #else
        return .iOS
        #endif
    }
}

/// Deterministic device & input capability profile for all 5 Apple platforms.
public struct NvAppleDeviceProfile: Equatable, Sendable {
    public let platform: NvApplePlatform
    public let isTenFootUI: Bool
    public let isCompactWatch: Bool
    public let isSpatial: Bool
    public let supportsWebView: Bool
    public let supportsPointer: Bool
    public let supportsTouch: Bool
    public let supportsDigitalCrown: Bool
    public let supportsSiriRemote: Bool
    public let defaultOverscanRatio: CGFloat
    public let recommendedMinimumHitTargetPt: CGFloat

    public static var current: NvAppleDeviceProfile { forPlatform(.current) }

    public static func forPlatform(_ platform: NvApplePlatform) -> NvAppleDeviceProfile {
        switch platform {
        case .macOS:
            return Self(platform: .macOS, isTenFootUI: false, isCompactWatch: false, isSpatial: false,
                        supportsWebView: true, supportsPointer: true, supportsTouch: false,
                        supportsDigitalCrown: false, supportsSiriRemote: false,
                        defaultOverscanRatio: 0.0, recommendedMinimumHitTargetPt: 28.0)
        case .iOS:
            return Self(platform: .iOS, isTenFootUI: false, isCompactWatch: false, isSpatial: false,
                        supportsWebView: true, supportsPointer: false, supportsTouch: true,
                        supportsDigitalCrown: false, supportsSiriRemote: false,
                        defaultOverscanRatio: 0.0, recommendedMinimumHitTargetPt: 44.0)
        case .tvOS:
            return Self(platform: .tvOS, isTenFootUI: true, isCompactWatch: false, isSpatial: false,
                        supportsWebView: false, supportsPointer: false, supportsTouch: false,
                        supportsDigitalCrown: false, supportsSiriRemote: true,
                        defaultOverscanRatio: NvTvOverscanInsets.defaultRatio, recommendedMinimumHitTargetPt: 66.0)
        case .watchOS:
            return Self(platform: .watchOS, isTenFootUI: false, isCompactWatch: true, isSpatial: false,
                        supportsWebView: false, supportsPointer: false, supportsTouch: true,
                        supportsDigitalCrown: true, supportsSiriRemote: false,
                        defaultOverscanRatio: 0.0, recommendedMinimumHitTargetPt: 38.0)
        case .visionOS:
            return Self(platform: .visionOS, isTenFootUI: false, isCompactWatch: false, isSpatial: true,
                        supportsWebView: true, supportsPointer: true, supportsTouch: true,
                        supportsDigitalCrown: false, supportsSiriRemote: false,
                        defaultOverscanRatio: 0.0, recommendedMinimumHitTargetPt: 60.0)
        }
    }
}

// MARK: - tvOS Siri Remote Direct KeyDown Mapping

/// Siri Remote / Apple TV command mapped directly to typed `NvEventKind.keyDown` events. The Menu
/// (exit) button is no command: it is the `GoBack` close request (`nvTvRemoteControls`).
public enum NvTvRemoteCommand: Equatable, Hashable, Sendable {
    case up, down, left, right, select, playPause

    public var keyName: String {
        switch self {
        case .up: return "ArrowUp"
        case .down: return "ArrowDown"
        case .left: return "ArrowLeft"
        case .right: return "ArrowRight"
        case .select: return "Select"
        case .playPause: return "MediaPlayPause"
        }
    }

    public func makeKeyDownEvent(
        surfaceId: UInt32,
        nodeId: UInt32 = 1,
        timestampUs: UInt64 = UInt64(Date().timeIntervalSince1970 * 1_000_000)
    ) -> NvEvent {
        NvEvent(
            surfaceId: surfaceId, nodeId: nodeId, timestampUs: timestampUs,
            kind: .keyDown, payload: .key(key: keyName)
        )
    }
}

/// 5% TV title-safe overscan inset calculator matching `nativeview-tv` and Android TV Leanback.
public struct NvTvOverscanInsets: Equatable, Sendable {
    public static let defaultRatio: CGFloat = 0.05
    public static let maxRatio: CGFloat = 0.45
    public let top, leading, bottom, trailing: CGFloat

    public init(top: CGFloat, leading: CGFloat, bottom: CGFloat, trailing: CGFloat) {
        self.top = top; self.leading = leading; self.bottom = bottom; self.trailing = trailing
    }

    public static func forViewport(size: CGSize, ratio: CGFloat = defaultRatio) -> NvTvOverscanInsets {
        let safeRatio = ratio.isFinite ? min(max(ratio, 0), maxRatio) : defaultRatio
        let safeW = (size.width.isFinite && size.width > 0) ? size.width : 0
        let safeH = (size.height.isFinite && size.height > 0) ? size.height : 0
        return NvTvOverscanInsets(
            top: safeH * safeRatio, leading: safeW * safeRatio,
            bottom: safeH * safeRatio, trailing: safeW * safeRatio
        )
    }

    public var edgeInsets: EdgeInsets { EdgeInsets(top: top, leading: leading, bottom: bottom, trailing: trailing) }
}

// MARK: - watchOS Digital Crown & Screen Scale Helpers

/// Converts watchOS Digital Crown rotation deltas into vertical scroll points.
public enum NvWatchCrownScrollMapper {
    public static let defaultPointsPerDetent: CGFloat = 24.0

    public static func scrollDeltaPoints(
        from previousValue: Double,
        to newValue: Double,
        pointsPerDetent: CGFloat = defaultPointsPerDetent
    ) -> CGFloat {
        guard previousValue.isFinite, newValue.isFinite, pointsPerDetent.isFinite, pointsPerDetent > 0 else {
            return 0
        }
        return CGFloat(newValue - previousValue) * pointsPerDetent
    }

    /// Watch screen scale fallback avoiding unavailable `UIScreen.main` on watchOS / visionOS.
    public static var watchDeviceScreenScale: CGFloat {
        #if os(watchOS)
        return WKInterfaceDevice.current().screenScale
        #else
        return 2.0
        #endif
    }
}

// MARK: - Cross-Apple SwiftUI Modifiers

#if os(watchOS)
private struct NvWatchCrownScrollModifier: ViewModifier {
    let detentPoints: CGFloat
    let onScrollDelta: (CGFloat) -> Void
    @State private var crownValue: Double = 0

    func body(content: Content) -> some View {
        let crownBinding = Binding<Double>(
            get: { crownValue },
            set: { next in
                let delta = NvWatchCrownScrollMapper.scrollDeltaPoints(
                    from: crownValue, to: next, pointsPerDetent: detentPoints
                )
                crownValue = next
                if delta != 0 { onScrollDelta(delta) }
            }
        )
        return content.focusable(true).digitalCrownRotation(crownBinding)
    }
}
#endif

public extension View {
    /// Attaches tvOS Siri Remote directional and play/pause commands, the Menu button, and optional
    /// 5% overscan. Menu is the close request: `onCloseRequest` (forward `GoBack`) is non-nil only
    /// while an open overlay owns it; otherwise Menu stays unhandled and tvOS leaves the app.
    @ViewBuilder
    func nvTvRemoteControls(
        surfaceId: UInt32,
        resolveNodeId: @escaping () -> UInt32 = { 1 },
        applyTitleSafeOverscan: Bool = false,
        overscanRatio: CGFloat = NvTvOverscanInsets.defaultRatio,
        onCloseRequest: (() -> Void)?,
        onEvent: @escaping (NvEvent) -> Void
    ) -> some View {
        #if os(tvOS)
        let wired = self
            .focusable(true)
            .onMoveCommand { direction in
                let cmd: NvTvRemoteCommand
                switch direction {
                case .up: cmd = .up
                case .down: cmd = .down
                case .left: cmd = .left
                case .right: cmd = .right
                @unknown default: return
                }
                onEvent(cmd.makeKeyDownEvent(surfaceId: surfaceId, nodeId: resolveNodeId()))
            }
            .onPlayPauseCommand {
                onEvent(NvTvRemoteCommand.playPause.makeKeyDownEvent(surfaceId: surfaceId, nodeId: resolveNodeId()))
            }
            .onExitCommand(perform: onCloseRequest)
        if applyTitleSafeOverscan {
            GeometryReader { proxy in
                wired.padding(NvTvOverscanInsets.forViewport(size: proxy.size, ratio: overscanRatio).edgeInsets)
            }
        } else {
            wired
        }
        #else
        self
        #endif
    }

    @ViewBuilder
    func nvWatchCrownScroll(
        detentPoints: CGFloat = NvWatchCrownScrollMapper.defaultPointsPerDetent,
        onScrollDelta: @escaping (CGFloat) -> Void
    ) -> some View {
        #if os(watchOS)
        modifier(NvWatchCrownScrollModifier(detentPoints: detentPoints, onScrollDelta: onScrollDelta))
        #else
        self
        #endif
    }

    @ViewBuilder
    func nvSpatialHoverEffect() -> some View {
        #if os(visionOS)
        self.hoverEffect(.automatic)
        #else
        self
        #endif
    }

    @ViewBuilder
    func nvSpatialGlassSurface() -> some View {
        #if os(visionOS)
        self.glassBackgroundEffect()
        #else
        self
        #endif
    }

    @ViewBuilder
    func nvAdaptiveTextFieldStyle() -> some View {
        #if os(iOS) || os(macOS) || os(visionOS)
        self.textFieldStyle(.roundedBorder)
        #else
        self
        #endif
    }

    @ViewBuilder
    func nvAdaptiveSmallControl() -> some View {
        #if !os(tvOS)
        self.controlSize(.small)
        #else
        self
        #endif
    }

    /// Forwards every hardware Escape DOWN, repeat and UP to the runtime (`forward(down, repeat)`
    /// returns whether it is consumed) on platforms with SwiftUI `onKeyPress`.
    @ViewBuilder
    func nvCloseRequestKey(_ forward: @escaping (_ down: Bool, _ isRepeat: Bool) -> Bool) -> some View {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        if #available(macOS 14.0, iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
            self.onKeyPress(.escape, phases: .all) { press in
                forward(press.phase != .up, press.phase == .repeat) ? .handled : .ignored
            }
        } else {
            self
        }
        #else
        self
        #endif
    }

    /// Routes hardware `Tab` / `Shift+Tab` key presses (without Cmd/Ctrl/Option modifiers) to
    /// `onTab(reverse)` on platforms with SwiftUI `onKeyPress`.
    @ViewBuilder
    func nvTabFocusKey(_ onTab: @escaping (_ reverse: Bool) -> Bool) -> some View {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        if #available(macOS 14.0, iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
            self.onKeyPress(.tab, phases: [.down, .repeat]) { press in
                let blocked: EventModifiers = [.command, .control, .option]
                guard press.modifiers.isDisjoint(with: blocked) else { return .ignored }
                return onTab(press.modifiers.contains(.shift)) ? .handled : .ignored
            }
        } else {
            self
        }
        #else
        self
        #endif
    }

    /// Applies native SwiftUI `.scrollTargetBehavior(.viewAligned)` on iOS 17+/macOS 14+
    /// (with `.always` limit behavior when `alwaysStop` is true) and falls back cleanly on older OS.
    @ViewBuilder
    func nvScrollSnapTargetBehavior(enabled: Bool, alwaysStop: Bool = false) -> some View {
        if enabled {
            if #available(iOS 17.0, macOS 14.0, tvOS 17.0, watchOS 10.0, visionOS 1.0, *) {
                if alwaysStop {
                    self.scrollTargetBehavior(.viewAligned(limitBehavior: .always))
                } else {
                    self.scrollTargetBehavior(.viewAligned)
                }
            } else {
                self
            }
        } else {
            self
        }
    }

    /// Applies native SwiftUI `.scrollTargetLayout()` on iOS 17+/macOS 14+ with clean fallback on older OS.
    @ViewBuilder
    func nvScrollSnapTargetLayout(enabled: Bool = true) -> some View {
        if enabled {
            if #available(iOS 17.0, macOS 14.0, tvOS 17.0, watchOS 10.0, visionOS 1.0, *) {
                self.scrollTargetLayout()
            } else {
                self
            }
        } else {
            self
        }
    }
}
