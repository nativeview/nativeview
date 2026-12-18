import Foundation
import NativeViewHost
import NativeViewSystemEnvApple

/// Minimal transport bridging a push notification into `SystemEnvClient.themeChanged`.
/// In a runtime-hosted app, pass `NvRuntimeRouterTransport(api:handle:)`.
private final class ExampleSystemEnvTransport: NvServiceTransport, @unchecked Sendable {
    private let cont = NvLockedState<AsyncStream<NvRawHostEvent>.Continuation?>(nil)

    func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { c in
            cont.withLock { $0 = c }
            c.onTermination = { [weak self] _ in self?.cont.withLock { $0 = nil } }
        }
    }

    func pushTheme(_ snapshot: RawThemeSnapshot) throws {
        var w = WireWriter()
        try SystemEnvThemeChangedEvent(snapshot: snapshot).encodeWire(into: &w)
        let ev = NvRawHostEvent(
            serviceId: SystemEnvDirectConstants.serviceId,
            eventId: SystemEnvDirectConstants.eventThemeChanged,
            flags: nvDirectEventFlagRetained,
            payload: w.bytes
        )
        cont.withLock { $0 }?.yield(ev)
    }
}

@main
struct SystemEnvSwiftExample {
    static func main() async throws {
        // Register the Apple provider and event transport at app startup.
        let transport = ExampleSystemEnvTransport()
        NvServiceRegistry.shared.registerProvider(AppleSystemEnvHost(), for: SystemEnvDirectConstants.serviceId)
        NvServiceRegistry.shared.setDefaultTransport(transport)

        // #region quickstart
        let systemEnv = SystemEnvClient()
        let theme = try systemEnv.getTheme()
        let locale = try systemEnv.getLocale()

        let stream = systemEnv.themeChanged
        let listener = Task<RawColorScheme?, Error> {
            for try await event in stream {
                return event.snapshot.colorScheme
            }
            return nil
        }
        // #endregion quickstart

        precondition(!locale.language.isEmpty, "expected OS locale")
        try transport.pushTheme(RawThemeSnapshot(colorScheme: .dark, contrast: .high, fontScaleX1000: 1200, scaleFactorX100: 200))
        let received = try await listener.value
        precondition(received == .dark, "expected dark theme event")
        print("Swift SystemEnvClient example passed: osTheme=\(theme.colorScheme), locale=\(locale.tag)")
    }
}
