package io.github.nativeview.appscene

import android.content.Context
import android.content.Intent
import android.graphics.Insets
import android.util.DisplayMetrics
import android.util.Rational
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DisplayInfo
import io.github.nativeview.hybrid.FlyoutAnchorKind
import io.github.nativeview.hybrid.NvAppSceneSurfacePolicy
import io.github.nativeview.hybrid.ScreenRect
import io.github.nativeview.hybrid.Size2f
import io.github.nativeview.hybrid.SurfaceOpenSpec
import io.github.nativeview.hybrid.SurfaceRole

internal object AndroidAppSceneHelpers {
    private const val VALID_WINDOW_FLAGS_MASK = 0x1FF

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
}
