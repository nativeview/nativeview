package io.github.nativeview.adaptivepaint.example

import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.util.TypedValue
import android.view.ContextThemeWrapper
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.adaptivepaint.AdaptivePaintResolver
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Resolves every {@code NvAdaptivePaintTables.Values.SystemColor} role against live Android
 * Light and Dark framework themes ({@code Theme.DeviceDefault.Light} vs {@code Theme.DeviceDefault})
 * and returns packed NativeView {@code RGBA8888} words ({@code r | g<<8 | b<<16 | a<<24}).
 */
class AndroidSystemPalette(baseContext: Context) : AdaptivePaintResolver.SystemColorLookup {
    private val lightContext: Context = createThemedContext(baseContext, darkMode = false)
    private val darkContext: Context = createThemedContext(baseContext, darkMode = true)

    private val lightCache: IntArray = IntArray(ROLE_COUNT) { UNSET }
    private val darkCache: IntArray = IntArray(ROLE_COUNT) { UNSET }

    override fun resolve(systemRole: Int, darkMode: Boolean): Int? {
        if (systemRole <= SystemColor.NONE || systemRole >= ROLE_COUNT) {
            return null
        }
        val cache = if (darkMode) darkCache else lightCache
        val cached = cache[systemRole]
        if (cached != UNSET) {
            return cached
        }
        val argb = resolveArgb(if (darkMode) darkContext else lightContext, systemRole, darkMode)
        val packed = argbToPackedRgba(argb)
        cache[systemRole] = packed
        return packed
    }

    private fun resolveArgb(ctx: Context, role: Int, darkMode: Boolean): Int {
        val baseBg = resolveAttrColor(ctx, android.R.attr.colorBackground)
            ?: if (darkMode) 0xFF121212.toInt() else 0xFFFAFAFA.toInt()
        val labelPrimary = resolveAttrColor(ctx, android.R.attr.textColorPrimary)
            ?: if (darkMode) 0xFFF3F4F6.toInt() else 0xFF111827.toInt()
        val accent = resolveAttrColor(ctx, android.R.attr.colorAccent)
            ?: if (darkMode) 0xFF60A5FA.toInt() else 0xFF2563EB.toInt()

        return when (role) {
            SystemColor.SURFACE_CANVAS -> baseBg
            SystemColor.SURFACE_BASE ->
                blendArgb(baseBg, if (darkMode) 0xFF1E293B.toInt() else 0xFFFFFFFF.toInt(), 0.55f)
            SystemColor.SURFACE_ELEVATED ->
                resolveAttrColor(ctx, android.R.attr.colorBackgroundFloating)
                    ?.takeIf { it != baseBg }
                    ?: blendArgb(baseBg, if (darkMode) 0xFF334155.toInt() else 0xFFFFFFFF.toInt(), 0.72f)
            SystemColor.SURFACE_SUBTLE ->
                blendArgb(baseBg, labelPrimary, if (darkMode) 0.14f else 0.08f)
            SystemColor.LABEL_PRIMARY -> labelPrimary
            SystemColor.LABEL_SECONDARY ->
                resolveAttrColor(ctx, android.R.attr.textColorSecondary)
                    ?.takeIf { colorDistance(it, labelPrimary) >= 24 }
                    ?: blendArgb(labelPrimary, baseBg, 0.32f)
            SystemColor.LABEL_TERTIARY ->
                resolveAttrColor(ctx, android.R.attr.textColorTertiary)
                    ?.takeIf { colorDistance(it, labelPrimary) >= 48 }
                    ?: blendArgb(labelPrimary, baseBg, 0.54f)
            SystemColor.BORDER_SUBTLE ->
                blendArgb(baseBg, labelPrimary, if (darkMode) 0.24f else 0.18f)
            SystemColor.BORDER_STRONG ->
                blendArgb(baseBg, labelPrimary, if (darkMode) 0.48f else 0.40f)
            SystemColor.ACCENT -> accent
            SystemColor.ON_ACCENT ->
                if (Rgba.luma(argbToPackedRgba(accent)) >= 150) 0xFF0F172A.toInt() else 0xFFFFFFFF.toInt()
            SystemColor.ACCENT_SUBTLE ->
                Color.argb(
                    if (darkMode) 76 else 46,
                    Color.red(accent),
                    Color.green(accent),
                    Color.blue(accent),
                )
            SystemColor.SUCCESS -> if (darkMode) 0xFF4ADE80.toInt() else 0xFF15803D.toInt()
            SystemColor.WARNING -> if (darkMode) 0xFFFBBF24.toInt() else 0xFFB45309.toInt()
            SystemColor.DANGER -> if (darkMode) 0xFFF87171.toInt() else 0xFFB91C1C.toInt()
            SystemColor.INFO -> if (darkMode) 0xFF38BDF8.toInt() else 0xFF0369A1.toInt()
            else -> baseBg
        }
    }

