package io.github.nativeview.canvas.example

import kotlin.math.roundToInt

/** Packs 8-bit channels into NativeView little-endian wire RGBA (`r | g << 8 | b << 16 | a << 24`). */
fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
    (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

/** Curated RGB triple for gradient interpolation and translucent washes. */
data class Rgb(val r: Int, val g: Int, val b: Int)

/** Interactive `nv.canvas` vector scenes selectable in the showcase toolbar. */
enum class ShowcaseScene(
    val label: String,
    val tag: String,
    val subtitle: String,
) {
    Primitives(
        label = "Primitives",
        tag = "scene_primitives",
        subtitle = "Shapes, stepped gradient bands, translucent layers, rotated polyline, and spotlight clip.",
    ),
    Telemetry(
        label = "Telemetry",
        tag = "scene_telemetry",
        subtitle = "Phase-animated 24-sample sparkline waveform with reference rails, peak highlight bar, and dots.",
    ),
    ClipStack(
        label = "Clip Stack",
        tag = "scene_clip_stack",
        subtitle = "Nested concentric clipRect / restoreClip apertures verifying strict unwind and corner badges.",
    ),
    Parity96(
        label = "Parity 96x96",
        tag = "scene_parity",
        subtitle = "Exact 12-op 96x96 cross-host parity fixture paired with a phase-driven companion bar chart.",
    ),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseScene = entries.getOrElse(ordinal) { Primitives }
    }
}

/** Resolved wire RGBA colors for one [ShowcasePalette]. */
data class PaletteColors(
    val backdrop: Int,
    val surface: Int,
    val grid: Int,
    val primary: Int,
    val secondary: Int,
    val accent: Int,
    val washBase: Rgb,
    val gradientStart: Rgb,
    val gradientEnd: Rgb,
) {
    fun wash(opacity: Float): Int {
        val clamped = if (opacity.isFinite()) opacity.coerceIn(0.05f, 0.95f) else 0.35f
        return packRgba(washBase.r, washBase.g, washBase.b, (clamped * 255f).roundToInt())
    }
}

/** Curated palettes matching the cross-platform canvas showcase. */
enum class ShowcasePalette(val label: String, val tag: String) {
    Ocean("Ocean", "palette_ocean"),
    Sunset("Sunset", "palette_sunset"),
    Forest("Forest", "palette_forest"),
    ;

    val colors: PaletteColors
        get() = when (this) {
            Ocean -> PaletteColors(
                backdrop = packRgba(13, 21, 36),
                surface = packRgba(22, 34, 56),
                grid = packRgba(148, 163, 184, 56),
                primary = packRgba(56, 189, 248),
                secondary = packRgba(99, 102, 241),
                accent = packRgba(250, 204, 21),
                washBase = Rgb(56, 189, 248),
                gradientStart = Rgb(14, 165, 233),
                gradientEnd = Rgb(99, 102, 241),
            )

            Sunset -> PaletteColors(
                backdrop = packRgba(28, 15, 29),
                surface = packRgba(49, 23, 46),
                grid = packRgba(251, 146, 60, 56),
                primary = packRgba(249, 115, 22),
                secondary = packRgba(236, 72, 153),
                accent = packRgba(253, 224, 71),
                washBase = Rgb(236, 72, 153),
                gradientStart = Rgb(249, 115, 22),
                gradientEnd = Rgb(219, 39, 119),
            )

            Forest -> PaletteColors(
                backdrop = packRgba(11, 27, 23),
                surface = packRgba(19, 46, 38),
                grid = packRgba(110, 231, 183, 52),
                primary = packRgba(16, 185, 129),
                secondary = packRgba(45, 212, 191),
                accent = packRgba(163, 230, 53),
                washBase = Rgb(16, 185, 129),
                gradientStart = Rgb(16, 185, 129),
                gradientEnd = Rgb(20, 184, 166),
            )
        }

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcasePalette = entries.getOrElse(ordinal) { Ocean }
    }
}

/** Zoom presets adjusting primitive geometry scale. */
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

/** Metrics extracted from an encoded flat-word `nv.res.draw_list`. */
data class DrawListMetrics(
    val opCount: Int,
    val wordCount: Int,
    val byteCount: Int,
)

/** Immutable showcase state converted into `nv.canvas` + `nv.res.draw_list` frames. */
data class ShowcaseConfig(
    val scene: ShowcaseScene = ShowcaseScene.Primitives,
    val palette: ShowcasePalette = ShowcasePalette.Ocean,
    val clipEnabled: Boolean = false,
    val zoom: ShowcaseZoom = ShowcaseZoom.Normal,
    val washOpacity: Float = 0.35f,
    val phaseStep: Int = 0,
) {
    val clampedWashOpacity: Float
        get() = if (washOpacity.isFinite()) washOpacity.coerceIn(0.05f, 0.95f) else 0.35f

    fun stepFrame(): ShowcaseConfig = copy(phaseStep = phaseStep + 1)

    fun resetPhase(): ShowcaseConfig = copy(phaseStep = 0)

    fun toggleClip(): ShowcaseConfig = copy(clipEnabled = !clipEnabled)
}
