import CNvAbi
import Foundation
import NativeViewHapticsApple
import NativeViewHost

/// Category tag shown for each fired or pre-warmed haptic entry.
public enum HapticEventCategory: String, Equatable, Sendable {
    case impact = "Impact"
    case notification = "Notification"
    case selection = "Selection"
    case interaction = "Interaction"
    case prepare = "Prepare"
}

/// Outcome recorded when an entry is dispatched through `HybridHapticsHost`.
public enum HapticEventOutcome: Equatable, Sendable {
    case dispatched
    case muted
    case failed(String)

    public var label: String {
        switch self {
        case .dispatched: "OK"
        case .muted: "Muted"
        case .failed(let message): "Error: \(message)"
        }
    }
}

/// Single entry in the showcase's live trigger history.
public struct HapticEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let timestamp: Date
    public let category: HapticEventCategory
    public let label: String
    public let detail: String
    public let outcome: HapticEventOutcome

    public init(
        id: Int,
        timestamp: Date,
        category: HapticEventCategory,
        label: String,
        detail: String,
        outcome: HapticEventOutcome
    ) {
        self.id = id
        self.timestamp = timestamp
        self.category = category
        self.label = label
        self.detail = detail
        self.outcome = outcome
    }
}

/// Main-actor view model driving `HybridHapticsHost` (`AppleHapticsHost` by default)
/// with live event history, mute control, and optional pre-warming.
@MainActor
public final class HapticsShowcaseController: ObservableObject {
    public static let maxHistoryCount = 60

    @Published public var isMuted: Bool = false
    @Published public var autoPrepareOnTrigger: Bool = false
    @Published public private(set) var switchOn: Bool = false
    @Published public private(set) var selectedSnapDetent: Int = 2
    @Published public var selectedPrepareStyle: HapticStyle = .impactMedium
    @Published public private(set) var events: [HapticEventEntry] = []
    @Published public private(set) var totalFiredCount: Int = 0
    @Published public private(set) var preparedCount: Int = 0
    @Published public private(set) var lastError: String?

    public let capability: HapticsCapability
    public let surface: NvSurfaceToken

    private let host: any HybridHapticsHost
    private var nextEventId: Int = 1

    public init(
        host: any HybridHapticsHost = AppleHapticsHost(),
        surface: NvSurfaceToken = NvSurfaceToken(surface_id: 1, reload_gen: 1),
        capability: HapticsCapability? = nil
    ) {
        self.host = host
        self.surface = surface
        self.capability = capability ?? HapticsCapability.currentPlatform()
    }

    public func triggerImpact(_ style: ImpactStyle) {
        let label = "Impact \(HapticsCatalog.label(for: style))"
        let detail = "impact(.\(String(describing: style)))"
        if autoPrepareOnTrigger && !isMuted {
            prepare(HapticsCatalog.prepareStyle(for: style))
        }
        dispatchTrigger(category: .impact, label: label, detail: detail) {
            try host.impact(surface: surface, style: style)
        }
    }

    public func triggerNotification(_ kind: NotificationHaptic) {
        let label = "Notify \(HapticsCatalog.label(for: kind))"
        let detail = "notification(.\(String(describing: kind)))"
        if autoPrepareOnTrigger && !isMuted {
            prepare(HapticsCatalog.prepareStyle(for: kind))
        }
        dispatchTrigger(category: .notification, label: label, detail: detail) {
            try host.notification(surface: surface, kind: kind)
        }
    }

    public func triggerSelection() {
        if autoPrepareOnTrigger && !isMuted {
            prepare(.selection)
        }
        dispatchTrigger(category: .selection, label: "Selection", detail: "selection()") {
            try host.selection(surface: surface)
        }
    }

    public func triggerInteraction(_ kind: InteractionHaptic) {
        let label = HapticsCatalog.label(for: kind)
        let detail = "interaction(.\(String(describing: kind)))"
        if autoPrepareOnTrigger && !isMuted {
            prepare(HapticsCatalog.prepareStyle(for: kind))
        }
        dispatchTrigger(category: .interaction, label: label, detail: detail) {
            try host.interaction(surface: surface, kind: kind)
        }
    }

    public func triggerDeclarative(_ interaction: HapticInteraction) {
        if autoPrepareOnTrigger && !isMuted {
            prepare(interaction.prepareStyle)
        }
        dispatchTrigger(
            category: .interaction,
            label: interaction.label,
            detail: interaction.detail
        ) {
            switch interaction {
            case .tap, .snap:
                try host.selection(surface: surface)
            case .pressDown:
                try host.impact(surface: surface, style: .light)
            case .toggleOn:
                try host.interaction(surface: surface, kind: .toggleOn)
            case .toggleOff:
                try host.interaction(surface: surface, kind: .toggleOff)
            case .longPress:
                try host.interaction(surface: surface, kind: .longPress)
            }
        }
    }

    public func setSwitchOn(_ nextValue: Bool) {
        guard nextValue != switchOn else { return }
        switchOn = nextValue
        triggerDeclarative(nextValue ? .toggleOn : .toggleOff)
    }

    public func toggleSwitch() {
        setSwitchOn(!switchOn)
    }

    public func selectSnapDetent(_ detent: Int) {
        let clamped = min(max(detent, 0), 4)
        selectedSnapDetent = clamped
        if autoPrepareOnTrigger && !isMuted {
            prepare(.selection)
        }
        dispatchTrigger(
            category: .interaction,
            label: "Scroll Snap #\(clamped + 1)",
            detail: "snap detent \(clamped + 1)/5 -> selection()"
        ) {
            try host.selection(surface: surface)
        }
    }

    public func prepare(_ style: HapticStyle) {
        let label = "Prepare \(HapticsCatalog.label(for: style))"
        let detail = "prepare(.\(String(describing: style)))"
        if isMuted {
            record(category: .prepare, label: label, detail: detail, outcome: .muted)
            return
        }
        do {
            try host.prepare(surface: surface, style: style)
            preparedCount += 1
            lastError = nil
            record(category: .prepare, label: label, detail: detail, outcome: .dispatched)
        } catch {
            let message = String(describing: error)
            lastError = message
            record(category: .prepare, label: label, detail: detail, outcome: .failed(message))
        }
    }

    public func prepareAllStyles() {
        for preset in HapticsCatalog.prepareStyles {
            prepare(preset.style)
        }
    }

    public func clearLog() {
        events.removeAll()
        lastError = nil
    }

    private func dispatchTrigger(
        category: HapticEventCategory,
        label: String,
        detail: String,
        action: () throws -> Void
    ) {
        if isMuted {
            record(category: category, label: label, detail: detail, outcome: .muted)
            return
        }
        do {
            try action()
            totalFiredCount += 1
            lastError = nil
            record(category: category, label: label, detail: detail, outcome: .dispatched)
        } catch {
            let message = String(describing: error)
            lastError = message
            record(category: category, label: label, detail: detail, outcome: .failed(message))
        }
    }

    private func record(
        category: HapticEventCategory,
        label: String,
        detail: String,
        outcome: HapticEventOutcome
    ) {
        let entry = HapticEventEntry(
            id: nextEventId,
            timestamp: Date(),
            category: category,
            label: label,
            detail: detail,
            outcome: outcome
        )
        nextEventId += 1
        events.insert(entry, at: 0)
        if events.count > Self.maxHistoryCount {
            events.removeLast(events.count - Self.maxHistoryCount)
        }
    }
}
