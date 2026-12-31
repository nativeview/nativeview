package io.github.nativeview.compose

import android.app.Activity
import android.content.res.Configuration
import android.view.View
import android.view.ViewTreeObserver
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.nativeview.android.internal.NvPrivacyScreen
import io.github.nativeview.android.internal.NvSystemBars
import io.github.nativeview.android.internal.NvWindowAppearance
import io.github.nativeview.host.WindowEvents

/** Seed appearance and text-scale traits before the first render. Configuration changes keep the observer. */
@Composable
internal fun NvWindowAppearanceEffect(controller: NvSurfaceController) {
    val context = LocalContext.current
    val configuration = LocalConfiguration.current
    val appearance = controller.appearance
    val dark = NvWindowAppearance.isDark(configuration)
    val textScale = NvWindowAppearance.textScale(context, configuration)
    val window = remember(appearance, LocalView.current, context) {
        object { var attachment: NvWindowAppearance.Attachment? = null }
    }
    DisposableEffect(window) {
        val attachment = appearance.attach(context, configuration)
        window.attachment = attachment
        onDispose { attachment.close() }
    }
    SideEffect {
        window.attachment?.onNightModeChanged(dark)
        window.attachment?.onTextScaleChanged(textScale)
    }
}

/**
 * Styles the hosting window's status and navigation bar icons from the `color_scheme` scene fact
 * ([NvScene.colorScheme]): light icons over a dark app, dark icons over a light one, and the OS
 * night mode when the app declares no scheme.
 */
@Composable
internal fun NvSystemBarAppearance(colorScheme: Int) {
    val view = LocalView.current
    val bars = remember(view) { NvSystemBars() }
    val nightMode = LocalConfiguration.current.uiMode and Configuration.UI_MODE_NIGHT_MASK
    LaunchedEffect(bars, colorScheme, nightMode) {
        bars.update(view, colorScheme)
        bars.reapply(view)
        view.post { bars.reapply(view) }
    }
}

/** Programmatically enables or clears `WindowManager.LayoutParams.FLAG_SECURE` on [activity]. */
fun setPrivacyScreenEnabled(activity: Activity?, enabled: Boolean) {
    NvPrivacyScreen.setPrivacyScreenEnabled(activity, enabled)
}

/**
 * Resets [publisher] deduplication, dispatches fresh `WindowInsetsCompat.Type.systemBars() | displayCutout()`
 * safe-area insets (falling back to [cachedSafeAreaDp] only on null/pre-layout transient zeros,
 * while honoring authoritative zero insets in immersive fullscreen / Freeform windows), and calls
 * `ViewCompat.requestApplyInsets` on both decor/root and [view].
 */
internal fun repropagateComposeSafeAreaInsets(
    view: View,
    density: Float,
    publisher: WindowEvents.InsetsPublisher,
    cachedSafeAreaDp: FloatArray,
): Boolean {
    val scale = if (density.isFinite() && density > 0f) density else 1f
    publisher.reset()
    val rootView = view.rootView
    val rootCompat = ViewCompat.getRootWindowInsets(view)
        ?: rootView?.takeIf { it !== view }?.let(ViewCompat::getRootWindowInsets)
    var pushedNonZero = false
    if (rootCompat != null) {
        val safe = rootCompat.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
        val top = safe.top / scale
        val right = safe.right / scale
        val bottom = safe.bottom / scale
        val left = safe.left / scale
        val nonZero = top > 0f || right > 0f || bottom > 0f || left > 0f
        val laidOut = view.isLaidOut && view.width > 0 && view.height > 0
        if (nonZero) {
            cachedSafeAreaDp[0] = top
            cachedSafeAreaDp[1] = right
            cachedSafeAreaDp[2] = bottom
            cachedSafeAreaDp[3] = left
            cachedSafeAreaDp[4] = 1f
            publisher.safeArea(top, right, bottom, left)
            pushedNonZero = true
        } else if (!laidOut && cachedSafeAreaDp[4] > 0f) {
            publisher.safeArea(cachedSafeAreaDp[0], cachedSafeAreaDp[1], cachedSafeAreaDp[2], cachedSafeAreaDp[3])
            pushedNonZero = true
        } else {
            if (laidOut) cachedSafeAreaDp[4] = 0f
            publisher.safeArea(0f, 0f, 0f, 0f)
        }
    } else if (cachedSafeAreaDp[4] > 0f) {
        publisher.safeArea(cachedSafeAreaDp[0], cachedSafeAreaDp[1], cachedSafeAreaDp[2], cachedSafeAreaDp[3])
        pushedNonZero = true
    }
    if (rootView != null && rootView !== view) ViewCompat.requestApplyInsets(rootView)
    ViewCompat.requestApplyInsets(view)
    return pushedNonZero
}

/**
 * Observes lifecycle (`ON_START` / `ON_RESUME`), window focus return (notification shade,
 * split-screen divider, nav-mode switches), and configuration (`uiMode`, `orientation`, `densityDpi`)
 * changes to re-propagate bottom safe-area insets cleanly with a single push on initial mount.
 */
@Composable
internal fun NvSafeAreaRepropagator(
    controller: NvSurfaceController,
    view: View,
    pxScale: Float,
    publisher: WindowEvents.InsetsPublisher,
    cachedSafeAreaDp: FloatArray,
) {
    val lifecycleOwner = LocalLifecycleOwner.current
    val configuration = LocalConfiguration.current
    val lastConfig = remember(controller, view) {
        intArrayOf(configuration.uiMode, configuration.orientation, configuration.densityDpi)
    }

    DisposableEffect(controller, view, pxScale, lifecycleOwner) {
        val lifecycle = lifecycleOwner.lifecycle
        if (!lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            repropagateComposeSafeAreaInsets(view, pxScale, publisher, cachedSafeAreaDp)
        }
        val observer = LifecycleEventObserver { _, event ->
            val shouldPush = event == Lifecycle.Event.ON_RESUME ||
                (event == Lifecycle.Event.ON_START && !lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED))
            if (shouldPush) repropagateComposeSafeAreaInsets(view, pxScale, publisher, cachedSafeAreaDp)
        }
        val onFocus = ViewTreeObserver.OnWindowFocusChangeListener { hasFocus ->
            if (hasFocus) repropagateComposeSafeAreaInsets(view, pxScale, publisher, cachedSafeAreaDp)
        }
        lifecycle.addObserver(observer)
        val vto = view.viewTreeObserver
        if (vto.isAlive) vto.addOnWindowFocusChangeListener(onFocus)
        onDispose {
            lifecycle.removeObserver(observer)
            val live = if (vto.isAlive) vto else view.viewTreeObserver
            if (live.isAlive) live.removeOnWindowFocusChangeListener(onFocus)
        }
    }

    LaunchedEffect(controller, view, pxScale, configuration.uiMode, configuration.orientation, configuration.densityDpi) {
        if (lastConfig[0] == configuration.uiMode &&
            lastConfig[1] == configuration.orientation &&
            lastConfig[2] == configuration.densityDpi
        ) {
            return@LaunchedEffect
        }
        if (lastConfig[1] != configuration.orientation || lastConfig[2] != configuration.densityDpi) {
            cachedSafeAreaDp[4] = 0f
        }
        lastConfig[0] = configuration.uiMode
        lastConfig[1] = configuration.orientation
        lastConfig[2] = configuration.densityDpi
        repropagateComposeSafeAreaInsets(view, pxScale, publisher, cachedSafeAreaDp)
    }
}
