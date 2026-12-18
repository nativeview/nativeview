package io.github.nativeview.widgets.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.ActiveLiveActivityInfo
import io.github.nativeview.hybrid.ActiveWidgetInfo
import io.github.nativeview.hybrid.LiveActivityCapabilities
import io.github.nativeview.hybrid.LiveActivityEndRequest
import io.github.nativeview.hybrid.LiveActivityStartRequest
import io.github.nativeview.hybrid.LiveActivityUpdateRequest
import io.github.nativeview.hybrid.WidgetsHostClient
import io.github.nativeview.hybrid.WidgetsHostDirectConstants
import io.github.nativeview.hybrid.WidgetsHostProvider

private class DemoWidgetsHostProvider : WidgetsHostProvider {
    val reloads = mutableListOf<String?>()
    override fun reloadTimelines(surfaceToken: Long, kind: String?) { reloads.add(kind) }
    override fun activeWidgets(surfaceToken: Long) = listOf(ActiveWidgetInfo("todos", 1, "todos:0", null))
    override fun sharedContainerDir(surfaceToken: Long) = "/tmp/nv-widgets-demo"
    override fun startLiveActivity(surfaceToken: Long, req: LiveActivityStartRequest) = "act-1"
    override fun updateLiveActivity(surfaceToken: Long, req: LiveActivityUpdateRequest) {}
    override fun endLiveActivity(surfaceToken: Long, req: LiveActivityEndRequest) {}
    override fun liveActivityCapabilities(surfaceToken: Long) = LiveActivityCapabilities(
        supported = true, enabled = true, promotedEnabled = true,
        supportsProgressStyle = true, supportsRemotePush = true,
        reserved0 = 0, reserved1 = 0, reserved2 = 0,
    )
    override fun activeLiveActivities(surfaceToken: Long): List<ActiveLiveActivityInfo> = emptyList()
}

fun main() {
    val provider = DemoWidgetsHostProvider()
    NvServiceRegistry.registerProvider(WidgetsHostDirectConstants.SERVICE_ID, provider)

    // #region quickstart
    val widgets = WidgetsHostClient()
    val dir = widgets.sharedContainerDir()
    widgets.reloadTimelines("todos")
    val active = widgets.activeWidgets()
    // #endregion quickstart

    check(dir == "/tmp/nv-widgets-demo" && active.size == 1 && provider.reloads == listOf("todos"))
    NvServiceRegistry.clear()
    println("Kotlin WidgetsHostClient example passed")
}
