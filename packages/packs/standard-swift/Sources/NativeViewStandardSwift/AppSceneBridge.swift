import AppSceneHybridAbi
import Foundation
import NativeViewHostAbi
import NativeViewAppSceneApple

/// Thin RAII bridge registering `NvAppSceneAppleHost` onto an `NvRuntimeSession`.
public final class NvAppSceneBridge: NvDirectSessionBridge<NvAppSceneAppleHost, AppSceneHostRegistration> {
    public init(delegate: NvAppSceneSurfaceDelegate? = nil) {
        let host = NvAppSceneAppleHost(delegate: delegate)
        super.init(
            host: host,
            registration: AppSceneHostRegistration(host),
            setSink: { $0.setEventSink($1) },
            shutdown: { $0.shutdown() },
            register: { $0.register(with: $1, unregister: $2, wireRegister: $3) },
            unregister: { $0.unregister() }
        )
    }
}
