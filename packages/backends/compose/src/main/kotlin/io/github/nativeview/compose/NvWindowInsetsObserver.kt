package io.github.nativeview.compose

import android.os.Build
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.IntState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import io.github.nativeview.android.internal.NvWindowInsetsBridge
import io.github.nativeview.host.WindowEvents

private data class WindowInsetsSample(
    val topDp: Float,
    val rightDp: Float,
    val bottomDp: Float,
    val leftDp: Float,
    val imeBottomDp: Float,
)

/**
 * Isolated zero-recomposition observer that tracks Compose `WindowInsets.ime` and
 * `WindowInsets.systemBars.union(WindowInsets.displayCutout)` strictly inside `snapshotFlow`
 * (never reading inset state during composition) and forwards deduplicated 8B/16B payloads into
 * [NvSurfaceController.pushHostEvent].
 */
@Composable
internal fun NvWindowInsetsObserver(
    controller: NvSurfaceController,
    surfaceBottomInWindowPx: IntState? = null,
) {
    val view = LocalView.current
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current
    val ime = WindowInsets.ime
    val safeArea = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    val osAdjustsResize = remember(view) {
        NvWindowInsetsBridge.detectOsAdjustsResize(NvWindowInsetsBridge.windowSoftInputMode(view.context))
    }
    // One deduplicating publisher for the per-frame animation and the settled insets.
    val publisher = remember(controller) {
        WindowEvents.InsetsPublisher { service, event, payload -> controller.pushHostEvent(service, event, payload) }
    }
    val pxScale = if (density.density > 0f) density.density else 1f
    val loc = remember { IntArray(2) }
    // The window-bottom IME inset (px) as the dp it occludes of this surface.
    fun localImeDp(rawImePx: Int): Float {
        if (rawImePx <= 0) return 0f
        val surfaceBottom = surfaceBottomInWindowPx?.intValue ?: 0
        val rootHeight = view.rootView?.height ?: 0
        val px = when {
            rootHeight > 0 && surfaceBottom > 0 ->
                NvWindowInsetsBridge.clampLocalBottomOcclusionPx(surfaceBottom, rootHeight, rawImePx)
            rootHeight > 0 && view.height > 0 -> {
                view.getLocationInWindow(loc)
                NvWindowInsetsBridge.clampLocalBottomOcclusionPx(loc[1] + view.height, rootHeight, rawImePx)
            }
            else -> rawImePx.toFloat()
        }
        return px / pxScale
    }

    // API 30+: per-frame WindowInsetsAnimationCompat.Callback so KeyboardInsets.height updates
    // smoothly on every frame during IME show/hide transitions and interactive scroll drags.
    DisposableEffect(controller, view, density, osAdjustsResize, surfaceBottomInWindowPx) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            ViewCompat.setWindowInsetsAnimationCallback(
                view,
                object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    override fun onProgress(
                        insets: WindowInsetsCompat,
                        runningAnimations: MutableList<WindowInsetsAnimationCompat>,
                    ): WindowInsetsCompat {
                        if (runningAnimations.any { (it.typeMask and WindowInsetsCompat.Type.ime()) != 0 }) {
                            val imeDp = localImeDp(insets.getInsets(WindowInsetsCompat.Type.ime()).bottom)
                            publisher.keyboard(imeDp, imeDp > 0.5f, 0, osAdjustsResize)
                        }
                        return insets
                    }
                },
            )
            onDispose { ViewCompat.setWindowInsetsAnimationCallback(view, null) }
        } else {
            onDispose {}
        }
    }

    LaunchedEffect(controller, view, density, layoutDirection, ime, safeArea, osAdjustsResize, surfaceBottomInWindowPx) {
        snapshotFlow {
            WindowInsetsSample(
                topDp = safeArea.getTop(density) / pxScale,
                rightDp = safeArea.getRight(density, layoutDirection) / pxScale,
                bottomDp = safeArea.getBottom(density) / pxScale,
                leftDp = safeArea.getLeft(density, layoutDirection) / pxScale,
                imeBottomDp = localImeDp(ime.getBottom(density)),
            )
        }.collect { sample ->
            publisher.safeArea(sample.topDp, sample.rightDp, sample.bottomDp, sample.leftDp)
            publisher.keyboard(sample.imeBottomDp, sample.imeBottomDp > 0.5f, 0, osAdjustsResize)
            NvWindowInsetsBridge.publishDisplayCutout(view, view.rootWindowInsets, pxScale, publisher)
        }
    }
}
