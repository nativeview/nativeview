package io.github.nativeview.shader.example

import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset
import java.util.Locale
import kotlin.math.roundToInt

/** All 5 built-in `nv.shader` presets exercised by the Android showcase. */
enum class ShowcasePreset(
    val wireValue: Int,
    val label: String,
    val fullName: String,
    val tag: String,
) {
    MeshGradient(ShaderPreset.MESH_GRADIENT, "Mesh", "Mesh Gradient", "preset_mesh"),
    AuroraGlow(ShaderPreset.AURORA_GLOW, "Aurora", "Aurora Glow", "preset_aurora"),
    RippleWave(ShaderPreset.RIPPLE_WAVE, "Ripple", "Ripple Wave", "preset_ripple"),
    NoiseGrain(ShaderPreset.NOISE_GRAIN, "Grain", "Noise Grain", "preset_grain"),
    ChromaticGlass(ShaderPreset.CHROMATIC_GLASS, "Glass", "Chromatic Glass", "preset_glass"),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcasePreset =
            entries.getOrElse(ordinal) { MeshGradient }
    }
}

/** Curated RGB triple. */
data class Rgb(val r: Int, val g: Int, val b: Int)

/** Curated 4-color uniform palettes matching the cross-platform shader showcase. */
enum class ShowcasePalette(
    val label: String,
    val tag: String,
    val colorA: Rgb,
    val colorB: Rgb,
    val colorC: Rgb,
    val colorD: Rgb,
    val background: Rgb,
) {
    Oceanic(
        label = "Oceanic",
        tag = "palette_oceanic",
        colorA = Rgb(14, 165, 233),
        colorB = Rgb(99, 102, 241),
        colorC = Rgb(236, 72, 153),
        colorD = Rgb(15, 23, 42),
        background = Rgb(11, 17, 32),
    ),
    Sunset(
        label = "Sunset",
        tag = "palette_sunset",
        colorA = Rgb(249, 115, 22),
        colorB = Rgb(239, 68, 68),
        colorC = Rgb(168, 85, 247),
        colorD = Rgb(30, 27, 75),
        background = Rgb(24, 15, 34),
    ),
    Emerald(
        label = "Emerald",
        tag = "palette_emerald",
        colorA = Rgb(16, 185, 129),
        colorB = Rgb(6, 182, 212),
        colorC = Rgb(132, 204, 22),
        colorD = Rgb(6, 78, 59),
        background = Rgb(5, 26, 22),
    ),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcasePalette =
            entries.getOrElse(ordinal) { Oceanic }
    }
}

/** Corner curve modes mapped to `nv.visual` (`NvTables.Values.CornerCurve`). */
enum class ShowcaseCornerCurve(val label: String, val wireValue: Int) {
    Circular("Circular", NvTables.Values.CornerCurve.CIRCULAR),
    Continuous("Continuous", NvTables.Values.CornerCurve.CONTINUOUS),
    ;

    companion object {
        fun fromOrdinal(ordinal: Int): ShowcaseCornerCurve =
            entries.getOrElse(ordinal) { Continuous }
    }
}

