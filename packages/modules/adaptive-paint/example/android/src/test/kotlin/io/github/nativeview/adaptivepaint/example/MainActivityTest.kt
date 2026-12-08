package io.github.nativeview.adaptivepaint.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.View
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.adaptivepaint.AdaptivePaintResolver
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SemanticTone
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MainActivityTest {
    private fun captureStagePixels(activity: MainActivity, w: Int = 420, h: Int = 640): IntArray {
        val stage = activity.stageContainer
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            stage.draw(Canvas(bmp))
            val pixels = IntArray(w * h)
            bmp.getPixels(pixels, 0, w, 0, 0, w, h)
            return pixels
        } finally {
            bmp.recycle()
        }
    }

    private fun renderPreviewCardInteriorArgb(activity: MainActivity, w: Int = 360, h: Int = 240): Int {
        val card = activity.previewCard
        card.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        card.layout(0, 0, w, h)
        val lastChildBottom = (0 until card.childCount).maxOf { card.getChildAt(it).bottom }
        val sampleY = h - 10
        assertTrue(
            "Expected unobstructed card background at y=$sampleY below children (lastChildBottom=$lastChildBottom)",
            sampleY > lastChildBottom,
        )
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            bmp.eraseColor(Color.MAGENTA)
            card.draw(Canvas(bmp))
            return bmp.getPixel(w / 2, sampleY)
        } finally {
            bmp.recycle()
        }
    }

    private fun countDifferingPixels(a: IntArray, b: IntArray): Int {
        assertEquals(a.size, b.size)
        var diff = 0
        for (i in a.indices) {
            if (a[i] != b[i]) diff++
        }
        return diff
    }

    @Test
    fun systemPaletteResolvesLiveFrameworkThemeAttributesAndAllSixteenRoles() {
        val argb = Color.argb(0xCC, 0x12, 0x34, 0x56)
        val packed = SystemPalette.argbToPackedRgba(argb)
        assertEquals(0x12, Rgba.r(packed))
        assertEquals(0x34, Rgba.g(packed))
        assertEquals(0x56, Rgba.b(packed))
        assertEquals(0xCC, Rgba.a(packed))
        assertEquals(argb, Rgba.toArgb(packed))

        // Translucent black text levels that share RGB=(0,0,0) still have large visual distance over light bg.
        val alphaDist = SystemPalette.colorDistance(0xDD000000.toInt(), 0x8A000000.toInt(), 0xFFFAFAFA.toInt())
        assertTrue("Alpha-differing translucent text must have distance >= 24 (got $alphaDist)", alphaDist >= 24)

        assertEquals(4, AdaptivePaint.WORDS)
        assertFalse(AdaptivePaint.DENSE)

        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val palette = activity.palette
        assertNull(palette.resolve(SystemColor.NONE, false))
        assertNull(palette.resolve(SystemColor.NONE, true))
        assertNull(palette.resolve(99, false))

        // Verify live Android framework attributes resolve and match SystemPalette (proving live theme reads, not fallbacks).
        for (darkMode in listOf(false, true)) {
            val themedCtx = SystemPalette.createThemedContext(activity, darkMode)
            val attrBg = SystemPalette.resolveAttrColor(themedCtx, android.R.attr.colorBackground)
            val attrPrimary = SystemPalette.resolveAttrColor(themedCtx, android.R.attr.textColorPrimary)
            val attrSecondary = SystemPalette.resolveAttrColor(themedCtx, android.R.attr.textColorSecondary)
            val attrTertiary = SystemPalette.resolveAttrColor(themedCtx, android.R.attr.textColorTertiary)

            assertNotNull("colorBackground must resolve in darkMode=$darkMode", attrBg)
            assertNotNull("textColorPrimary must resolve in darkMode=$darkMode", attrPrimary)
            assertNotNull("textColorSecondary must resolve in darkMode=$darkMode", attrSecondary)
            assertNotNull("textColorTertiary must resolve in darkMode=$darkMode", attrTertiary)

            assertEquals(
                "SURFACE_CANVAS must match live colorBackground (darkMode=$darkMode)",
                SystemPalette.argbToPackedRgba(attrBg!!),
                palette.resolve(SystemColor.SURFACE_CANVAS, darkMode),
            )
            assertEquals(
                "LABEL_PRIMARY must match live textColorPrimary (darkMode=$darkMode)",
                SystemPalette.argbToPackedRgba(attrPrimary!!),
                palette.resolve(SystemColor.LABEL_PRIMARY, darkMode),
            )
            assertEquals(
                "LABEL_SECONDARY must preserve live textColorSecondary (darkMode=$darkMode)",
                SystemPalette.argbToPackedRgba(attrSecondary!!),
                palette.resolve(SystemColor.LABEL_SECONDARY, darkMode),
            )
            assertEquals(
                "LABEL_TERTIARY must preserve live textColorTertiary (darkMode=$darkMode)",
                SystemPalette.argbToPackedRgba(attrTertiary!!),
                palette.resolve(SystemColor.LABEL_TERTIARY, darkMode),
            )
        }

        var divergingRoles = 0
        for (role in ShowcaseState.ACTIVE_SYSTEM_ROLES) {
            val light = checkNotNull(palette.resolve(role, false)) { "Light role $role must resolve" }
            val dark = checkNotNull(palette.resolve(role, true)) { "Dark role $role must resolve" }
            assertTrue("Role $role light alpha must be non-zero", Rgba.a(light) > 0)
            assertTrue("Role $role dark alpha must be non-zero", Rgba.a(dark) > 0)
            if (light != dark) {
                divergingRoles++
            }
        }
        assertTrue(
            "Expected majority of SystemColor roles to diverge between Android Light and Dark themes (got $divergingRoles)",
            divergingRoles >= 12,
        )
        assertNotEquals(
            palette.resolve(SystemColor.SURFACE_CANVAS, false),
            palette.resolve(SystemColor.SURFACE_CANVAS, true),
        )
        assertNotEquals(
            palette.resolve(SystemColor.LABEL_PRIMARY, false),
            palette.resolve(SystemColor.LABEL_PRIMARY, true),
        )
    }

    @Test
    fun systemPaletteBitmaskCacheHandlesZeroAndOneWithoutSentinelCollision() {
        var calls = 0
        val palette = SystemPalette { role, darkMode ->
            calls++
            when (role) {
                SystemColor.SURFACE_CANVAS -> 0x00000000
                SystemColor.SURFACE_BASE -> if (darkMode) 0x00000001 else 0x00010000
                else -> 0xFF112233.toInt()
            }
        }

        // First call computes; second call hits cache even for 0x00000000 and packed 0x00000001.
        assertEquals(0x00000000, palette.resolve(SystemColor.SURFACE_CANVAS, false))
        assertEquals(1, calls)
        assertEquals(0x00000000, palette.resolve(SystemColor.SURFACE_CANVAS, false))
        assertEquals(1, calls)

        assertEquals(0x00000001, palette.resolve(SystemColor.SURFACE_BASE, false))
        assertEquals(2, calls)
        assertEquals(0x00000001, palette.resolve(SystemColor.SURFACE_BASE, false))
        assertEquals(2, calls)

        assertEquals(0x00010000, palette.resolve(SystemColor.SURFACE_BASE, true))
        assertEquals(3, calls)
        assertEquals(0x00010000, palette.resolve(SystemColor.SURFACE_BASE, true))
        assertEquals(3, calls)
    }

    @Test
    fun threeTierPrecedenceRowPackingAndResolvedSurfaceEqualityMatchContract() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val palette = activity.palette
        val state = ShowcaseState()

        // ResolvedSurface value equality uses contentEquals/contentHashCode on rowWords.
        val first = state.resolve(palette)
        val second = state.resolve(palette)
        assertEquals(first, second)
        assertEquals(first.hashCode(), second.hashCode())
        val mutatedWords = first.copy(rowWords = first.rowWords.copyOf().also { it[0] = it[0] xor 1 })
        assertNotEquals(first, mutatedWords)

        // Tier 1: SystemColor beats dark_* pair and light fallback even when dark overrides are present.
        state.tier = ResolutionTier.SystemColorTier
        state.bgSystemRole = SystemColor.ACCENT
        state.appearance = AppearanceMode.Light
        val t1Light = state.resolve(palette)
        assertEquals(palette.resolve(SystemColor.ACCENT, false), t1Light.bgRgba)
        state.appearance = AppearanceMode.Dark
        val t1Dark = state.resolve(palette)
        assertEquals(palette.resolve(SystemColor.ACCENT, true), t1Dark.bgRgba)
        assertEquals(4, t1Dark.rowWords.size)

        // Tier 2: Explicit Light/Dark pair resolves preset.lightBg in Light and preset.darkBg in Dark.
        state.tier = ResolutionTier.ExplicitPairTier
        state.selectedTone = SemanticTone.WARNING
        val warn = state.currentTonePreset()
        state.appearance = AppearanceMode.Light
        assertEquals(warn.lightBg, state.resolve(palette).bgRgba)
        state.appearance = AppearanceMode.Dark
        assertEquals(warn.darkBg, state.resolve(palette).bgRgba)

        // Transparent black (0x00000000) dark override keeps its presence bit in Tier 2.
        val transparentDarkRow = AdaptivePaintResolver.packRow(
            SystemColor.NONE, SystemColor.NONE, SystemColor.NONE,
            SemanticTone.DEFAULT, SemanticTone.DEFAULT,
            0x00000000, null, null,
        )
        assertEquals(
            0x00000000,
            AdaptivePaintResolver.resolveBackground(transparentDarkRow, ShowcaseState.FIXED_BG, true, palette),
        )

        // Tier 3: Fixed RGBA stays byte-identical across Light and Dark with all-zero row words.
        state.tier = ResolutionTier.FixedRgbaTier
        state.appearance = AppearanceMode.Light
        val t3Light = state.resolve(palette)
        state.appearance = AppearanceMode.Dark
        val t3Dark = state.resolve(palette)
        assertEquals(ShowcaseState.FIXED_BG, t3Light.bgRgba)
        assertEquals(ShowcaseState.FIXED_BG, t3Dark.bgRgba)
        assertEquals(ShowcaseState.FIXED_FG, t3Dark.fgRgba)
        assertEquals(ShowcaseState.FIXED_BORDER, t3Dark.borderRgba)
        assertEquals("0x00000000 0x00000000 0x00000000 0x00000000", t3Dark.hexWords)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityControlsUpdateRenderedCardPixelsAcrossAllModesWhileReusingDrawables() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()

        // Capture initial drawable instances directly from views before any interaction.
        val initialCardDrawable = activity.previewCard.background
        val initialAppearanceDrawables = activity.appearanceButtons.mapValues { it.value.background }
        val initialTierDrawables = activity.tierButtons.mapValues { it.value.background }
        val initialToneDrawables = activity.toneButtons.mapValues { it.value.background }
        val initialSwatchDrawables = activity.swatchButtons.mapValues { it.value.background }

        assertTrue("ScrollView must fill viewport", activity.scrollView.isFillViewport)
        assertEquals(
            Rgba.toArgb(activity.palette.resolve(SystemColor.SURFACE_CANVAS, false)!!),
            (activity.scrollView.background as ColorDrawable).color,
        )

        val lightPixels = captureStagePixels(activity)
        val uniqueLight = lightPixels.toHashSet()
        assertTrue("Light stage must paint non-uniform multi-color UI (got ${uniqueLight.size})", uniqueLight.size >= 6)
        assertEquals(ResolutionTier.SystemColorTier.label, activity.previewBadge.text.toString())
        assertEquals(
            "Light Tier 1 card interior pixel must match resolved bgRgba",
            Rgba.toArgb(activity.state.resolve(activity.palette).bgRgba),
            renderPreviewCardInteriorArgb(activity),
        )

        // Switch Appearance Light -> Dark and verify stage + card interior pixels update.
        assertTrue(activity.appearanceButtons[AppearanceMode.Dark]!!.performClick())
        assertEquals(AppearanceMode.Dark, activity.state.appearance)
        assertEquals(
            Rgba.toArgb(activity.palette.resolve(SystemColor.SURFACE_CANVAS, true)!!),
            (activity.scrollView.background as ColorDrawable).color,
        )
        val darkPixels = captureStagePixels(activity)
        assertTrue(
            "Switching Light -> Dark must change rendered pixels (diff=${countDifferingPixels(lightPixels, darkPixels)})",
            countDifferingPixels(lightPixels, darkPixels) > 5000,
        )
        assertEquals(
            "Dark Tier 1 card interior pixel must match resolved bgRgba",
            Rgba.toArgb(activity.state.resolve(activity.palette).bgRgba),
            renderPreviewCardInteriorArgb(activity),
        )

        // Switch Tier 1 -> Tier 2 (ExplicitPair) + Tone Warning.
        assertTrue(activity.tierButtons[ResolutionTier.ExplicitPairTier]!!.performClick())
        assertTrue(activity.toneButtons[SemanticTone.WARNING]!!.performClick())
        assertEquals(ResolutionTier.ExplicitPairTier, activity.state.tier)
        assertEquals(SemanticTone.WARNING, activity.state.selectedTone)
        assertEquals(ResolutionTier.ExplicitPairTier.label, activity.previewBadge.text.toString())
        assertTrue(activity.previewDetail.text.toString().contains("tone=Warning"))
        val tier2Pixels = captureStagePixels(activity)
        assertTrue(
            "Switching to Tier 2 Warning must update rendered pixels",
            countDifferingPixels(darkPixels, tier2Pixels) > 200,
        )
        assertEquals(
            "Tier 2 Warning card interior pixel must match resolved bgRgba",
            Rgba.toArgb(activity.state.resolve(activity.palette).bgRgba),
            renderPreviewCardInteriorArgb(activity),
        )

        // Switch Tier 2 -> Tier 3 (Fixed RGBA).
        assertTrue(activity.tierButtons[ResolutionTier.FixedRgbaTier]!!.performClick())
        assertEquals(ResolutionTier.FixedRgbaTier, activity.state.tier)
        assertEquals(ResolutionTier.FixedRgbaTier.label, activity.previewBadge.text.toString())
        assertTrue(
            "Tier 3 detail must display tone=Default matching encoded row words",
            activity.previewDetail.text.toString().contains("tone=Default"),
        )
        assertEquals(
            "row words: 0x00000000 0x00000000 0x00000000 0x00000000",
            activity.previewWords.text.toString(),
        )
        assertEquals(
            "Tier 3 Fixed RGBA card interior pixel must match FIXED_BG",
            Rgba.toArgb(ShowcaseState.FIXED_BG),
            renderPreviewCardInteriorArgb(activity),
        )

        // Tap Danger swatch -> switches back to Tier 1 with bgSystemRole = DANGER.
        assertTrue(activity.swatchButtons[SystemColor.DANGER]!!.performClick())
        assertEquals(ResolutionTier.SystemColorTier, activity.state.tier)
        assertEquals(SystemColor.DANGER, activity.state.bgSystemRole)
        assertEquals(ResolutionTier.SystemColorTier.label, activity.previewBadge.text.toString())
        assertEquals(
            "Swatch DANGER card interior pixel must match resolved DANGER bgRgba",
            Rgba.toArgb(activity.state.resolve(activity.palette).bgRgba),
            renderPreviewCardInteriorArgb(activity),
        )

        // Tap LabelSecondary swatch -> updates fgSystemRole without overwriting bgSystemRole.
        assertTrue(activity.swatchButtons[SystemColor.LABEL_SECONDARY]!!.performClick())
        assertEquals(SystemColor.DANGER, activity.state.bgSystemRole)
        assertEquals(SystemColor.LABEL_SECONDARY, activity.state.fgSystemRole)

        // All view background drawables are reused in place across every re-render.
        assertSame("render() must reuse previewCard.background", initialCardDrawable, activity.previewCard.background)
        assertSame("previewCard.background must remain cardBackground", activity.cardBackground, activity.previewCard.background)
        for ((mode, btn) in activity.appearanceButtons) {
            assertSame("appearance button $mode drawable must be reused", initialAppearanceDrawables[mode], btn.background)
        }
        for ((tier, btn) in activity.tierButtons) {
            assertSame("tier button $tier drawable must be reused", initialTierDrawables[tier], btn.background)
        }
        for ((tone, btn) in activity.toneButtons) {
            assertSame("tone button $tone drawable must be reused", initialToneDrawables[tone], btn.background)
        }
        for ((role, tile) in activity.swatchButtons) {
            assertSame("swatch button $role drawable must be reused", initialSwatchDrawables[role], tile.background)
        }

        controller.destroy()
    }
}
