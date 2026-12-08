import AppSceneHybridAbi
import Foundation
import NativeViewAppSceneApple

/// Generated `APP_SCENE_POLICY` & `APP_SCENE_SURFACE_POLICY` snapshot read directly from `AppSceneHybridAbi`.
public struct PolicySnapshot: Equatable, Sendable {
    public let flyoutScreenMarginPx: UInt32
    public let flyoutAnchorGapPx: UInt32
    public let trayToggleDebounceMs: UInt64
    public let maxTrayIconFrames: Int
    public let maxTrayIconDimPx: UInt32
    public let maxSurfaceKeyBytes: Int
    public let maxWindowTitleBytes: Int
    public let maxAppBadgeBytes: Int
    public let maxInitialPropsBytes: Int

    public static func current() -> PolicySnapshot {
        PolicySnapshot(
            flyoutScreenMarginPx: nv_app_scene_flyout_screen_margin_px(),
            flyoutAnchorGapPx: nv_app_scene_flyout_anchor_gap_px(),
            trayToggleDebounceMs: nv_app_scene_tray_toggle_debounce_ms(),
            maxTrayIconFrames: Int(nv_app_scene_max_tray_icon_frames()),
            maxTrayIconDimPx: nv_app_scene_max_tray_icon_dim_px(),
            maxSurfaceKeyBytes: Int(nv_app_scene_max_surface_key_bytes()),
            maxWindowTitleBytes: Int(nv_app_scene_max_window_title_bytes()),
            maxAppBadgeBytes: Int(nv_app_scene_max_app_badge_bytes()),
            maxInitialPropsBytes: Int(nv_app_scene_max_initial_props_bytes())
        )
    }
}

public enum ValidationProbe: String, CaseIterable, Identifiable, Sendable {
    case emptySurfaceKey = "Empty surfaceKey"
    case oversizedSurfaceKey = "surfaceKey > cap"
    case controlCharSurfaceKey = "Control char key"
    case oversizedTitle = "Title > cap"
    case nulTitle = "Embedded NUL title"
    case unknownWindowFlags = "Unknown flags"
    case zeroWidthBounds = "Zero-width bounds"
    case nanBounds = "NaN bounds"
    case minExceedsMaxSize = "minSize > maxSize"
    case sheetMissingParent = "Sheet parent = 0"
    case flyoutMissingAnchor = "Flyout anchor = None"
    case oversizedAppBadge = "Badge > cap"
    case controlCharAppBadge = "Control char badge"
    case zeroSurfaceIdFocus = "Focus surfaceId = 0"
    case zeroSurfaceIdTitle = "Title surfaceId = 0"
    case reanchorNoneAnchor = "Reanchor anchor = None"

    public var id: String { rawValue }
    public var label: String { rawValue }
}

public enum ShowcasePresets {
    public static let rootSurfaceId: UInt32 = 1
    public static let trayAnchorId: UInt32 = 7

    public static func secondarySpec(
        key: String = "settings",
        title: String = "AppScene Settings",
        singleton: Bool = true
    ) -> SurfaceOpenSpec {
        SurfaceOpenSpec(
            surfaceKey: key,
            singleton: singleton,
            role: .secondary,
            title: title,
            initialBounds: ScreenRect(x: 96, y: 96, width: 440, height: 320),
            minSize: Size2f(width: 280, height: 180),
            maxSize: Size2f(width: 960, height: 720),
            flags: WindowFlags.standard.rawValue,
            parentSurfaceId: 0,
            anchorKind: .none,
            preferredEdge: .auto,
            chrome: .floatingPanel,
            sizing: .fixed,
            dismiss: .manual,
            material: .opaque,
            hibernateOnDismiss: false,
            followActiveSpace: false
        )
    }

    public static func floatingPanelSpec(
        key: String = "hud",
        title: String = "Floating Utility HUD"
    ) -> SurfaceOpenSpec {
        SurfaceOpenSpec(
            surfaceKey: key,
            singleton: true,
            role: .floatingPanel,
            title: title,
            initialBounds: ScreenRect(x: 160, y: 140, width: 360, height: 240),
            minSize: Size2f(width: 240, height: 160),
            maxSize: Size2f(width: 640, height: 480),
            flags: 0x8,
            parentSurfaceId: 0,
            anchorKind: .none,
            preferredEdge: .auto,
            chrome: .floatingPanel,
            sizing: .fixed,
            dismiss: .manual,
            material: .windowBackdrop,
            hibernateOnDismiss: false,
            followActiveSpace: true
        )
    }

