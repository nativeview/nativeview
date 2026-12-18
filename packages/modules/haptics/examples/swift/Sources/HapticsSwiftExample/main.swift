import CNvAbi
import Foundation
import NativeViewHapticsApple
import NativeViewHost

private final class ExampleHapticsProvider: HapticsProvider, @unchecked Sendable {
    private let log = NvLockedState<[String]>([])

    func impact(surface _: NvSurfaceToken, style: ImpactStyle) throws {
        log.withLock { $0.append("impact:\(style.rawValue)") }
    }
    func notification(surface _: NvSurfaceToken, kind: NotificationHaptic) throws {
        log.withLock { $0.append("notification:\(kind.rawValue)") }
    }
    func selection(surface _: NvSurfaceToken) throws {
        log.withLock { $0.append("selection") }
    }
    func interaction(surface _: NvSurfaceToken, kind: InteractionHaptic) throws {
        log.withLock { $0.append("interaction:\(kind.rawValue)") }
    }
    func prepare(surface _: NvSurfaceToken, style: HapticStyle) throws {
        log.withLock { $0.append("prepare:\(style.rawValue)") }
    }
    var count: Int { log.withLock { $0.count } }
}

@main
struct HapticsSwiftExample {
    static func main() throws {
        // Register a standalone provider (in an iOS/macOS app, register AppleHapticsHost()).
        let provider = ExampleHapticsProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: HapticsDirectConstants.serviceId)

        // #region quickstart
        let haptics = HapticsClient()

        try haptics.prepare(.impactMedium)
        try haptics.impact(.medium)
        try haptics.notification(.success)
        try haptics.selection()
        try haptics.interaction(.toggleOn)
        // #endregion quickstart

        precondition(provider.count == 5, "expected 5 haptic triggers")
        print("Swift HapticsClient example passed (\(provider.count) events)")
    }
}
