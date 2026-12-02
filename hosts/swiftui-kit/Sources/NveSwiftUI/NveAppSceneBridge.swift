import AppSceneHybridAbi
import Foundation
import NveAppSceneApple

/// Thin RAII bridge registering `NveAppSceneAppleHost` onto an `NveRuntimeSession`.
public final class NveAppSceneBridge: NveDirectSessionBridge<NveAppSceneAppleHost, AppSceneHostRegistration> {
    public init(delegate: NveAppSceneSurfaceDelegate? = nil) {
        let host = NveAppSceneAppleHost(delegate: delegate)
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
