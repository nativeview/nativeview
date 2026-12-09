#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif
import Foundation
import NativeViewHapticsApple

/// Descriptor for one `ImpactStyle` option and its macOS `NSHapticFeedbackPattern` mapping.
public struct ImpactPreset: Identifiable, Equatable, Sendable {
    public let style: ImpactStyle
    public let label: String
    public let patternSummary: String
    public let prepareStyle: HapticStyle

    public var id: UInt8 { style.rawValue }

    public init(
        style: ImpactStyle,
        label: String,
        patternSummary: String,
        prepareStyle: HapticStyle
    ) {
        self.style = style
        self.label = label
        self.patternSummary = patternSummary
        self.prepareStyle = prepareStyle
    }
}

/// Descriptor for one `NotificationHaptic` option.
public struct NotificationPreset: Identifiable, Equatable, Sendable {
    public let kind: NotificationHaptic
    public let label: String
    public let patternSummary: String
    public let prepareStyle: HapticStyle

    public var id: UInt8 { kind.rawValue }

    public init(
        kind: NotificationHaptic,
        label: String,
        patternSummary: String,
        prepareStyle: HapticStyle
    ) {
        self.kind = kind
        self.label = label
        self.patternSummary = patternSummary
        self.prepareStyle = prepareStyle
    }
}

/// Descriptor for one `HapticStyle` pre-warm target.
public struct PreparePreset: Identifiable, Equatable, Sendable {
    public let style: HapticStyle
    public let label: String

    public var id: UInt8 { style.rawValue }

    public init(style: HapticStyle, label: String) {
        self.style = style
        self.label = label
    }
}

/// Declarative UI interactions exercised by the showcase over `HybridHapticsHost`.
public enum HapticInteraction: String, CaseIterable, Identifiable, Sendable {
    case tap
    case pressDown
    case toggleOn
    case toggleOff
    case longPress
    case snap

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .tap: "Tap"
        case .pressDown: "Press Down"
        case .toggleOn: "Toggle On"
        case .toggleOff: "Toggle Off"
        case .longPress: "Long Press"
        case .snap: "Scroll Snap"
        }
    }

    public var detail: String {
        switch self {
        case .tap: "PressActivate -> selection()"
        case .pressDown: "PressDown -> impact(.light)"
        case .toggleOn: "Switch On -> interaction(.toggleOn)"
        case .toggleOff: "Switch Off -> interaction(.toggleOff)"
        case .longPress: "LongPress -> interaction(.longPress)"
        case .snap: "Detent Settle -> selection()"
        }
    }

    public var prepareStyle: HapticStyle {
        switch self {
        case .tap, .snap: .selection
        case .pressDown: .impactLight
        case .toggleOn: .toggleOn
        case .toggleOff: .toggleOff
        case .longPress: .longPress
        }
    }
}

/// Runtime capability report for the active haptics performer.
public struct HapticsCapability: Equatable, Sendable {
    public let backendName: String
    public let apiSummary: String
    public let performerAvailable: Bool
    public let note: String

    public init(
        backendName: String,
        apiSummary: String,
        performerAvailable: Bool,
        note: String
    ) {
        self.backendName = backendName
        self.apiSummary = apiSummary
        self.performerAvailable = performerAvailable
        self.note = note
    }

    @MainActor
    public static func currentPlatform() -> HapticsCapability {
        #if os(macOS)
        // NSHapticFeedbackManager.defaultPerformer always returns an object on macOS,
        // and actuates on Force Touch trackpads while remaining a safe no-op otherwise.
        _ = NSHapticFeedbackManager.defaultPerformer
        return HapticsCapability(
            backendName: "AppleHapticsHost",
            apiSummary: "AppKit NSHapticFeedbackManager (Force Touch)",
            performerAvailable: true,
            note: "Actuates immediately (.now) on Force Touch trackpads while a finger touches the pad; drag the detent scrubber or hold Long Press for clearest feel."
        )
        #elseif os(iOS)
        return HapticsCapability(
            backendName: "AppleHapticsHost",
            apiSummary: "UIKit UIFeedbackGenerator (Taptic Engine)",
            performerAvailable: true,
            note: "Dispatches UIImpactFeedbackGenerator, UINotificationFeedbackGenerator, and UISelectionFeedbackGenerator on iOS."
        )
        #else
        return HapticsCapability(
            backendName: "AppleHapticsHost",
            apiSummary: "Apple Haptics Host",
            performerAvailable: true,
            note: "Exercises NativeViewHapticsApple Direct-FFI triggers."
        )
        #endif
    }
}