/** Immutable showcase state converted into `nv.shader` + `nv.visual` scene rows and `ShaderUniforms`. */
data class ShowcaseConfig(
    val preset: ShowcasePreset = ShowcasePreset.MeshGradient,
    val palette: ShowcasePalette = ShowcasePalette.Oceanic,
    val timeS: Float = 0.75f,
    val animate: Boolean = false,
    val paused: Boolean = false,
    val clipToBounds: Boolean = true,
    val cornerCurve: ShowcaseCornerCurve = ShowcaseCornerCurve.Continuous,
    val cornerRadiusDp: Float = 20f,
    val intensity: Float = 1.0f,
) {
    val sanitizedTimeS: Float
        get() = ShaderUniforms.sanitizeF32(timeS)

    val sanitizedIntensity: Float
        get() = if (intensity.isFinite()) intensity.coerceIn(0f, 2f) else 1f

    val shaderFlags: Int
        get() {
            var flags = 0
            if (animate) flags = flags or ShaderFlags.ANIMATE
            if (paused) flags = flags or ShaderFlags.PAUSED
            if (clipToBounds) flags = flags or ShaderFlags.CLIP_TO_BOUNDS
            return flags
        }

    val isRunning: Boolean
        get() = ShaderFlags.isRunning(shaderFlags)

    fun stepTime(deltaS: Float = 0.25f): ShowcaseConfig {
        val next = sanitizedTimeS + ShaderUniforms.sanitizeF32(deltaS)
        val rounded = (next * 100f).roundToInt() / 100f
        return copy(timeS = rounded)
    }

    fun resetTime(): ShowcaseConfig = copy(timeS = 0f)

    fun toggleAnimate(): ShowcaseConfig {
        val nextAnimate = !animate
        return copy(animate = nextAnimate, paused = if (nextAnimate) paused else false)
    }

    fun togglePause(): ShowcaseConfig = copy(paused = !paused)

    fun toggleClip(): ShowcaseConfig = copy(clipToBounds = !clipToBounds)

    fun toggleCornerCurve(): ShowcaseConfig = copy(
        cornerCurve = if (cornerCurve == ShowcaseCornerCurve.Continuous) {
            ShowcaseCornerCurve.Circular
        } else {
            ShowcaseCornerCurve.Continuous
        },
    )

    /** Encodes active preset + palette uniforms via canonical [ShaderUniforms.Builder]. */
    fun encodeUniforms(): ByteArray {
        val a = palette.colorA
        val b = palette.colorB
        val c = palette.colorC
        val d = palette.colorD
        val bg = palette.background
        val inten = sanitizedIntensity
        val builder = ShaderUniforms.Builder()
        when (preset) {
            ShowcasePreset.MeshGradient -> builder
                .setColor("uColorA", a.r, a.g, a.b, 255)
                .setColor("uColorB", b.r, b.g, b.b, 255)
                .setColor("uColorC", c.r, c.g, c.b, 255)
                .setColor("uColorD", d.r, d.g, d.b, 255)
                .setFloat("uSpeed", 1.0f)

            ShowcasePreset.AuroraGlow -> builder
                .setColor("uPrimary", a.r, a.g, a.b, 255)
                .setColor("uSecondary", c.r, c.g, c.b, 255)
                .setColor("uBackground", bg.r, bg.g, bg.b, 255)
                .setFloat("uIntensity", inten)
                .setFloat("uSpeed", 1.1f)

            ShowcasePreset.RippleWave -> builder
                .setColor("uColorA", a.r, a.g, a.b, 255)
                .setColor("uColorB", d.r, d.g, d.b, 255)
                .setFloat("uAmplitude", 0.65f * inten)
                .setFloat("uFrequency", 18.0f)
                .setFloat("uSpeed", 2.4f)

            ShowcasePreset.NoiseGrain -> builder
                .setColor("uTint", b.r, b.g, b.b, 255)
                .setColor("uBackground", bg.r, bg.g, bg.b, 255)
                .setFloat("uAmount", (0.45f * inten).coerceIn(0f, 1f))
                .setFloat("uScale", 32.0f)

            ShowcasePreset.ChromaticGlass -> builder
                .setColor("uTint", a.r, a.g, a.b, 255)
                .setFloat("uDispersion", 0.25f * inten)
                .setFloat("uIntensity", inten.coerceIn(0f, 1f))
                .setFloat("uSpeed", 1.0f)
        }
        return builder.encode()
    }

    /** Decodes [encodeUniforms] through [ShaderUniforms.View] for live inspection. */
    fun formatUniformReadout(encoded: ByteArray = encodeUniforms()): String {
        val view = ShaderUniforms.View.tryDecode(encoded) ?: return "(invalid uniforms)"
        val lines = ArrayList<String>(view.size())
        view.forEach { _, name, tag, f0, f1, f2, f3, intOrRgba ->
            val formatted = when (tag) {
                ShaderUniforms.TAG_FLOAT -> String.format(Locale.US, "%.2f", f0)
                ShaderUniforms.TAG_VEC2 -> String.format(Locale.US, "(%.2f, %.2f)", f0, f1)
                ShaderUniforms.TAG_VEC3 -> String.format(Locale.US, "(%.2f, %.2f, %.2f)", f0, f1, f2)
                ShaderUniforms.TAG_VEC4 -> String.format(Locale.US, "(%.2f, %.2f, %.2f, %.2f)", f0, f1, f2, f3)
                ShaderUniforms.TAG_COLOR -> {
                    val r = intOrRgba and 0xFF
                    val g = (intOrRgba ushr 8) and 0xFF
                    val b = (intOrRgba ushr 16) and 0xFF
                    String.format(Locale.US, "#%02X%02X%02X", r, g, b)
                }

                ShaderUniforms.TAG_INT -> intOrRgba.toString()
                else -> "?"
            }
            lines.add("$name=$formatted")
        }
        return lines.joinToString("  ")
    }
}
