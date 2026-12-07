package io.github.nativeview.appscene

import android.app.Activity
import android.app.Dialog
import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Insets
import android.hardware.display.DisplayManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.DisplayMetrics
import android.util.Rational
import android.view.Display
import android.view.Gravity
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FlyoutAnchorKind
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.Size2f
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.roundToInt

internal object AndroidAppSceneHelpers {
    private const val VALID_WINDOW_FLAGS_MASK = 0x1FF
    private const val FEATURE_PC = "android.hardware.type.pc"
    private const val FEATURE_PICTURE_IN_PICTURE = "android.software.picture_in_picture"
    private const val MAIN_THREAD_WAIT_MS = 5_000L

    fun clampPipAspectRatio(width: Int, height: Int): Rational {
        val safeW = width.coerceAtLeast(1)
        val safeH = height.coerceAtLeast(1)
        val ratio = safeW.toDouble() / safeH.toDouble()
        return when {
            ratio > 2.35 -> Rational(235, 100)
            ratio < 0.42 -> Rational(42, 100)
            else -> Rational(safeW, safeH)
        }
    }

    fun parseBadgeCount(label: String?): Int {
        val trimmed = label?.trim().orEmpty()
        if (trimmed.isEmpty()) return 0
        if (!trimmed.all { it in '0'..'9' }) return 1
        val parsed = trimmed.toLongOrNull() ?: return Int.MAX_VALUE
        return parsed.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }

    fun displayInfoFromMetrics(
        displayId: Int,
        metrics: DisplayMetrics,
        isPrimary: Boolean,
        insets: Insets? = null,
    ): DisplayInfo {
        val density = if (metrics.density.isFinite() && metrics.density > 0f) metrics.density else 1f
        val widthDp = metrics.widthPixels.toFloat() / density
        val heightDp = metrics.heightPixels.toFloat() / density
        val leftDp = (insets?.left ?: 0).toFloat() / density
        val topDp = (insets?.top ?: 0).toFloat() / density
        val rightDp = (insets?.right ?: 0).toFloat() / density
        val bottomDp = (insets?.bottom ?: 0).toFloat() / density
        val workW = (widthDp - leftDp - rightDp).coerceAtLeast(0f)
        val workH = (heightDp - topDp - bottomDp).coerceAtLeast(0f)
        return DisplayInfo(
            displayId = displayId,
            boundsX = 0f,
            boundsY = 0f,
            boundsWidth = widthDp,
            boundsHeight = heightDp,
            workX = leftDp,
            workY = topDp,
            workWidth = if (workW > 0f) workW else widthDp,
            workHeight = if (workH > 0f) workH else heightDp,
            scaleFactor = density,
            isPrimary = isPrimary,
        )
    }

    fun dispatchLauncherBadgeBroadcast(context: Context, action: String, count: Int) {
        try {
            val launchComponent = context.packageManager
                ?.getLaunchIntentForPackage(context.packageName)
                ?.component
            val intent = Intent(action).apply {
                putExtra("badge_count", count)
                putExtra("badge_count_package_name", context.packageName)
                if (launchComponent != null) {
                    putExtra("badge_count_class_name", launchComponent.className)
                }
            }
            context.sendBroadcast(intent)
        } catch (_: Throwable) {
        }
    }