/// Ordered preset catalogs matching `packages/modules/haptics/src/spec.rs`.
public enum HapticsCatalog {
    public static let impacts: [ImpactPreset] = {
        #if os(iOS)
        return [
            ImpactPreset(style: .light, label: "Light", patternSummary: "Impact .light", prepareStyle: .impactLight),
            ImpactPreset(style: .medium, label: "Medium", patternSummary: "Impact .medium", prepareStyle: .impactMedium),
            ImpactPreset(style: .heavy, label: "Heavy", patternSummary: "Impact .heavy", prepareStyle: .impactHeavy),
            ImpactPreset(style: .soft, label: "Soft", patternSummary: "Impact .soft", prepareStyle: .impactSoft),
            ImpactPreset(style: .rigid, label: "Rigid", patternSummary: "Impact .rigid", prepareStyle: .impactRigid),
        ]
        #else
        return [
            ImpactPreset(style: .light, label: "Light", patternSummary: "Alignment", prepareStyle: .impactLight),
            ImpactPreset(style: .medium, label: "Medium", patternSummary: "Generic", prepareStyle: .impactMedium),
            ImpactPreset(style: .heavy, label: "Heavy", patternSummary: "Level Change", prepareStyle: .impactHeavy),
            ImpactPreset(style: .soft, label: "Soft", patternSummary: "Alignment", prepareStyle: .impactSoft),
            ImpactPreset(style: .rigid, label: "Rigid", patternSummary: "Level Change", prepareStyle: .impactRigid),
        ]
        #endif
    }()

    public static let notifications: [NotificationPreset] = {
        #if os(iOS)
        return [
            NotificationPreset(kind: .success, label: "Success", patternSummary: "Notify .success", prepareStyle: .notificationSuccess),
            NotificationPreset(kind: .warning, label: "Warning", patternSummary: "Notify .warning", prepareStyle: .notificationWarning),
            NotificationPreset(kind: .error, label: "Error", patternSummary: "Notify .error", prepareStyle: .notificationError),
        ]
        #else
        return [
            NotificationPreset(kind: .success, label: "Success", patternSummary: "2× Align→Level", prepareStyle: .notificationSuccess),
            NotificationPreset(kind: .warning, label: "Warning", patternSummary: "2× Level→Generic", prepareStyle: .notificationWarning),
            NotificationPreset(kind: .error, label: "Error", patternSummary: "3× Level Change", prepareStyle: .notificationError),
        ]
        #endif
    }()

    public static let prepareStyles: [PreparePreset] = [
        PreparePreset(style: .selection, label: "Selection"),
        PreparePreset(style: .impactLight, label: "Impact Light"),
        PreparePreset(style: .impactMedium, label: "Impact Medium"),
        PreparePreset(style: .impactHeavy, label: "Impact Heavy"),
        PreparePreset(style: .impactSoft, label: "Impact Soft"),
        PreparePreset(style: .impactRigid, label: "Impact Rigid"),
        PreparePreset(style: .notificationSuccess, label: "Notify Success"),
        PreparePreset(style: .notificationWarning, label: "Notify Warning"),
        PreparePreset(style: .notificationError, label: "Notify Error"),
        PreparePreset(style: .toggleOn, label: "Toggle On"),
        PreparePreset(style: .toggleOff, label: "Toggle Off"),
        PreparePreset(style: .longPress, label: "Long Press"),
    ]

    public static func label(for style: ImpactStyle) -> String {
        impacts.first { $0.style == style }?.label ?? "Impact"
    }

    public static func label(for kind: NotificationHaptic) -> String {
        notifications.first { $0.kind == kind }?.label ?? "Notification"
    }

    public static func label(for kind: InteractionHaptic) -> String {
        switch kind {
        case .toggleOn: "Toggle On"
        case .toggleOff: "Toggle Off"
        case .longPress: "Long Press"
        }
    }

    public static func label(for style: HapticStyle) -> String {
        prepareStyles.first { $0.style == style }?.label ?? "Style"
    }

    public static func prepareStyle(for style: ImpactStyle) -> HapticStyle {
        switch style {
        case .light: .impactLight
        case .medium: .impactMedium
        case .heavy: .impactHeavy
        case .soft: .impactSoft
        case .rigid: .impactRigid
        }
    }

    public static func prepareStyle(for kind: NotificationHaptic) -> HapticStyle {
        switch kind {
        case .success: .notificationSuccess
        case .warning: .notificationWarning
        case .error: .notificationError
        }
    }

    public static func prepareStyle(for kind: InteractionHaptic) -> HapticStyle {
        switch kind {
        case .toggleOn: .toggleOn
        case .toggleOff: .toggleOff
        case .longPress: .longPress
        }
    }
}
