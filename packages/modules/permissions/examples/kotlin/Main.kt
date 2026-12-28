package io.github.nativeview.permissions.example

import io.github.nativeview.hybrid.*

suspend fun main() {
    // #region check
    val access = PermissionsClient().check(Permission.Camera)
    val video = access == PermissionState.Granted
    // #endregion check
    println(video)
}
