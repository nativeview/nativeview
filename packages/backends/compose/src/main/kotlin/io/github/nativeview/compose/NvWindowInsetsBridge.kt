package io.github.nativeview.compose

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.view.WindowManager
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.IntState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import io.github.nativeview.host.generated.NvAbi

/**
 * Pure encoding & mode-detection helpers for canonical `NV_SERVICE_WINDOW` inset pushes from
 * Jetpack Compose surfaces.
 */
internal object NvWindowInsetsBridge {
    /** Returns `true` when the host window uses legacy `SOFT_INPUT_ADJUST_RESIZE`. */
    @Suppress("DEPRECATION")
    fun detectOsAdjustsResize(softInputMode: Int): Boolean {
        val adjust = softInputMode and WindowManager.LayoutParams.SOFT_INPUT_MASK_ADJUST
        return adjust == WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
    }

    /** Clamps a window-bottom IME inset (px) to the portion overlapping a surface ending at [viewBottomInWindow]. */
    fun clampLocalBottomOcclusionPx(viewBottomInWindow: Int, rootHeightPx: Int, imeBottomPx: Int): Float {
        if (imeBottomPx <= 0 || rootHeightPx <= 0) return 0f
        val belowViewPx = (rootHeightPx - viewBottomInWindow).coerceAtLeast(0)
        return (imeBottomPx - belowViewPx).toFloat().coerceAtLeast(0f)
    }

    /** Encodes canonical 8-byte LE `NV_EVENT_WINDOW_KEYBOARD_INSETS` payload into [out]. */
    fun encodeKeyboardInsetsLe(heightDp: Float, durationMs: Int, flags: Int, out: ByteArray) {
        val h = if (heightDp.isFinite() && heightDp > 0f) heightDp else 0f
        val dur = durationMs.coerceIn(0, 65535)
        val effFlags = if (h > 0f) flags else (flags and NvAbi.KEYBOARD_INSET_FLAG_VISIBLE.inv())
        writeF32Le(out, 0, h)
        writeU16Le(out, 4, dur)
        writeU16Le(out, 6, effFlags)
    }

    /** Encodes canonical 16-byte LE `NV_EVENT_WINDOW_SAFE_AREA_INSETS` payload into [out]. */
    fun encodeSafeAreaInsetsLe(topDp: Float, rightDp: Float, bottomDp: Float, leftDp: Float, out: ByteArray) {
        writeF32Le(out, 0, sanitizeNonNeg(topDp))
        writeF32Le(out, 4, sanitizeNonNeg(rightDp))
        writeF32Le(out, 8, sanitizeNonNeg(bottomDp))
        writeF32Le(out, 12, sanitizeNonNeg(leftDp))
    }

    internal fun windowSoftInputMode(context: Context): Int {
        var c: Context? = context
        while (c is ContextWrapper) {
            if (c is Activity) {
                return c.window?.attributes?.softInputMode ?: 0
            }
            c = c.baseContext
        }
        return 0
    }

    private fun sanitizeNonNeg(v: Float): Float = if (v.isFinite() && v > 0f) v else 0f

    private fun writeU16Le(dst: ByteArray, off: Int, v: Int) {
        dst[off] = (v and 0xFF).toByte()
        dst[off + 1] = ((v ushr 8) and 0xFF).toByte()
    }

    private fun writeF32Le(dst: ByteArray, off: Int, v: Float) {
        val bits = java.lang.Float.floatToRawIntBits(v)
        dst[off] = (bits and 0xFF).toByte()
        dst[off + 1] = ((bits ushr 8) and 0xFF).toByte()
        dst[off + 2] = ((bits ushr 16) and 0xFF).toByte()
        dst[off + 3] = ((bits ushr 24) and 0xFF).toByte()
    }
}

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

    LaunchedEffect(controller, view, density, layoutDirection, ime, safeArea, osAdjustsResize, surfaceBottomInWindowPx) {
        val kbBuf = ByteArray(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES)
        val lastKb = ByteArray(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES)
        var hasLastKb = false
        val safeBuf = ByteArray(NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES)
        val lastSafe = ByteArray(NvAbi.WINDOW_SAFE_AREA_INSETS_BYTES)
        var hasLastSafe = false
        val locInWindow = IntArray(2)
        val pxScale = if (density.density > 0f) density.density else 1f

        snapshotFlow {
            val rawImePx = ime.getBottom(density)
            val surfaceBottom = surfaceBottomInWindowPx?.intValue ?: 0
            val localImePx = if (rawImePx > 0) {
                val rootHeight = view.rootView?.height ?: 0
                if (rootHeight > 0 && surfaceBottom > 0) {
                    NvWindowInsetsBridge.clampLocalBottomOcclusionPx(surfaceBottom, rootHeight, rawImePx)
                } else if (rootHeight > 0 && view.height > 0) {
                    view.getLocationInWindow(locInWindow)
                    NvWindowInsetsBridge.clampLocalBottomOcclusionPx(locInWindow[1] + view.height, rootHeight, rawImePx)
                } else {
                    rawImePx.toFloat()
                }
            } else {
                0f
            }
            WindowInsetsSample(
                topDp = safeArea.getTop(density) / pxScale,
                rightDp = safeArea.getRight(density, layoutDirection) / pxScale,
                bottomDp = safeArea.getBottom(density) / pxScale,
                leftDp = safeArea.getLeft(density, layoutDirection) / pxScale,
                imeBottomDp = localImePx / pxScale,
            )
        }.collect { sample ->
            NvWindowInsetsBridge.encodeSafeAreaInsetsLe(sample.topDp, sample.rightDp, sample.bottomDp, sample.leftDp, safeBuf)
            if (!hasLastSafe || !lastSafe.contentEquals(safeBuf)) {
                safeBuf.copyInto(lastSafe)
                hasLastSafe = true
                controller.pushHostEvent(
                    NvAbi.SERVICE_WINDOW,
                    NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS,
                    safeBuf,
                )
            }

            val imeDp = sample.imeBottomDp
            val visible = imeDp > 0.5f
            val flags = (if (visible) NvAbi.KEYBOARD_INSET_FLAG_VISIBLE else 0) or
                (if (osAdjustsResize) NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE else 0)
            NvWindowInsetsBridge.encodeKeyboardInsetsLe(if (visible) imeDp else 0f, 0, flags, kbBuf)
            if (!hasLastKb || !lastKb.contentEquals(kbBuf)) {
                kbBuf.copyInto(lastKb)
                hasLastKb = true
                controller.pushHostEvent(
                    NvAbi.SERVICE_WINDOW,
                    NvAbi.EVENT_WINDOW_KEYBOARD_INSETS,
                    kbBuf,
                )
            }
        }
    }
}
