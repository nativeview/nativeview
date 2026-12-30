package io.github.nativeview.permissions.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

private class DemoPermissionsProvider : PermissionsProvider {
    override fun check(
        surfaceToken: Long,
        requestId: Long,
        permission: Permission,
        onDone: (Int, PermissionState?) -> Unit,
    ) {
        val state = if (permission == Permission.Camera) PermissionState.Granted else PermissionState.Unsupported
        onDone(ModStatus.OK.code, state)
    }

    override fun request(
        surfaceToken: Long,
        requestId: Long,
        permission: Permission,
        onDone: (Int, PermissionState?) -> Unit,
    ) = check(surfaceToken, requestId, permission, onDone)

    override fun openAppSettings(surfaceToken: Long, requestId: Long, onDone: (Int, Boolean?) -> Unit) =
        onDone(ModStatus.OK.code, false)
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(PermissionsDirectConstants.SERVICE_ID, DemoPermissionsProvider())
    try {
        // #region check
        val access = PermissionsClient().check(Permission.Camera)
        val video = access == PermissionState.Granted
        // #endregion check

        check(video)
        check(PermissionsClient().check(Permission.Microphone) == PermissionState.Unsupported)
        println("Kotlin PermissionsClient example passed: camera=$access")
    } finally {
        NvServiceRegistry.clear()
    }
}
