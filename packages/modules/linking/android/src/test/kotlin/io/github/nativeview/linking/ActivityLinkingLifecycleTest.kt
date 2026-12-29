package io.github.nativeview.linking

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import java.nio.charset.StandardCharsets
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config

/** An Activity wired to [ActivityLinking] exactly like `NvHostActivity` and `NvMainActivity`. */
class LinkingTestActivity : Activity() {
    lateinit var linking: ActivityLinking

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        linking = ActivityLinking.onCreate(this, savedInstanceState, intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        linking.onNewIntent(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        linking.onSaveInstanceState(outState)
    }

    override fun onDestroy() {
        linking.onDestroy(isChangingConfigurations)
        super.onDestroy()
    }
}

/**
 * Real Activity lifecycles (create, new intent, recreation, process-death restore, finish) through
 * the [ActivityLinking] seam with a recording backend in place of the native leaf.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ActivityLinkingLifecycleTest {
    private val calls = ArrayList<String>()

    private val recorder = object : ActivityLinking.Backend {
        override fun acquire(context: Context): Int = 0.also { calls.add("acquire") }
        override fun release(changingConfigurations: Boolean) {
            calls.add("release(changing=$changingConfigurations)")
        }
        override fun deliver(surfaceId: Int, url: String, launch: Boolean): Int =
            0.also { calls.add("${if (launch) "launch" else "deliver"}($surfaceId,$url)") }
        override fun discardSurface(surfaceId: Int) {
            calls.add("discard($surfaceId)")
        }
    }

    private fun view(url: String) = Intent(Intent.ACTION_VIEW, Uri.parse(url))

    @Before
    fun installRecorder() {
        ActivityLinking.backend = recorder
    }

    @After
    fun restoreNative() {
        ActivityLinking.backend = ActivityLinking.NATIVE
    }

    @Test
    fun launchNewIntentRecreationAndFinishRouteToTheActivitysOwnSurface() {
        val controller = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://a")).setup()
        val id = controller.get().linking.surfaceId()
        assertEquals(listOf("acquire", "launch($id,nv://a)"), calls)

        calls.clear()
        controller.newIntent(view("nv://b"))
        assertEquals(listOf("deliver($id,nv://b)"), calls)

        // Rotation: the queue is kept (no discard), and the fresh runtime of the recreated instance
        // keeps the surface id and gets the latest link (b), not the original launch intent (a).
        calls.clear()
        val recreated = controller.recreate()
        assertEquals(id, recreated.get().linking.surfaceId())
        assertEquals(listOf("release(changing=true)", "acquire", "launch($id,nv://b)"), calls)

        // Finishing discards the surface's undrained links and clears the queue on last release.
        calls.clear()
        recreated.get().finish()
        recreated.pause().stop().destroy()
        assertEquals(listOf("discard($id)", "release(changing=false)"), calls)
    }

    @Test
    fun processDeathRestoreReplaysTheLatestLinkIntoTheRestoredSurface() {
        val first = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://a")).setup()
        first.newIntent(view("nv://b"))
        val saved = Bundle()
        first.saveInstanceState(saved)
        val id = first.get().linking.surfaceId()

        // The system restores the ORIGINAL launch intent (a) plus the saved state.
        calls.clear()
        val restored = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://a")).setup(saved)
        assertEquals(id, restored.get().linking.surfaceId())
        assertEquals(listOf("acquire", "launch($id,nv://b)"), calls)
    }

    @Test
    fun instancesGetUniqueSurfacesAndRecentsRelaunchesReplayNothing() {
        val a = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://x")).setup()
        val stale = view("nv://x").addFlags(Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY)
        calls.clear()
        val b = Robolectric.buildActivity(LinkingTestActivity::class.java, stale).setup()
        assertNotEquals(a.get().linking.surfaceId(), b.get().linking.surfaceId())
        assertEquals(listOf("acquire"), calls)
        assertTrue(b.get().linking.surfaceId() > 0)
    }

    @Test
    fun consumedLaunchDeepLinkIsExcludedFromSavedStateAndNeverReplayed() {
        val secretAuthUrl = "myapp://auth/callback?code=one-time-secret-123"
        val first = Robolectric.buildActivity(LinkingTestActivity::class.java, view(secretAuthUrl)).setup()
        val id = first.get().linking.surfaceId()
        assertEquals(listOf("acquire", "launch($id,$secretAuthUrl)"), calls)

        // App consumes the one-time launch deep link.
        first.get().linking.markConsumed()
        assertNull(first.get().linking.latestUrl())

        val saved = Bundle()
        first.saveInstanceState(saved)
        assertFalse(
            "consumed URL must NEVER be persisted in savedInstanceState",
            saved.containsKey(ActivityLinking.STATE_LATEST_URL),
        )
        assertTrue(saved.getBoolean(ActivityLinking.STATE_LAUNCH_CONSUMED, false))

        // Configuration-change recreation must NOT replay the consumed launch URL.
        calls.clear()
        val recreated = first.recreate()
        assertEquals(id, recreated.get().linking.surfaceId())
        assertEquals(listOf("release(changing=true)", "acquire"), calls)
        assertNull(recreated.get().linking.latestUrl())

        // Process-death restore with the ORIGINAL untouched launch intent (no EXTRA_CONSUMED) +
        // saved state must NOT replay the consumed one-time auth URL.
        calls.clear()
        val restored = Robolectric.buildActivity(LinkingTestActivity::class.java, view(secretAuthUrl)).setup(saved)
        assertEquals(id, restored.get().linking.surfaceId())
        assertEquals(listOf("acquire"), calls)
        assertNull(restored.get().linking.latestUrl())

        // A second save/restore cycle must preserve launch_consumed and still replay nothing.
        val savedAgain = Bundle()
        restored.saveInstanceState(savedAgain)
        assertFalse(savedAgain.containsKey(ActivityLinking.STATE_LATEST_URL))
        assertTrue(savedAgain.getBoolean(ActivityLinking.STATE_LAUNCH_CONSUMED, false))
        calls.clear()
        val restoredTwice = Robolectric.buildActivity(LinkingTestActivity::class.java, view(secretAuthUrl)).setup(savedAgain)
        assertEquals(id, restoredTwice.get().linking.surfaceId())
        assertEquals(listOf("acquire"), calls)
    }

    @Test
    fun consumedNewIntentDeepLinkIsExcludedAndDoesNotFallBackToLaunchIntent() {
        val first = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://launch")).setup()
        val id = first.get().linking.surfaceId()
        val magicLink = "nv://magic?token=ephemeral-xyz"
        first.newIntent(view(magicLink))

        // Simulate native JNI `takePendingUrl` draining the magic link.
        LinkingNative.onUrlConsumedFromNative(id, magicLink.toByteArray(StandardCharsets.UTF_8))
        assertNull(first.get().linking.latestUrl())

        val saved = Bundle()
        first.saveInstanceState(saved)
        assertFalse(saved.containsKey(ActivityLinking.STATE_LATEST_URL))

        // Process-death restore with the original launch intent must replay NEITHER magicLink NOR nv://launch.
        calls.clear()
        val restored = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://launch")).setup(saved)
        assertEquals(id, restored.get().linking.surfaceId())
        assertEquals(listOf("acquire"), calls)
    }

    @Test
    fun freshNewIntentAfterConsumedLaunchLinkReplaysUntilConsumedAndKotlinHostMarksConsumed() {
        val first = Robolectric.buildActivity(LinkingTestActivity::class.java, view("nv://first")).setup()
        val id = first.get().linking.surfaceId()
        first.get().linking.markConsumed()

        // A subsequent unconsumed onNewIntent still delivers and replays across rotation.
        calls.clear()
        first.newIntent(view("nv://second"))
        assertEquals(listOf("deliver($id,nv://second)"), calls)

        calls.clear()
        val recreated = first.recreate()
        assertEquals(listOf("release(changing=true)", "acquire", "launch($id,nv://second)"), calls)

        // Draining via pure-Kotlin AndroidLinkingHost automatically marks ActivityLinking consumed.
        val host = AndroidLinkingHost(object : LinkingNative.Opener {
            override fun open(url: String): Int = 0
            override fun canOpen(url: String): Int = 0
        })
        assertTrue(host.handleIncomingUrl("nv://second", id))
        assertEquals("nv://second", host.takePendingUrl(id.toLong()))
        assertNull(recreated.get().linking.latestUrl())

        val saved = Bundle()
        recreated.saveInstanceState(saved)
        assertFalse(saved.containsKey(ActivityLinking.STATE_LATEST_URL))
    }

    @Test
    fun duplicateUrlCountPreservesNewerPendingIntentAndOffThreadConsumePostsIntentMutation() {
        val dupUrl = "nv://auth/dup?step=1"
        val first = Robolectric.buildActivity(LinkingTestActivity::class.java, view(dupUrl)).setup()
        val linking = first.get().linking
        val id = linking.surfaceId()
        assertFalse("fresh launch has not been consumed yet", linking.isLaunchConsumed())

        // Second identical URL arrives via onNewIntent before the launch URL is drained.
        first.newIntent(view(dupUrl))
        assertTrue(linking.isLaunchConsumed())
        assertEquals(dupUrl, linking.latestUrl())

        // Draining the first occurrence must NOT wipe out the still-pending second occurrence.
        LinkingNative.onUrlConsumedFromNative(id, dupUrl.toByteArray(StandardCharsets.UTF_8))
        assertEquals("second identical pending URL stays queued", dupUrl, linking.latestUrl())

        // Draining the second occurrence from a background thread clears state immediately and
        // posts Intent EXTRA_CONSUMED tagging onto the main looper.
        val done = CountDownLatch(1)
        Thread {
            LinkingNative.onUrlConsumedFromNative(id, dupUrl.toByteArray(StandardCharsets.UTF_8))
            done.countDown()
        }.start()
        assertTrue(done.await(5, TimeUnit.SECONDS))
        assertNull(linking.latestUrl())
        assertFalse(
            "off-main-thread consume must not mutate Activity Intent before main looper runs",
            first.get().intent.getBooleanExtra(ActivityLinking.EXTRA_CONSUMED, false),
        )
        Shadows.shadowOf(Looper.getMainLooper()).idle()
        assertTrue(first.get().intent.getBooleanExtra(ActivityLinking.EXTRA_CONSUMED, false))

        val saved = Bundle()
        first.saveInstanceState(saved)
        assertFalse(saved.containsKey(ActivityLinking.STATE_LATEST_URL))
        val restored = Robolectric.buildActivity(LinkingTestActivity::class.java, view(dupUrl)).setup(saved)
        assertTrue("restored activity knows launch link was consumed", restored.get().linking.isLaunchConsumed())
        assertNull(restored.get().linking.latestUrl())
    }
}