    private fun resolveAttrColor(ctx: Context, attr: Int): Int? {
        val tv = TypedValue()
        if (!ctx.theme.resolveAttribute(attr, tv, true)) {
            return null
        }
        if (tv.type in TypedValue.TYPE_FIRST_COLOR_INT..TypedValue.TYPE_LAST_COLOR_INT) {
            return tv.data
        }
        if (tv.resourceId != 0) {
            return runCatching { ctx.getColorStateList(tv.resourceId).defaultColor }.getOrNull()
                ?: runCatching { ctx.getColor(tv.resourceId) }.getOrNull()
        }
        return null
    }

    companion object {
        private const val ROLE_COUNT = SystemColor.INFO + 1
        private const val UNSET = 0x00000001

        /**
         * Converts Android {@code ARGB8888} ({@code a<<24 | r<<16 | g<<8 | b}) to packed NativeView
         * {@code RGBA8888} ({@code r | g<<8 | b<<16 | a<<24}). {@link Rgba#toArgb} swaps the R and B
         * lanes symmetrically, so applying it to ARGB yields packed RGBA.
         */
        fun argbToPackedRgba(argb: Int): Int = Rgba.toArgb(argb)

        fun rgbDistance(lhsPackedRgba: Int, rhsPackedRgba: Int): Int =
            abs(Rgba.r(lhsPackedRgba) - Rgba.r(rhsPackedRgba)) +
                abs(Rgba.g(lhsPackedRgba) - Rgba.g(rhsPackedRgba)) +
                abs(Rgba.b(lhsPackedRgba) - Rgba.b(rhsPackedRgba)) +
                abs(Rgba.a(lhsPackedRgba) - Rgba.a(rhsPackedRgba))

        private fun colorDistance(lhsArgb: Int, rhsArgb: Int): Int =
            abs(Color.red(lhsArgb) - Color.red(rhsArgb)) +
                abs(Color.green(lhsArgb) - Color.green(rhsArgb)) +
                abs(Color.blue(lhsArgb) - Color.blue(rhsArgb))

        private fun blendArgb(fromArgb: Int, toArgb: Int, t: Float): Int {
            val clamped = t.coerceIn(0f, 1f)
            val inv = 1f - clamped
            val a = (Color.alpha(fromArgb) * inv + Color.alpha(toArgb) * clamped).roundToInt()
            val r = (Color.red(fromArgb) * inv + Color.red(toArgb) * clamped).roundToInt()
            val g = (Color.green(fromArgb) * inv + Color.green(toArgb) * clamped).roundToInt()
            val b = (Color.blue(fromArgb) * inv + Color.blue(toArgb) * clamped).roundToInt()
            return Color.argb(a, r, g, b)
        }

        private fun createThemedContext(baseContext: Context, darkMode: Boolean): Context {
            val cfg = Configuration(baseContext.resources.configuration)
            val nightBits = if (darkMode) Configuration.UI_MODE_NIGHT_YES else Configuration.UI_MODE_NIGHT_NO
            cfg.uiMode = (cfg.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or nightBits
            val configCtx = baseContext.createConfigurationContext(cfg)
            val themeRes = if (darkMode) {
                android.R.style.Theme_DeviceDefault
            } else {
                android.R.style.Theme_DeviceDefault_Light
            }
            return ContextThemeWrapper(configCtx, themeRes)
        }
    }
}