    public static func flyoutSpec(
        key: String = "popover",
        anchor: ScreenRect = ScreenRect(x: 320, y: 24, width: 28, height: 24),
        hibernate: Bool = true
    ) -> SurfaceOpenSpec {
        SurfaceOpenSpec(
            surfaceKey: key,
            singleton: true,
            role: .anchoredFlyout,
            title: "Quick Popover",
            initialBounds: ScreenRect(x: 0, y: 0, width: 320, height: 240),
            minSize: Size2f(width: 240, height: 160),
            maxSize: Size2f(width: 480, height: 480),
            flags: 0x8,
            parentSurfaceId: 0,
            anchorKind: .screenRect,
            anchorId: 0,
            anchorRect: anchor,
            preferredEdge: .bottom,
            chrome: .floatingPanel,
            sizing: .intrinsic,
            dismiss: .transient,
            material: .popoverVibrancy,
            hibernateOnDismiss: hibernate,
            followActiveSpace: true
        )
    }

    public static func sheetSpec(parentSurfaceId: UInt32, key: String = "sheet") -> SurfaceOpenSpec {
        SurfaceOpenSpec(
            surfaceKey: key,
            singleton: true,
            role: .sheet,
            title: "Modal Sheet",
            initialBounds: ScreenRect(x: 120, y: 120, width: 360, height: 220),
            flags: 0x10,
            parentSurfaceId: parentSurfaceId,
            anchorKind: .none,
            preferredEdge: .auto,
            chrome: .floatingPanel,
            sizing: .fixed,
            dismiss: .manual,
            material: .opaque,
            hibernateOnDismiss: false,
            followActiveSpace: false
        )
    }

    public static func reanchorSpec(
        surfaceId: UInt32,
        anchor: ScreenRect = ScreenRect(x: 520, y: 24, width: 28, height: 24),
        edge: FlyoutEdge = .bottom
    ) -> FlyoutReanchorSpec {
        FlyoutReanchorSpec(
            surfaceId: surfaceId,
            anchorKind: .screenRect,
            anchorId: 0,
            anchorRect: anchor,
            preferredEdge: edge
        )
    }

    public static func presenceLabel(_ presence: AppPresence) -> String {
        switch presence {
        case .standard: return "Standard"
        case .accessory: return "Accessory"
        case .adaptive: return "Adaptive"
        }
    }

    public static func activationPolicyLabel(_ raw: UInt8) -> String {
        switch raw {
        case 0: return "Regular"
        case 1: return "Accessory"
        case 2: return "Prohibited"
        default: return "Unknown(\(raw))"
        }
    }

    public static func roleLabel(_ role: SurfaceRole) -> String {
        switch role {
        case .primary: return "Primary"
        case .secondary: return "Secondary"
        case .floatingPanel: return "FloatingPanel"
        case .pictureInPicture: return "PictureInPicture"
        case .anchoredFlyout: return "AnchoredFlyout"
        case .sheet: return "Sheet"
        }
    }

    public static func sceneStateLabel(_ state: SceneState) -> String {
        switch state {
        case .normal: return "Normal"
        case .minimized: return "Minimized"
        case .maximized: return "Maximized"
        case .fullscreen: return "Fullscreen"
        case .hibernated: return "Hibernated"
        }
    }

    public static func lifecycleLabel(_ kind: SurfaceLifecycleKind) -> String {
        switch kind {
        case .opened: return "Opened"
        case .shown: return "Shown"
        case .hibernated: return "Hibernated"
        case .closeRequested: return "CloseRequested"
        case .closed: return "Closed"
        case .focused: return "Focused"
        case .blurred: return "Blurred"
        case .dismissedOutside: return "DismissedOutside"
        case .dismissedEscape: return "DismissedEscape"
        }
    }
}
