import NativeViewNetworkApple
import Foundation

func checkAccess() async throws -> Bool {
    // #region check
    let route = try NetworkClient().status()
    let download = route.online && !route.constrained && !route.metered && !route.expensive
    // #endregion check
    return download
}

print(try await checkAccess())
