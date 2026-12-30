package io.github.nativeview.app_lifecycle.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.*

private class DemoAppLifecycleProvider : AppLifecycleProvider {
    private val guards = mutableMapOf<Long, String>()
    private var nextId = 1L

    override fun capabilities(surfaceToken: Long) =
        LifecycleCapabilities(supportsVisibility = true, supportsBeforeUnload = true)

    override fun state(surfaceToken: Long) = LifecycleSnapshot(
        state = AppState.Active,
        visibility = VisibilityState.Visible,
        hasUnloadGuard = guards.isNotEmpty(),
        activeGuardCount = guards.size,
    )

    override fun registerUnloadGuard(surfaceToken: Long, reason: String): Long {
        val id = nextId++
        guards[id] = reason
        return id
    }

    override fun unregisterUnloadGuard(surfaceToken: Long, guardId: Long) = guards.remove(guardId) != null
    override fun scheduleBackgroundTask(surfaceToken: Long, request: BackgroundTaskRequest) = false
    override fun cancelBackgroundTask(surfaceToken: Long, taskId: String) = false
    override fun cancelAllBackgroundTasks(surfaceToken: Long) {}
    override fun completeBackgroundTask(surfaceToken: Long, executionId: Long, outcome: BackgroundTaskOutcome) {}
}

fun main() {
    NvServiceRegistry.registerProvider(AppLifecycleDirectConstants.SERVICE_ID, DemoAppLifecycleProvider())
    try {
        // #region state
        val client = AppLifecycleClient()
        val snapshot = client.state()
        // #endregion state

        check(snapshot.state == AppState.Active && snapshot.visibility == VisibilityState.Visible)
        val guard = client.registerUnloadGuard("Unsaved changes")
        check(client.state() == snapshot.copy(hasUnloadGuard = true, activeGuardCount = 1))
        check(client.unregisterUnloadGuard(guard))
        check(client.state() == snapshot)
        println("Kotlin AppLifecycleClient example passed: ${snapshot.state}")
    } finally {
        NvServiceRegistry.clear()
    }
}
