import Foundation
import NativeViewSensorsApple

func startAttitudeStream() throws -> UInt32? {
    // #region stream
    let client = SensorsClient()
    guard try client.availability(kind: .attitude) == .available else { return nil }
    return try client.subscribe(kind: .attitude, intervalMs: 20)
    // #endregion stream
}

_ = try startAttitudeStream()
