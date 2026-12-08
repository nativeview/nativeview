package io.github.nativeview.svg.example

import kotlin.math.max
import kotlin.math.min

/** Packs 8-bit channels into NativeView little-endian wire RGBA (`r | g << 8 | b << 16 | a << 24`). */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

/**
 * Distinct inherited `Typography.color` set on the parent container node so [ShowcaseTint.Inherited]
 * (`Svg.tint = None`) visibly resolves `currentColor` from `nv.typography`.
 */
val INHERITED_TEXT_COLOR_RGBA: Int = packRgba(250, 204, 21)

/** Interactive `nv.svg` vector scenes selectable in the showcase toolbar. */
enum class ShowcaseScene(
    val label: String,
    val tag: String,
    val subtitle: String,
    val defaultMirrorDirectional: Boolean,
) {
    IconsTint(
        label = "Icons & Tint",
        tag = "scene_icons",
        subtitle = "Layered icons combining currentColor fills/strokes (full & translucent) with fixed accents.",
        defaultMirrorDirectional = false,
    ),
    BezierFillRules(
        label = "Bezier & FillRules",
        tag = "scene_bezier",
        subtitle = "EvenOdd hollow ring vs NonZero filled ring, CubicTo & QuadTo ribbons, and all stroke caps/joins.",
        defaultMirrorDirectional = false,
    ),
    TransformsClip(
        label = "Transforms & Clip",
        tag = "scene_transforms",
        subtitle = "2D-rotated geometric compass diamonds, diagonal lattice, and an EvenOdd circular aperture mask.",
        defaultMirrorDirectional = false,
    ),
    RtlMirroring(
        label = "RTL Mirroring",
        tag = "scene_rtl",
        subtitle = "Left-weighted directional chevron verifying live mirror_directional horizontal flipping under RTL.",
        defaultMirrorDirectional = true,
    ),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseScene = entries.getOrElse(ordinal) { IconsTint }
    }
}

/** `currentColor` tint presets (`Inherited` omits `Svg.TINT` so `Typography.COLOR` takes effect). */
enum class ShowcaseTint(
    val label: String,
    val tag: String,
    val packedRgba: Int?,
) {
    Ocean("Ocean", "tint_ocean", packRgba(56, 189, 248)),
    Sunset("Sunset", "tint_sunset", packRgba(249, 115, 22)),
    Forest("Forest", "tint_forest", packRgba(16, 185, 129)),
    Inherited("Inherited", "tint_inherited", null),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseTint = entries.getOrElse(ordinal) { Ocean }
    }
}

/** Zoom presets adjusting the `viewBox` framing. */
enum class ShowcaseZoom(val percent: Int, val label: String, val tag: String) {
    Compact(75, "75%", "zoom_75"),
    Normal(100, "100%", "zoom_100"),
    Enlarged(125, "125%", "zoom_125"),
    ;

    val scale: Float
        get() = percent / 100f

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseZoom = entries.getOrElse(ordinal) { Normal }
    }
}

/** Bounding rect inside the stage container in logical `dp`. */
data class StageRect(val x: Float, val y: Float, val width: Float, val height: Float)

/** Container fit modes demonstrating `viewBox` `xMidYMid meet` across aspect ratios. */
enum class ShowcaseFitMode(val label: String, val tag: String) {
    Wide("Wide (16:7)", "fit_wide"),
    Square("Square (1:1)", "fit_square"),
    Compact("Letterbox (3:1)", "fit_compact"),
    ;

    fun svgRect(stageWidthDp: Float, stageHeightDp: Float): StageRect {
        val safeW = max(1f, if (stageWidthDp.isFinite()) stageWidthDp else 1f)
        val safeH = max(1f, if (stageHeightDp.isFinite()) stageHeightDp else 1f)
        val pad = min(10f, min(safeW, safeH) * 0.25f)
        val availW = max(1f, safeW - pad * 2f)
        val availH = max(1f, safeH - pad * 2f)
        return when (this) {
            Wide -> StageRect(pad, pad, availW, availH)
            Square -> {
                val side = min(availW, availH)
                StageRect(
                    x = (safeW - side) * 0.5f,
                    y = (safeH - side) * 0.5f,
                    width = side,
                    height = side,
                )
            }

            Compact -> {
                val targetH = max(1f, min(availH, availW / 3f))
                StageRect(
                    x = pad,
                    y = (safeH - targetH) * 0.5f,
                    width = availW,
                    height = targetH,
                )
            }
        }
    }

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseFitMode = entries.getOrElse(ordinal) { Wide }
    }
}

/** Metrics extracted from an encoded flat-word `nv.res.svg_picture`. */
data class PictureMetrics(
    val shapeCount: Int,
    val opCount: Int,
    val byteCount: Int,
    val hasCurrentColor: Boolean,
)

/** Immutable showcase state converted into `nv.svg` + `nv.typography` + `SceneFacts` frames. */
data class ShowcaseConfig(
    val scene: ShowcaseScene = ShowcaseScene.IconsTint,
    val tint: ShowcaseTint = ShowcaseTint.Ocean,
    val isRtl: Boolean = false,
    val mirrorDirectional: Boolean = false,
    val zoom: ShowcaseZoom = ShowcaseZoom.Normal,
    val fitMode: ShowcaseFitMode = ShowcaseFitMode.Wide,
) {
    fun selectScene(next: ShowcaseScene): ShowcaseConfig =
        copy(scene = next, mirrorDirectional = next.defaultMirrorDirectional)

    fun toggleRtl(): ShowcaseConfig = copy(isRtl = !isRtl)

    fun toggleMirrorDirectional(): ShowcaseConfig = copy(mirrorDirectional = !mirrorDirectional)
}
