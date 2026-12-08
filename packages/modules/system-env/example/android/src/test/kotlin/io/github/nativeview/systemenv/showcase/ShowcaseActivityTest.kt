package io.github.nativeview.systemenv.showcase

import android.content.res.Configuration
import android.graphics.Color
import android.os.LocaleList
import android.provider.Settings
import android.view.View
import android.widget.TextView
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.TextDirection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    @Test
    fun startupReadsLiveOsSnapshotsAndEmitsRetainedEvents() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        assertFalse(activity.model.isUsingOverride)
        assertTrue("Expected startup theme + locale events", activity.model.events.size >= 2)
        assertTrue(activity.model.events.any { it.kind == "theme_changed" && it.wireBytes > 0 })
        assertTrue(activity.model.events.any { it.kind == "locale_changed" && it.wireBytes > 0 })

        val badge = findByDesc(activity, ShowcaseActivity.TAG_MODE_BADGE) as TextView
        assertEquals("OS Live", badge.text.toString())

        val themeText = findByDesc(activity, ShowcaseActivity.TAG_THEME_DETAILS) as TextView
        assertTrue(themeText.text.contains("fontScale="))
        val localeText = findByDesc(activity, ShowcaseActivity.TAG_LOCALE_DETAILS) as TextView
        assertTrue(localeText.text.contains("direction="))
    }

    @Test
    fun configurationChangesPropagateDarkModeRtlLocaleFontScaleAndReducedMotion() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        Settings.Global.putFloat(activity.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 0.0f)

        val darkArabic = Configuration(activity.resources.configuration).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
            fontScale = 1.35f
            setLocales(LocaleList(Locale.forLanguageTag("ar-EG")))
        }
        activity.onConfigurationChanged(darkArabic)

        val theme = activity.model.currentTheme
        val locale = activity.model.currentLocale
        assertEquals(RawColorScheme.Dark, theme.colorScheme)
        assertEquals(1350, theme.fontScaleX1000)
        assertTrue("Expected reducedMotion when animator duration scale == 0", theme.reducedMotion)
        assertEquals("ar-EG", locale.tag)
        assertEquals(TextDirection.Rtl, locale.textDirection)

        val preview = findByDesc(activity, ShowcaseActivity.TAG_DIRECTION_PREVIEW) as TextView
        assertEquals(View.LAYOUT_DIRECTION_RTL, preview.layoutDirection)
        assertTrue(preview.text.contains("ar-EG"))

        // Dark mode must style all readable surfaces and text, including event log text.
        val logText = findByDesc(activity, ShowcaseActivity.TAG_EVENT_LOG) as TextView
        val themeText = findByDesc(activity, ShowcaseActivity.TAG_THEME_DETAILS) as TextView
        assertEquals(Color.parseColor("#F2F5FA"), logText.currentTextColor)
        assertEquals(Color.parseColor("#F2F5FA"), themeText.currentTextColor)
    }

    @Test
    fun interactivePresetsScaleControlsAndOsResetUpdateUiAndWireEvents() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        findByDesc(activity, "btn:High Contrast").performClick()
        assertTrue(activity.model.isUsingOverride)
        assertEquals(RawColorScheme.Dark, activity.model.currentTheme.colorScheme)
        assertEquals(RawContrastLevel.High, activity.model.currentTheme.contrast)
        assertEquals(1250, activity.model.currentTheme.fontScaleX1000)

        val badge = findByDesc(activity, ShowcaseActivity.TAG_MODE_BADGE) as TextView
        assertEquals("Override", badge.text.toString())

        findByDesc(activity, "btn:Font +").performClick()
        assertEquals(1400, activity.model.currentTheme.fontScaleX1000)

        findByDesc(activity, "btn:DPR +").performClick()
        assertEquals(350, activity.model.currentTheme.scaleFactorX100)

        findByDesc(activity, "btn:Motion").performClick()
        assertFalse(activity.model.currentTheme.reducedMotion)

        findByDesc(activity, "btn:ja-JP").performClick()
        assertEquals("ja-JP", activity.model.currentLocale.tag)
        assertEquals(TextDirection.Ltr, activity.model.currentLocale.textDirection)
        assertTrue(activity.model.currentLocale.uses24hClock)

        findByDesc(activity, "btn:OS Live").performClick()
        assertFalse(activity.model.isUsingOverride)
        assertEquals("OS Live", badge.text.toString())
    }

    @Test
    fun wireRoundTripPreservesAllThemeAndLocaleFields() {
        val (theme, themeBytes) = ShowcaseModel.roundTripThemeEvent(ThemePreset.HIGH_CONTRAST.snapshot)
        assertEquals(ThemePreset.HIGH_CONTRAST.snapshot, theme)
        assertTrue(themeBytes > 0)

        val (locale, localeBytes) = ShowcaseModel.roundTripLocaleEvent(LocalePreset.HE_IL.snapshot)
        assertEquals(LocalePreset.HE_IL.snapshot, locale)
        assertTrue(localeBytes > 0)
    }
}
