import Foundation
import NativeViewAppLifecycleApple

func readLifecycleState() throws {
    // #region state
    let client = AppLifecycleClient()
    let snapshot = try client.state()
    _ = snapshot.state
    // #endregion state
}

try readLifecycleState()
