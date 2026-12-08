package io.github.nativeview.adaptivepaint.example

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import io.github.nativeview.host.Rgba
import io.github.nativeview.modules.adaptivepaint.AdaptivePaintResolver
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.AdaptivePaint
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SemanticTone
import io.github.nativeview.modules.adaptivepaint.generated.NvAdaptivePaintTables.Values.SystemColor
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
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

    private fun countDifferingPixels(a: IntArray, b: IntArray): Int {
        assertEquals(a.size, b.size)
        var diff = 0
        for (i in a.indices) {
            if (a[i] != b[i]) diff++
        }
        return diff
    }

    @Test
    fun rgbaPackingAndAndroidSystemPaletteResolveAllSixteenRolesWithLightDarkDivergence() {
        val argb = Color.argb(0xCC, 0x12, 0x34, 0x56)
        val packed = AndroidSystemPalette.argbToPackedRgba(argb)
        assertEquals(0x12, Rgba.r(packed))
        assertEquals(0x34, Rgba.g(packed))
        assertEquals(0x56, Rgba.b(packed))
        assertEquals(0xCC, Rgba.a(packed))
        assertEquals(argb, Rgba.toArgb(packed))

        assertEquals(4, AdaptivePaint.WORDS)
        assertFalse(AdaptivePaint.DENSE)

        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val palette = activity.palette
        assertNull(palette.resolve(SystemColor.NONE, false))
        assertNull(palette.resolve(SystemColor.NONE, true))
        assertNull(palette.resolve(99, false))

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
    fun threeTierPrecedenceRowPackingMatchesContractAcrossLightAndDark() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val palette = activity.palette
        val state = ShowcaseState()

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

        // Tier 3: Fixed RGBA stays byte-identical across Light and Dark.
        state.tier = ResolutionTier.FixedRgbaTier
        state.appearance = AppearanceMode.Light
        val t3Light = state.resolve(palette)
        state.appearance = AppearanceMode.Dark
        val t3Dark = state.resolve(palette)
        assertEquals(ShowcaseState.FIXED_BG, t3Light.bgRgba)
        assertEquals(ShowcaseState.FIXED_BG, t3Dark.bgRgba)
        assertEquals(ShowcaseState.FIXED_FG, t3Dark.fgRgba)
        assertEquals(ShowcaseState.FIXED_BORDER, t3Dark.borderRgba)
        assertEquals(0, t3Dark.rowWords[0])
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityControlsUpdateCardPixelsAcrossLightDarkTiersAndSwatchesWhileReusingDrawables() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()
        val initialCardDrawable = activity.cardBackground

        val lightPixels = captureStagePixels(activity)
        val uniqueLight = lightPixels.toHashSet()
        assertTrue("Light stage must paint non-uniform multi-color UI (got ${uniqueLight.size})", uniqueLight.size >= 6)
        assertEquals(ResolutionTier.SystemColorTier.label, activity.previewBadge.text.toString())

        // Switch Appearance Light -> Dark and verify native rendered pixels change significantly.
        assertTrue(activity.appearanceButtons[AppearanceMode.Dark]!!.performClick())
        assertEquals(AppearanceMode.Dark, activity.state.appearance)
        val darkPixels = captureStagePixels(activity)
        assertTrue(
            "Switching Light -> Dark must change rendered pixels (diff=${countDifferingPixels(lightPixels, darkPixels)})",
            countDifferingPixels(lightPixels, darkPixels) > 5000,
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

        // Switch Tier 2 -> Tier 3 (Fixed RGBA).
        assertTrue(activity.tierButtons[ResolutionTier.FixedRgbaTier]!!.performClick())
        assertEquals(ResolutionTier.FixedRgbaTier, activity.state.tier)
        assertEquals(ResolutionTier.FixedRgbaTier.label, activity.previewBadge.text.toString())
        assertTrue(activity.previewWords.text.toString().contains("0x00000000"))

        // Tap Danger swatch -> switches back to Tier 1 with bgSystemRole = DANGER.
        assertTrue(activity.swatchButtons[SystemColor.DANGER]!!.performClick())
        assertEquals(ResolutionTier.SystemColorTier, activity.state.tier)
        assertEquals(SystemColor.DANGER, activity.state.bgSystemRole)
        assertEquals(ResolutionTier.SystemColorTier.label, activity.previewBadge.text.toString())

        // Tap LabelSecondary swatch -> updates fgSystemRole without overwriting bgSystemRole.
        assertTrue(activity.swatchButtons[SystemColor.LABEL_SECONDARY]!!.performClick())
        assertEquals(SystemColor.DANGER, activity.state.bgSystemRole)
        assertEquals(SystemColor.LABEL_SECONDARY, activity.state.fgSystemRole)

        // Drawables are reused in place across all re-renders.
        assertSame("render() must reuse cardBackground drawable", initialCardDrawable, activity.cardBackground)

        controller.destroy()
    }
}
