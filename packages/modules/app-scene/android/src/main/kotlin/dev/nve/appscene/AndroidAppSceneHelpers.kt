package dev.nve.appscene

import android.content.Context
import android.content.Intent
import android.util.DisplayMetrics
import android.util.Rational
import dev.nve.host.WireCodec
import dev.nve.hybrid.DisplayInfo
import dev.nve.hybrid.FlyoutAnchorKind
import dev.nve.hybrid.ScreenRect
import dev.nve.hybrid.SurfaceOpenSpec
import dev.nve.hybrid.SurfaceRole

internal object AndroidAppSceneHelpers {
    private const val MAX_SURFACE_KEY_BYTES = 128
    private const val MAX_WINDOW_TITLE_BYTES = 16_384
    private const val MAX_BADGE_BYTES = 64

    fun clampPipAspectRatio(width: Int, height: Int): Rational {
        val ratio = width.toDouble() / height.toDouble()
        return when {
            ratio > 2.35 -> Rational(235, 100)
            ratio < 0.42 -> Rational(42, 100)
            else -> Rational(width, height)
        }
    }

    fun parseBadgeCount(label: String?): Int {
        val trimmed = label?.trim().orEmpty()
        if (trimmed.isEmpty()) return 0
        val numeric = trimmed.toIntOrNull()
        return when {
            numeric != null && numeric >= 0 -> numeric
            else -> 1
        }
    }

    fun displayInfoFromMetrics(
        displayId: Int,
        metrics: DisplayMetrics,
        isPrimary: Boolean,
    ): DisplayInfo {
        val density = if (metrics.density.isFinite() && metrics.density > 0f) metrics.density else 1f
        val widthDp = metrics.widthPixels.toFloat() / density
        val heightDp = metrics.heightPixels.toFloat() / density
        return DisplayInfo(
            displayId = displayId,
            boundsX = 0f,
            boundsY = 0f,
            boundsWidth = widthDp,
            boundsHeight = heightDp,
            workX = 0f,
            workY = 0f,
            workWidth = widthDp,
            workHeight = heightDp,
            scaleFactor = density,
            isPrimary = isPrimary,
        )
    }

    fun dispatchLauncherBadgeBroadcast(context: Context, action: String, count: Int) {
        try {
            val intent = Intent(action).apply {
                putExtra("badge_count", count)
                putExtra("badge_count_package_name", context.packageName)
            }
            context.sendBroadcast(intent)
        } catch (_: Throwable) {
        }
    }

    fun validateBadge(label: String?) {
        if (label == null) return
        if (label.toByteArray(Charsets.UTF_8).size > MAX_BADGE_BYTES) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "badge exceeds $MAX_BADGE_BYTES bytes",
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
        if (title.toByteArray(Charsets.UTF_8).size > MAX_WINDOW_TITLE_BYTES || title.indexOf('\u0000') >= 0) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid surface title")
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

    fun validateOpenSpec(spec: SurfaceOpenSpec) {
        val keyBytes = spec.surfaceKey.toByteArray(Charsets.UTF_8)
        if (keyBytes.isEmpty() || keyBytes.size > MAX_SURFACE_KEY_BYTES ||
            spec.surfaceKey.any { it.code < 0x20 || it.code == 0x7F }
        ) {
            throw WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid surface_key")
        }
        validateTitle(spec.title)
        validateRect(spec.initialBounds, requirePositive = true, label = "initial_bounds")
        if (spec.role == SurfaceRole.Sheet && spec.parentSurfaceId == 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "Sheet requires non-zero parent_surface_id",
            )
        }
        if (spec.role == SurfaceRole.AnchoredFlyout && spec.anchorKind == FlyoutAnchorKind.None) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "AnchoredFlyout requires non-None anchor_kind",
            )
        }
    }
}
