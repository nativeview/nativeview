package io.github.nativeview.android.jni

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AppPresence
import io.github.nativeview.hybrid.AppProgress
import io.github.nativeview.hybrid.AppSceneCapabilities
import io.github.nativeview.hybrid.AppSceneProvider
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FlyoutReanchorSpec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HapticsProvider
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic
import io.github.nativeview.hybrid.SceneState
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.SurfaceOpenSpec
import java.util.concurrent.atomic.AtomicInteger

internal class HapticsFixture(private val hapticsCalls: AtomicInteger) : HapticsProvider {
    override fun impact(surfaceToken: Long, style: ImpactStyle) { hapticsCalls.incrementAndGet() }
    override fun notification(surfaceToken: Long, kind: NotificationHaptic) { hapticsCalls.incrementAndGet() }
    override fun selection(surfaceToken: Long) {
        throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "selection unsupported")
    }
    override fun interaction(surfaceToken: Long, kind: InteractionHaptic) { hapticsCalls.incrementAndGet() }
    override fun prepare(surfaceToken: Long, style: HapticStyle) { hapticsCalls.incrementAndGet() }
}

internal object AppSceneFixture : AppSceneProvider {
    override fun capabilities(surfaceToken: Long): AppSceneCapabilities = AppSceneCapabilities(
        supportsMultiSurface = true,
        supportsAccessoryMode = false,
        supportsAnchoredFlyout = true,
        supportsStatusItemAnchor = false,
        supportsGlobalPositioning = false,
        supportsSheet = true,
        supportsPip = true,
        supportsBackdropMaterial = false,
        supportsAppBadge = true,
    )
    override fun setAppPresence(surfaceToken: Long, presence: AppPresence) {}
    override fun setAppBadge(surfaceToken: Long, label: String?) {}
    override fun setAppProgress(surfaceToken: Long, progress: AppProgress) {}
    override fun requestAppQuit(surfaceToken: Long) {}
    override fun openSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int = 1
    override fun toggleSurface(surfaceToken: Long, spec: SurfaceOpenSpec): Int? = 1
    override fun closeSurface(surfaceToken: Long, surfaceId: Int, force: Boolean) {}
    override fun focusSurface(surfaceToken: Long, surfaceId: Int) {}
    override fun setSurfaceTitle(surfaceToken: Long, surfaceId: Int, title: String) {}
    override fun setSurfaceBounds(surfaceToken: Long, surfaceId: Int, bounds: ScreenRect) {}
    override fun setSurfaceState(surfaceToken: Long, surfaceId: Int, state: SceneState) {}
    override fun reanchorFlyout(surfaceToken: Long, spec: FlyoutReanchorSpec) {}
    override fun respondCloseRequest(surfaceToken: Long, surfaceId: Int, allow: Boolean) {}
    override fun listDisplays(surfaceToken: Long): List<DisplayInfo> = emptyList()
}
