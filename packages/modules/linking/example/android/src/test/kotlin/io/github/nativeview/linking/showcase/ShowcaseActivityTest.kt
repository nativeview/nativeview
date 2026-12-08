package io.github.nativeview.linking.showcase

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.net.Uri
import android.view.View
import android.widget.EditText
import android.widget.TextView
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.WireCodec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private val app: Application
        get() = ApplicationProvider.getApplicationContext()

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    private fun registerHttpsBrowser() {
        val pm = shadowOf(app.packageManager)
        val browser = ActivityInfo().apply {
            packageName = app.packageName
            name = "io.github.nativeview.linking.showcase.TestBrowserActivity"
        }
        pm.addOrUpdateActivity(browser)
        pm.addIntentFilterForActivity(
            ComponentName(browser.packageName, browser.name),
            IntentFilter(Intent.ACTION_VIEW).apply {
                addCategory(Intent.CATEGORY_DEFAULT)
                addCategory(Intent.CATEGORY_BROWSABLE)
                addDataScheme("https")
            },
        )
    }

    @Test
    fun launchIntentNewIntentAndRecreationPreserveSurfaceIdAndLatestUrl() {
        val launch = Intent(Intent.ACTION_VIEW, Uri.parse("nvdemo://docs/getting-started"))
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java, launch).setup()
        val activity = controller.get()
        val surfaceId = activity.activityLinking.surfaceId()

        assertTrue(surfaceId > 0)
        assertEquals("nvdemo://docs/getting-started", activity.controller.initialUrl)
        assertEquals(listOf("nvdemo://docs/getting-started"), activity.controller.inboundHistory)

        controller.newIntent(Intent(Intent.ACTION_VIEW, Uri.parse("nv://inbox/42")))
        assertEquals("nv://inbox/42", activity.controller.inboundHistory.first())

        val recreated = controller.recreate()
        assertEquals(surfaceId, recreated.get().activityLinking.surfaceId())
        assertEquals("nv://inbox/42", recreated.get().controller.initialUrl)
    }

    @Test
    fun recentsRelaunchDoesNotReplayStaleLaunchIntent() {
        val stale = Intent(Intent.ACTION_VIEW, Uri.parse("nvdemo://stale"))
            .addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java, stale).setup().get()
        assertNull(activity.controller.initialUrl)
        assertTrue(activity.controller.inboundHistory.isEmpty())
    }

    @Test
    fun intentOpenerResolvesAndStartsActionViewThroughPackageManager() {
        registerHttpsBrowser()
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()

        findByDesc(activity, "btn:canOpen").performClick()
        assertEquals(true, activity.controller.lastCanOpenResult)

        findByDesc(activity, "btn:openUrl").performClick()
        assertEquals(1, activity.controller.openedCount)
        val started = shadowOf(activity).nextStartedActivity
        assertNotNull(started)
        assertEquals(Intent.ACTION_VIEW, started.action)
        assertEquals(UrlPreset.HTTPS.url, started.dataString)
        assertTrue(started.hasCategory(Intent.CATEGORY_BROWSABLE))

        val input = findByDesc(activity, ShowcaseActivity.TAG_URL_INPUT) as EditText
        input.setText("unregistered-custom-scheme://demo")
        findByDesc(activity, "btn:canOpen").performClick()
        assertEquals(false, activity.controller.lastCanOpenResult)
    }

    @Test
    fun allValidationProbesRejectWithExactInvalidArgWithoutLaunchingActivity() {
        registerHttpsBrowser()
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()

        for (probe in ValidationProbe.entries) {
            val status = activity.controller.runValidationProbe(probe)
            assertEquals(
                "Probe ${probe.label} must reject with INVALID_ARG",
                WireCodec.ModStatus.INVALID_ARG.code,
                status,
            )
            assertNull("Probe ${probe.label} must not start an Activity", shadowOf(activity).nextStartedActivity)
        }
        assertEquals(0, activity.controller.openedCount)
        assertNull(activity.controller.lastError)

        val logText = findByDesc(activity, ShowcaseActivity.TAG_LOG) as TextView
        findByDesc(activity, "btn:Clear Log").performClick()
        assertEquals("(no events)", logText.text.toString())
        assertFalse(activity.controller.events.any())
    }

    @Test
    @Config(sdk = [34], qualifiers = "night")
    fun darkModeUsesDarkSurfaceAndLightReadableText() {
        val activity = Robolectric.buildActivity(ShowcaseActivity::class.java).setup().get()
        val statusText = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        val logText = findByDesc(activity, ShowcaseActivity.TAG_LOG) as TextView
        val input = findByDesc(activity, ShowcaseActivity.TAG_URL_INPUT) as EditText
        assertEquals(Color.parseColor("#F2F5FA"), statusText.currentTextColor)
        assertEquals(Color.parseColor("#F2F5FA"), logText.currentTextColor)
        assertEquals(Color.parseColor("#F2F5FA"), input.currentTextColor)
    }
}
