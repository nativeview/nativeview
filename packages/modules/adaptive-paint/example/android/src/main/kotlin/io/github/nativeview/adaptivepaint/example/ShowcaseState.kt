package io.github.nativeview.adaptivepaint.example

import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.adaptivepaint.AdaptivePaintResolver
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SemanticTone
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor
import java.util.Locale

enum class AppearanceMode(val label: String, val isDark: Boolean) {
    Light("Light", false),
    Dark("Dark", true),
}

enum class ResolutionTier(val tierNumber: Int, val label: String) {
    SystemColorTier(1, "Tier 1: SystemColor"),
    ExplicitPairTier(2, "Tier 2: Light/Dark Pair"),
    FixedRgbaTier(3, "Tier 3: Fixed RGBA"),
}

data class TonePreset(
    val tone: Int,
    val label: String,
    val lightBg: Int,
    val darkBg: Int,
    val lightFg: Int,
    val darkFg: Int,
    val lightBorder: Int,
    val darkBorder: Int,
)

data class SwatchInfo(
    val role: Int,
    val label: String,
    val lightRgba: Int,
    val darkRgba: Int,
    val activeRgba: Int,
)

data class ResolvedSurface(
    val bgRgba: Int,
    val fgRgba: Int,
    val borderRgba: Int,
    val tier: ResolutionTier,
    val rowWords: IntArray,
) {
    val hexWords: String
        get() = rowWords.joinToString(" ") { w -> String.format(Locale.US, "0x%08X", w) }

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is ResolvedSurface) return false
        return bgRgba == other.bgRgba &&
            fgRgba == other.fgRgba &&
            borderRgba == other.borderRgba &&
            tier == other.tier &&
            rowWords.contentEquals(other.rowWords)
    }

    override fun hashCode(): Int {
        var result = bgRgba
        result = 31 * result + fgRgba
        result = 31 * result + borderRgba
        result = 31 * result + tier.hashCode()
        result = 31 * result + rowWords.contentHashCode()
        return result
    }
}

/** Mutable showcase state driving 4-word {@code nv.adaptive_paint} packing and 3-tier resolution. */
class ShowcaseState {
    var appearance: AppearanceMode = AppearanceMode.Light
    var tier: ResolutionTier = ResolutionTier.SystemColorTier

    var bgSystemRole: Int = SystemColor.SURFACE_BASE
    var fgSystemRole: Int = SystemColor.LABEL_PRIMARY
    var borderSystemRole: Int = SystemColor.BORDER_STRONG

    var selectedTone: Int = SemanticTone.EMPHASIS

    fun currentTonePreset(): TonePreset = TONE_PRESETS.first { it.tone == selectedTone }

    fun encodeRow(): IntArray {
        val preset = currentTonePreset()
        return when (tier) {
            ResolutionTier.SystemColorTier -> AdaptivePaintResolver.packRow(
                bgSystemRole,
                fgSystemRole,
                borderSystemRole,
                preset.tone,
                preset.tone,
                preset.darkBg,
                preset.darkFg,
                preset.darkBorder,
            )
            ResolutionTier.ExplicitPairTier -> AdaptivePaintResolver.packRow(
                SystemColor.NONE,
                SystemColor.NONE,
                SystemColor.NONE,
                preset.tone,
                preset.tone,
                preset.darkBg,
                preset.darkFg,
                preset.darkBorder,
            )
            ResolutionTier.FixedRgbaTier -> AdaptivePaintResolver.packRow(
                SystemColor.NONE,
                SystemColor.NONE,
                SystemColor.NONE,
                SemanticTone.DEFAULT,
                SemanticTone.DEFAULT,
                null,
                null,
                null,
            )
        }
    }

    fun resolve(lookup: AdaptivePaintResolver.SystemColorLookup): ResolvedSurface {
        val preset = currentTonePreset()
        val row = encodeRow()
        val lightBg = if (tier == ResolutionTier.FixedRgbaTier) FIXED_BG else preset.lightBg
        val lightFg = if (tier == ResolutionTier.FixedRgbaTier) FIXED_FG else preset.lightFg
        val lightBorder = if (tier == ResolutionTier.FixedRgbaTier) FIXED_BORDER else preset.lightBorder
        val dark = appearance.isDark
        val bg = AdaptivePaintResolver.resolveBackground(row, lightBg, dark, lookup)
        val fg = AdaptivePaintResolver.resolveForeground(row, lightFg, dark, lookup)
        val border = AdaptivePaintResolver.resolveBorder(row, lightBorder, dark, lookup)
        return ResolvedSurface(bg, fg, border, tier, row)
    }

    fun swatches(lookup: AdaptivePaintResolver.SystemColorLookup): List<SwatchInfo> =
        ACTIVE_SYSTEM_ROLES.map { role ->
            val light = requireNotNull(lookup.resolve(role, false)) { "missing light color for role $role" }
            val dark = requireNotNull(lookup.resolve(role, true)) { "missing dark color for role $role" }
            SwatchInfo(
                role = role,
                label = roleLabel(role),
                lightRgba = light,
                darkRgba = dark,
                activeRgba = if (appearance.isDark) dark else light,
            )
        }

    fun selectSwatch(role: Int) {
        if (role == SystemColor.NONE) return
        tier = ResolutionTier.SystemColorTier
        when (role) {
            SystemColor.LABEL_PRIMARY,
            SystemColor.LABEL_SECONDARY,
            SystemColor.LABEL_TERTIARY,
            SystemColor.ON_ACCENT,
            -> fgSystemRole = role
            SystemColor.BORDER_SUBTLE,
            SystemColor.BORDER_STRONG,
            -> borderSystemRole = role
            else -> bgSystemRole = role
        }
    }

