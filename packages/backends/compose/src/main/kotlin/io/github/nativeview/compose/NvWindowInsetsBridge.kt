package io.github.nativeview.compose

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.Build
import android.os.CancellationSignal
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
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
import androidx.core.graphics.Insets as CompatInsets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsAnimationControlListenerCompat
import androidx.core.view.WindowInsetsAnimationControllerCompat
import androidx.core.view.WindowInsetsCompat
import io.github.nativeview.host.generated.NvAbi
import kotlin.math.roundToInt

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

    /** Dismisses the soft keyboard for [view]'s window via [InputMethodManager]. */
    fun hideSoftInput(view: View) {
        val token = view.windowToken ?: return
        val imm = view.context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager ?: return
        imm.hideSoftInputFromWindow(token, 0)
    }

    internal fun findActivity(context: Context): Activity? {
        var c: Context? = context
        while (c is ContextWrapper) {
            if (c is Activity) return c
            c = c.baseContext
        }
        return null
    }

    internal fun windowSoftInputMode(context: Context): Int =
        findActivity(context)?.window?.attributes?.softInputMode ?: 0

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

/**
 * API 30+ interactive IME scroll-drag controller backed by
 * `WindowInsetsControllerCompat.controlWindowInsetsAnimation(IME, ...)` with automatic
 * cancellation on focus change. Falls back to [NvWindowInsetsBridge.hideSoftInput] on API < 30.
 */
internal class NvInteractiveImeController(private val view: View) {
    private var cancelSignal: CancellationSignal? = null
    private var controller: WindowInsetsAnimationControllerCompat? = null
    private var focusListener: ViewTreeObserver.OnGlobalFocusChangeListener? = null
    private var requested = false
    private var currentBottomPx = 0f
    private var pendingDeltaPx = 0f
    private var lastDeltaY = 0f

