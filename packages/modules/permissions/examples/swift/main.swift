import NativeViewPermissionsApple
import Foundation

func checkAccess() async throws -> Bool {
    // #region check
    let access = try await PermissionsClient().check(.camera)
    let video = access == .granted
    // #endregion check
    return video
}

print(try await checkAccess())
