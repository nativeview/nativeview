#if NV_WIDGETS_CHRONO_EXPERIMENTAL
import Foundation
#if canImport(AppIntents)
import AppIntents
#endif
#if canImport(WidgetKit)
import WidgetKit
#endif

/// Runtime handler invoked when a user taps an `ArchivableButtonAppIntentModifier` hotspot in a
/// compiled `.chrono-timeline` widget.
public enum NvChronoActionRouter {
    private final class Box: @unchecked Sendable {
        private let lock = NSLock()
        private var handler: (@Sendable (String, String) async -> Void)?

        func set(_ fn: (@Sendable (String, String) async -> Void)?) {
            lock.lock()
            handler = fn
            lock.unlock()
        }

        func get() -> (@Sendable (String, String) async -> Void)? {
            lock.lock()
            let fn = handler
            lock.unlock()
            return fn
        }
    }

    private static let box = Box()

    public static func register(handler: @escaping @Sendable (String, String) async -> Void) {
        box.set(handler)
    }

    internal static func dispatch(actionId: String, payload: String) async {
        if let handler = box.get() {
            await handler(actionId, payload)
        }
    }
}

#if canImport(AppIntents)
/// Generic `AppIntent` targeted by `ArchivableButtonAppIntentModifier` hotspots in experimental
/// `.chrono-timeline` widgets.
@available(iOS 17, macOS 14, tvOS 17, watchOS 10, *)
public struct NvChronoActionIntent: AppIntent {
    public static let title: LocalizedStringResource = "Run NativeView Chrono Action"
    public static let openAppWhenRun: Bool = false

    @Parameter(title: "Action ID")
    public var actionId: String

    @Parameter(title: "Payload")
    public var payload: String

    public init() {
        self.actionId = ""
        self.payload = ""
    }

    public init(actionId: String, payload: String = "") {
        self.actionId = actionId
        self.payload = payload
    }

    public func perform() async throws -> some IntentResult {
        await NvChronoActionRouter.dispatch(actionId: actionId, payload: payload)
        #if canImport(WidgetKit)
        WidgetCenter.shared.reloadAllTimelines()
        #endif
        return .result()
    }
}

/// `AppIntentsPackage` exporting [`NvChronoActionIntent`] so consumer `.appex` targets include it
/// in `Metadata.appintents`.
@available(iOS 17, macOS 14, tvOS 17, watchOS 10, *)
public struct NvChronoExperimentalAppIntentsPackage: AppIntentsPackage {
    public init() {}
}
#endif
#endif