    fun onDownwardDrag(dyPx: Float) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            if (dyPx > 0f) NvWindowInsetsBridge.hideSoftInput(view)
            return
        }
        if (!requested) {
            if (dyPx <= 0f) return
            val rootInsets = ViewCompat.getRootWindowInsets(view)
            if (rootInsets == null || !rootInsets.isVisible(WindowInsetsCompat.Type.ime())) return
            val window = NvWindowInsetsBridge.findActivity(view.context)?.window
            val wic = if (window != null) androidx.core.view.WindowCompat.getInsetsController(window, view) else null
            if (wic == null) {
                NvWindowInsetsBridge.hideSoftInput(view)
                return
            }
            requested = true
            pendingDeltaPx = dyPx
            lastDeltaY = dyPx
            val signal = CancellationSignal()
            cancelSignal = signal
            attachFocusGuard()
            wic.controlWindowInsetsAnimation(
                WindowInsetsCompat.Type.ime(),
                -1L,
                null,
                signal,
                object : WindowInsetsAnimationControlListenerCompat {
                    override fun onReady(ctrl: WindowInsetsAnimationControllerCompat, types: Int) {
                        if (!requested) {
                            ctrl.finish(ctrl.isShownInitially)
                            return
                        }
                        controller = ctrl
                        currentBottomPx = ctrl.currentInsets.bottom.toFloat()
                        if (pendingDeltaPx > 0f) {
                            applyDelta(pendingDeltaPx)
                            pendingDeltaPx = 0f
                        }
                    }

                    override fun onFinished(ctrl: WindowInsetsAnimationControllerCompat) {
                        cleanup()
                    }

                    override fun onCancelled(ctrl: WindowInsetsAnimationControllerCompat?) {
                        cleanup()
                    }
                },
            )
            return
        }
        lastDeltaY = dyPx
        val ctrl = controller
        if (ctrl == null) {
            if (dyPx > 0f) pendingDeltaPx += dyPx
            return
        }
        applyDelta(dyPx)
    }

    fun finish() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val ctrl = controller
        if (ctrl != null && ctrl.isReady) {
            val hidden = ctrl.hiddenStateInsets.bottom
            val shown = ctrl.shownStateInsets.bottom
            val span = (shown - hidden).coerceAtLeast(1).toFloat()
            val shownFraction = (currentBottomPx - hidden) / span
            val keepShown = lastDeltaY < -2f || (lastDeltaY <= 2f && shownFraction > 0.5f)
            ctrl.finish(keepShown)
        } else if (cancelSignal?.isCanceled == false) {
            cancelSignal?.cancel()
        }
        cleanup()
    }

    fun cancel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val ctrl = controller
        if (ctrl != null && ctrl.isReady) {
            ctrl.finish(ctrl.isShownInitially)
        } else if (cancelSignal?.isCanceled == false) {
            cancelSignal?.cancel()
        }
        cleanup()
    }

    private fun applyDelta(dyPx: Float) {
        val ctrl = controller ?: return
        if (!ctrl.isReady) return
        val hidden = ctrl.hiddenStateInsets.bottom
        val shown = ctrl.shownStateInsets.bottom
        if (shown <= hidden) return
        currentBottomPx = (currentBottomPx - dyPx).coerceIn(hidden.toFloat(), shown.toFloat())
        val fraction = ((shown - currentBottomPx) / (shown - hidden).toFloat()).coerceIn(0f, 1f)
        ctrl.setInsetsAndAlpha(CompatInsets.of(0, 0, 0, currentBottomPx.roundToInt()), 1f, fraction)
    }

    private fun attachFocusGuard() {
        if (focusListener != null) return
        val vto = view.viewTreeObserver
        if (!vto.isAlive) return
        val listener = ViewTreeObserver.OnGlobalFocusChangeListener { _, _ -> cancel() }
        focusListener = listener
        vto.addOnGlobalFocusChangeListener(listener)
    }

    private fun cleanup() {
        requested = false
        controller = null
        cancelSignal = null
        pendingDeltaPx = 0f
        focusListener?.let { listener ->
            val vto = view.viewTreeObserver
            if (vto.isAlive) vto.removeOnGlobalFocusChangeListener(listener)
        }
        focusListener = null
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

    // API 30+: per-frame WindowInsetsAnimationCompat.Callback so KeyboardInsets.height updates
    // smoothly on every frame during IME show/hide transitions and interactive scroll drags.
    DisposableEffect(controller, view, density, osAdjustsResize, surfaceBottomInWindowPx) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val animKbBuf = ByteArray(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES)
            val animLastKb = ByteArray(NvAbi.WINDOW_KEYBOARD_INSETS_BYTES)
            var hasAnimKb = false
            val animLoc = IntArray(2)
            val pxScale = if (density.density > 0f) density.density else 1f
            ViewCompat.setWindowInsetsAnimationCallback(
                view,
                object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    override fun onProgress(
                        insets: WindowInsetsCompat,
                        runningAnimations: MutableList<WindowInsetsAnimationCompat>,
                    ): WindowInsetsCompat {
                        var hasIme = false
                        for (i in 0 until runningAnimations.size) {
                            if ((runningAnimations[i].typeMask and WindowInsetsCompat.Type.ime()) != 0) {
                                hasIme = true
                                break
                            }
                        }
                        if (hasIme) {
                            val rawImePx = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
                            val surfaceBottom = surfaceBottomInWindowPx?.intValue ?: 0
                            val rootHeight = view.rootView?.height ?: 0
                            val localImePx = if (rawImePx > 0) {
                                when {
                                    rootHeight > 0 && surfaceBottom > 0 ->
                                        NvWindowInsetsBridge.clampLocalBottomOcclusionPx(surfaceBottom, rootHeight, rawImePx)
                                    rootHeight > 0 && view.height > 0 -> {
                                        view.getLocationInWindow(animLoc)
                                        NvWindowInsetsBridge.clampLocalBottomOcclusionPx(animLoc[1] + view.height, rootHeight, rawImePx)
                                    }
                                    else -> rawImePx.toFloat()
                                }
                            } else 0f
                            val imeDp = localImePx / pxScale
                            val visible = imeDp > 0.5f
                            val flags = (if (visible) NvAbi.KEYBOARD_INSET_FLAG_VISIBLE else 0) or
                                (if (osAdjustsResize) NvAbi.KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE else 0)
                            NvWindowInsetsBridge.encodeKeyboardInsetsLe(if (visible) imeDp else 0f, 0, flags, animKbBuf)
                            if (!hasAnimKb || !animLastKb.contentEquals(animKbBuf)) {
                                animKbBuf.copyInto(animLastKb)
                                hasAnimKb = true
                                controller.pushHostEvent(
                                    NvAbi.SERVICE_WINDOW,
                                    NvAbi.EVENT_WINDOW_KEYBOARD_INSETS,
                                    animKbBuf,
                                )
                            }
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