    fun validateBadge(label: String?) {
        if (label == null) return
        val maxBytes = NvAppSceneSurfacePolicy.MAX_APP_BADGE_BYTES
        if (label.toByteArray(Charsets.UTF_8).size > maxBytes) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "badge exceeds $maxBytes bytes",
            )
        }
        if (label.any { it.code < 0x20 || it.code == 0x7F }) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "badge must not contain ASCII control characters",
            )
        }
    }

    fun validateTitle(title: String) {
        val maxBytes = NvAppSceneSurfacePolicy.MAX_WINDOW_TITLE_BYTES
        if (title.toByteArray(Charsets.UTF_8).size > maxBytes || title.indexOf('\u0000') >= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid surface title")
        }
    }

    fun validateSize(size: Size2f, label: String) {
        if (!size.width.isFinite() || !size.height.isFinite() || size.width <= 0f || size.height <= 0f) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "$label must be finite and > 0")
        }
    }

    fun validateRect(rect: ScreenRect, requirePositive: Boolean, label: String) {
        if (!rect.x.isFinite() || !rect.y.isFinite() || !rect.width.isFinite() || !rect.height.isFinite()) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "$label must be finite")
        }
        if (requirePositive && (rect.width <= 0f || rect.height <= 0f)) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "$label dimensions must be > 0")
        }
        if (!requirePositive && (rect.width < 0f || rect.height < 0f)) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "$label dimensions must be >= 0")
        }
    }

    fun validateFlyoutAnchor(
        kind: FlyoutAnchorKind,
        anchorId: Int,
        parentSurfaceId: Int,
        anchorRect: ScreenRect?,
        isReanchor: Boolean,
    ) {
        if (anchorRect != null) validateRect(anchorRect, requirePositive = false, label = "anchor_rect")
        when (kind) {
            FlyoutAnchorKind.None -> throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "AnchoredFlyout requires non-None anchor_kind",
            )
            FlyoutAnchorKind.StatusItem -> {
                if (anchorId == 0) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "StatusItem requires non-zero anchor_id",
                    )
                }
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.UNSUPPORTED.code,
                    "Android does not support StatusItem flyout anchoring",
                )
            }
            FlyoutAnchorKind.SurfaceRect -> {
                val refId = if (isReanchor) anchorId else parentSurfaceId
                if (refId == 0 || anchorRect == null) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "SurfaceRect requires non-zero parent surface id and anchor_rect",
                    )
                }
            }
            FlyoutAnchorKind.ScreenRect -> {
                if (anchorRect == null) {
                    throw WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code,
                        "ScreenRect requires anchor_rect",
                    )
                }
            }
        }
    }

    fun validateOpenSpec(spec: SurfaceOpenSpec) {
        val maxKeyBytes = NvAppSceneSurfacePolicy.MAX_SURFACE_KEY_BYTES
        val keyBytes = spec.surfaceKey.toByteArray(Charsets.UTF_8)
        if (keyBytes.isEmpty() || keyBytes.size > maxKeyBytes ||
            spec.surfaceKey.any { it.code < 0x20 || it.code == 0x7F }
        ) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid surface_key")
        }
        validateTitle(spec.title)
        if ((spec.flags and VALID_WINDOW_FLAGS_MASK.inv()) != 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "unknown window flags bits")
        }
        val maxProps = NvAppSceneSurfacePolicy.MAX_INITIAL_PROPS_BYTES
        if (spec.initialProps.size > maxProps) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "initial_props exceeds $maxProps bytes",
            )
        }
        validateRect(spec.initialBounds, requirePositive = true, label = "initial_bounds")
        spec.minSize?.let { validateSize(it, "min_size") }
        spec.maxSize?.let { validateSize(it, "max_size") }
        if (spec.minSize != null && spec.maxSize != null &&
            (spec.minSize.width > spec.maxSize.width || spec.minSize.height > spec.maxSize.height)
        ) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "min_size must not exceed max_size",
            )
        }
        spec.anchorRect?.let { validateRect(it, requirePositive = false, label = "anchor_rect") }
        if (spec.role == SurfaceRole.Sheet && spec.parentSurfaceId == 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "Sheet requires non-zero parent_surface_id",
            )
        }
        if (spec.role == SurfaceRole.AnchoredFlyout) {
            validateFlyoutAnchor(
                spec.anchorKind,
                spec.anchorId,
                spec.parentSurfaceId,
                spec.anchorRect,
                isReanchor = false,
            )
        }
    }

    fun activeActivityInsets(activity: Activity?): Insets? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || activity == null) return null
        return try {
            val wm = activity.windowManager ?: return null
            val wi = wm.currentWindowMetrics.windowInsets
            wi.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
        } catch (_: Throwable) {
            null
        }
    }

    fun listDisplays(appContext: Context, activity: Activity?): List<DisplayInfo> {
        val dm = appContext.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        val displays = dm?.displays.orEmpty()
        val actInsets = activeActivityInsets(activity)
        if (displays.isEmpty()) {
            val metrics = appContext.resources.displayMetrics
            return listOf(displayInfoFromMetrics(1, metrics, isPrimary = true, insets = actInsets))
        }
        val primaryIdx = displays.indexOfFirst { it.displayId == Display.DEFAULT_DISPLAY }
            .let { if (it >= 0) it else 0 }
        return displays.mapIndexed { idx, display ->
            val metrics = DisplayMetrics()
            @Suppress("DEPRECATION")
            display.getRealMetrics(metrics)
            if (metrics.widthPixels <= 0 || metrics.heightPixels <= 0) {
                @Suppress("DEPRECATION")
                display.getMetrics(metrics)
            }
            val effectiveMetrics = if (metrics.widthPixels > 0 && metrics.heightPixels > 0) {
                metrics
            } else {
                appContext.resources.displayMetrics
            }
            val isPrimary = idx == primaryIdx
            val insets = if (isPrimary) actInsets else null
            displayInfoFromMetrics(display.displayId + 1, effectiveMetrics, isPrimary, insets)
        }
    }

    fun detectSupportsPip(appContext: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return false
        return appContext.packageManager?.hasSystemFeature(FEATURE_PICTURE_IN_PICTURE) == true
    }

    fun detectSupportsMultiSurface(appContext: Context, activity: Activity?, largeScreenMinSwDp: Int): Boolean {
        if (activity != null && activity.isInMultiWindowMode) {
            return true
        }
        val config = (activity ?: appContext).resources.configuration
        if (config.smallestScreenWidthDp >= largeScreenMinSwDp) {
            return true
        }
        if ((config.uiMode and Configuration.UI_MODE_TYPE_MASK) == Configuration.UI_MODE_TYPE_DESK) {
            return true
        }
        val pm = appContext.packageManager ?: return false
        return pm.hasSystemFeature(FEATURE_PC) ||
            pm.hasSystemFeature("org.chromium.arc") ||
            pm.hasSystemFeature("org.chromium.arc.device_management")
    }

    fun enterActivityPip(activity: Activity, width: Float, height: Float): Boolean {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val w = width.roundToInt().coerceAtLeast(1)
                val h = height.roundToInt().coerceAtLeast(1)
                val clampedRatio = clampPipAspectRatio(w, h)
                val params = PictureInPictureParams.Builder()
                    .setAspectRatio(clampedRatio)
                    .build()
                activity.enterPictureInPictureMode(params)
            } else {
                false
            }
        } catch (_: Throwable) {
            false
        }
    }

    fun isMainThread(): Boolean {
        val main = try {
            Looper.getMainLooper()
        } catch (_: Throwable) {
            null
        }
        return main == null || Looper.myLooper() == main
    }

    fun defaultMainExecutor(): Executor = Executor { runnable ->
        val main = try {
            Looper.getMainLooper()
        } catch (_: Throwable) {
            null
        }
        if (main == null || Looper.myLooper() == main) {
            runnable.run()
        } else {
            Handler(main).post(runnable)
        }
    }

    fun runOnMainAsync(mainExecutor: Executor, block: () -> Unit) {
        if (isMainThread()) {
            block()
        } else {
            mainExecutor.execute(block)
        }
    }

    fun <T> runOnMainSync(mainExecutor: Executor, block: () -> T): T {
        if (isMainThread()) {
            return block()
        }
        val result = AtomicReference<T>()
        val error = AtomicReference<Throwable>()
        val latch = CountDownLatch(1)
        mainExecutor.execute {
            try {
                result.set(block())
            } catch (t: Throwable) {
                error.set(t)
            } finally {
                latch.countDown()
            }
        }
        if (!latch.await(MAIN_THREAD_WAIT_MS, TimeUnit.MILLISECONDS)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INTERNAL_ERROR.code,
                "timed out waiting for Android main thread",
            )
        }
        error.get()?.let { throw it }
        @Suppress("UNCHECKED_CAST")
        return result.get() as T
    }

    fun buildSecondaryIntent(
        activity: Activity,
        surfaceId: Int,
        surfaceKey: String,
        title: String,
    ): Intent = Intent(activity, activity.javaClass).apply {
        addFlags(
            Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT or
                Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_MULTIPLE_TASK,
        )
        putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_ID, surfaceId)
        putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY, surfaceKey)
        putExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_TITLE, title)
    }

    fun createBottomSheetDialog(activity: Activity, transientDismiss: Boolean): Dialog {
        val dialog = Dialog(activity)
        dialog.setCancelable(transientDismiss)
        dialog.setCanceledOnTouchOutside(transientDismiss)
        dialog.setContentView(FrameLayout(activity))
        dialog.window?.let { win ->
            win.setGravity(Gravity.BOTTOM)
            win.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        return dialog
    }
}
