package io.github.nativeview.linking

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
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
}
