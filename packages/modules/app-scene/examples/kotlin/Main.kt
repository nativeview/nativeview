package io.github.nativeview.appscene.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppProgress
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.AppSceneClient
import io.github.nativeview.hybrid.AppSceneDirectConstants
import io.github.nativeview.hybrid.AppSceneProvider
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FlyoutReanchorSpec
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole

private class DemoAppSceneProvider : AppSceneProvider {
    private var nextId = 1
    val surfaces = mutableMapOf<Int, SurfaceOpenSpec>()

    override fun capabilities(surfaceToken: Long) = AppSceneCapabilities(supportsMultiSurface = true)
    override fun setAppPresence(surfaceToken: Long, presence: AppPresence) {}
    override fun setAppBadge(surfaceToken: Long, label: String?) {}
    override fun setAppProgress(surfaceToken: Long, progress: AppProgress) {}
    override fun requestAppQuit(surfaceToken: Long) {}
    override fun openSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int {
        val id = nextId++
        surfaces[id] = spec
        return id
    }
    override fun toggleSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int? = openSurface(surfaceToken, spec)
    override fun closeSurface(surfaceToken: Long, surfaceId: Int, force: Boolean) { surfaces.remove(surfaceId) }
    override fun focusSurface(surfaceToken: Long, surfaceId: Int) {}
    override fun setSurfaceTitle(surfaceToken: Long, surfaceId: Int, title: String) {}
    override fun setSurfaceBounds(surfaceToken: Long, surfaceId: Int, bounds: ScreenRect) {}
    override fun setSurfaceState(surfaceToken: Long, surfaceId: Int, state: SceneState) {}
    override fun reanchorFlyout(surfaceToken: Long, spec: FlyoutReanchorSpec) {}
    override fun respondCloseRequest(surfaceToken: Long, surfaceId: Int, allow: Boolean) {}
    override fun listDisplays(surfaceToken: Long): List<DisplayInfo> = emptyList()
}

fun main() {
    val provider = DemoAppSceneProvider()
    NvServiceRegistry.registerProvider(AppSceneDirectConstants.SERVICE_ID, provider)
    try {
        // #region quickstart
        val scene = AppSceneClient()

        val caps = scene.capabilities()
        if (!caps.supportsMultiSurface) return

        val spec = SurfaceOpenSpec(
            surfaceKey = "settings",
            singleton = true,
            role = SurfaceRole.Secondary,
            title = "Settings",
            initialBounds = ScreenRect(120f, 80f, 640f, 480f),
            flags = 0x3,
        )
        val sid = scene.openSurface(spec)
        scene.setSurfaceTitle(sid, "Preferences")
        scene.closeSurface(sid, force = true)
        // #endregion quickstart

        check(provider.surfaces.isEmpty())
        println("Kotlin AppSceneClient example passed: sid=$sid")
    } finally {
        NvServiceRegistry.clear()
    }
}
