import Foundation
import NativeViewLocationApple

func startBalancedWatch() throws -> UInt32? {
    // #region watch
    let client = LocationClient()
    guard try client.authorizationStatus() == .granted else { return nil }
    return try client.startWatch(config: WatchConfig(
        distanceFilterM: 25.0, minIntervalMs: 1000, timeoutMs: 10000,
        accuracy: .balanced, reserved0: 0, reserved1: 0, reserved2: 0, reserved3: 0
    ))
    // #endregion watch
}

_ = try startBalancedWatch()