    companion object {
        fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
            ((a and 0xFF) shl 24) or ((b and 0xFF) shl 16) or ((g and 0xFF) shl 8) or (r and 0xFF)

        fun formatHex(packedRgba: Int): String {
            val r = Rgba.r(packedRgba)
            val g = Rgba.g(packedRgba)
            val b = Rgba.b(packedRgba)
            val a = Rgba.a(packedRgba)
            return if (a == 255) {
                String.format(Locale.US, "#%02X%02X%02X", r, g, b)
            } else {
                String.format(Locale.US, "#%02X%02X%02X%02X", r, g, b, a)
            }
        }

        val FIXED_BG: Int = packRgba(51, 65, 85)
        val FIXED_FG: Int = packRgba(248, 250, 252)
        val FIXED_BORDER: Int = packRgba(245, 158, 11)

        val ACTIVE_SYSTEM_ROLES: IntArray = intArrayOf(
            SystemColor.SURFACE_CANVAS,
            SystemColor.SURFACE_BASE,
            SystemColor.SURFACE_ELEVATED,
            SystemColor.SURFACE_SUBTLE,
            SystemColor.LABEL_PRIMARY,
            SystemColor.LABEL_SECONDARY,
            SystemColor.LABEL_TERTIARY,
            SystemColor.BORDER_SUBTLE,
            SystemColor.BORDER_STRONG,
            SystemColor.ACCENT,
            SystemColor.ON_ACCENT,
            SystemColor.ACCENT_SUBTLE,
            SystemColor.SUCCESS,
            SystemColor.WARNING,
            SystemColor.DANGER,
            SystemColor.INFO,
        )

        val TONE_PRESETS: List<TonePreset> = listOf(
            TonePreset(
                tone = SemanticTone.DEFAULT,
                label = "Default",
                lightBg = packRgba(248, 250, 252),
                darkBg = packRgba(30, 41, 59),
                lightFg = packRgba(15, 23, 42),
                darkFg = packRgba(241, 245, 249),
                lightBorder = packRgba(203, 213, 225),
                darkBorder = packRgba(71, 85, 105),
            ),
            TonePreset(
                tone = SemanticTone.EMPHASIS,
                label = "Emphasis",
                lightBg = packRgba(241, 245, 249),
                darkBg = packRgba(39, 39, 42),
                lightFg = packRgba(15, 23, 42),
                darkFg = packRgba(250, 250, 250),
                lightBorder = packRgba(148, 163, 184),
                darkBorder = packRgba(113, 113, 122),
            ),
            TonePreset(
                tone = SemanticTone.ACCENT,
                label = "Accent",
                lightBg = packRgba(219, 234, 254),
                darkBg = packRgba(30, 58, 138),
                lightFg = packRgba(30, 58, 138),
                darkFg = packRgba(219, 234, 254),
                lightBorder = packRgba(96, 165, 250),
                darkBorder = packRgba(59, 130, 246),
            ),
            TonePreset(
                tone = SemanticTone.GOOD,
                label = "Good",
                lightBg = packRgba(220, 252, 231),
                darkBg = packRgba(20, 83, 45),
                lightFg = packRgba(20, 83, 45),
                darkFg = packRgba(220, 252, 231),
                lightBorder = packRgba(74, 222, 128),
                darkBorder = packRgba(34, 197, 94),
            ),
            TonePreset(
                tone = SemanticTone.WARNING,
                label = "Warning",
                lightBg = packRgba(254, 243, 199),
                darkBg = packRgba(120, 53, 15),
                lightFg = packRgba(120, 53, 15),
                darkFg = packRgba(254, 243, 199),
                lightBorder = packRgba(245, 158, 11),
                darkBorder = packRgba(251, 191, 36),
            ),
            TonePreset(
                tone = SemanticTone.ATTENTION,
                label = "Attention",
                lightBg = packRgba(254, 226, 226),
                darkBg = packRgba(127, 29, 29),
                lightFg = packRgba(127, 29, 29),
                darkFg = packRgba(254, 226, 226),
                lightBorder = packRgba(248, 113, 113),
                darkBorder = packRgba(239, 68, 68),
            ),
        )

        fun toneLabel(tone: Int): String =
            TONE_PRESETS.firstOrNull { it.tone == tone }?.label ?: "Tone($tone)"

        fun roleLabel(role: Int): String = when (role) {
            SystemColor.NONE -> "None"
            SystemColor.SURFACE_CANVAS -> "SurfaceCanvas"
            SystemColor.SURFACE_BASE -> "SurfaceBase"
            SystemColor.SURFACE_ELEVATED -> "SurfaceElevated"
            SystemColor.SURFACE_SUBTLE -> "SurfaceSubtle"
            SystemColor.LABEL_PRIMARY -> "LabelPrimary"
            SystemColor.LABEL_SECONDARY -> "LabelSecondary"
            SystemColor.LABEL_TERTIARY -> "LabelTertiary"
            SystemColor.BORDER_SUBTLE -> "BorderSubtle"
            SystemColor.BORDER_STRONG -> "BorderStrong"
            SystemColor.ACCENT -> "Accent"
            SystemColor.ON_ACCENT -> "OnAccent"
            SystemColor.ACCENT_SUBTLE -> "AccentSubtle"
            SystemColor.SUCCESS -> "Success"
            SystemColor.WARNING -> "Warning"
            SystemColor.DANGER -> "Danger"
            SystemColor.INFO -> "Info"
            else -> "Role($role)"
        }
    }
}
