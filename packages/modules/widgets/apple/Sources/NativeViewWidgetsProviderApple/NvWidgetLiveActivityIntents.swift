#if canImport(AppIntents) && canImport(ActivityKit) && os(iOS)
import AppIntents
import Foundation

/// Dedicated `LiveActivityIntent` for ActivityKit Live Activity buttons and toggles.
///
/// Kept separate from `NvWidgetActionIntent` because conforming to `LiveActivityIntent` adds
/// Apple's `SessionStartingAction` system protocol, which routes execution into the host `.app`
/// process rather than running in-process inside a WidgetKit `.appex`.
@available(iOS 17, *)
public struct NvLiveActivityActionIntent: NvWidgetActionIntentProtocol, LiveActivityIntent {
    public static let title: LocalizedStringResource = "Run Live Activity Action"
    public static let openAppWhenRun: Bool = false
    public static let isDiscoverable: Bool = false

    @Parameter(title: "Action ID")
    public var actionId: String

    @Parameter(title: "Schema Hash")
    public var schemaHash: String

    @Parameter(title: "Payload")
    public var payloadB64: String

    @Parameter(title: "Has Toggle Value")
    public var hasToggleValue: Bool

    @Parameter(title: "Toggle Value")
    public var toggleValue: Bool

    public init() {
        self.actionId = "0"
        self.schemaHash = "0"
        self.payloadB64 = ""
        self.hasToggleValue = false
        self.toggleValue = false
    }
}
#endif
