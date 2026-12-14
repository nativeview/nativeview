package io.github.nativeview.compose

import android.app.Activity
import android.content.ComponentName
import android.content.Intent
import android.content.IntentFilter
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ShareOutcome
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.compose.NvVideoComposeComponent
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ActivityLeaseTest {
    class Owner : ComponentActivity() {
        lateinit var lease: NvAndroidDirectHosts.ActivityLease
        val requests = mutableListOf<Int>()

        override fun onCreate(savedInstanceState: Bundle?) {
            super.onCreate(savedInstanceState)
            lease = NvAndroidDirectHosts.acquireForActivity(this)
        }

        @Suppress("OVERRIDE_DEPRECATION")
        override fun startActivityForResult(intent: Intent, requestCode: Int) {
            assertEquals(Intent.ACTION_CHOOSER, intent.action)
            requests.add(requestCode)
        }

        override fun onDestroy() {
            super.onDestroy()
            lease.close()
        }
    }

    private fun registerChooser(activity: Activity) {
        val chooser = ComponentName(activity.packageName, Activity::class.java.name)
        shadowOf(activity.packageManager).apply {
            addActivityIfNotPresent(chooser)
            addIntentFilterForActivity(chooser, IntentFilter(Intent.ACTION_CHOOSER).apply {
                addCategory(Intent.CATEGORY_DEFAULT)
            })
        }
    }

    @Test
    fun chooserUsesResumedActivityAndFallsBackWithoutReplacingTheHost() {
        val first = Robolectric.buildActivity(Owner::class.java).setup()
        val a = first.get()
        registerChooser(a)
        val hosts = a.lease.hosts
        val outcomes = mutableListOf<ShareOutcome?>()
        fun launch(id: Long) = hosts.share.share(0, id, SharePayload(text = "Note $id")) { _, result ->
            outcomes.add(result?.outcome)
        }
        launch(1)
        assertEquals(1, a.requests.size)
        first.pause()
        val second = Robolectric.buildActivity(Owner::class.java).setup()
        val b = second.get()
        assertSame(hosts, b.lease.hosts)
        assertSame(b.lease, NvAndroidDirectHosts.acquireForActivity(b))
        b.lease.onConfigurationChanged(Configuration(b.resources.configuration))
        launch(2)
        assertEquals(1, b.requests.size)
        assertTrue(hosts.share.onActivityResult(a.requests.single(), Activity.RESULT_CANCELED, null))
        assertEquals(listOf(ShareOutcome.Dismissed), outcomes)
        second.pause()
        first.resume()
        launch(3)
        assertEquals(2, a.requests.size)
        first.pause().stop().destroy()
        a.lease.close()
        launch(4)
        assertEquals(2, b.requests.size)
        assertTrue(hosts.share.onActivityResult(b.requests.first(), Activity.RESULT_OK, null))
        assertFalse(hosts.share.onActivityResult(b.requests.first(), Activity.RESULT_OK, null))
        assertEquals(listOf(ShareOutcome.Dismissed, ShareOutcome.Completed), outcomes)
        second.stop().destroy()
        assertEquals(listOf(ShareOutcome.Dismissed, ShareOutcome.Completed, null, null), outcomes)
    }

    @Test
    fun lateChooserResultCannotDismissANewShareAfterActivityRecreation() {
        val controller = Robolectric.buildActivity(Owner::class.java).setup()
        val original = controller.get()
        registerChooser(original)
        val statuses = mutableListOf<Int>()
        original.lease.hosts.share.share(0, 1, SharePayload(text = "Original")) { status, _ ->
            statuses.add(status)
        }
        val stale = original.requests.single()
        controller.recreate()
        assertEquals(listOf(WireCodec.ModStatus.CANCELLED.code), statuses)
        val replacement = controller.get()
        val share = replacement.lease.hosts.share
        val outcomes = mutableListOf<ShareOutcome?>()
        share.share(0, 1, SharePayload(text = "Replacement")) { _, result ->
            outcomes.add(result?.outcome)
        }
        assertFalse(share.onActivityResult(stale, Activity.RESULT_CANCELED, null))
        assertTrue(outcomes.isEmpty())
        assertTrue(share.onActivityResult(replacement.requests.single(), Activity.RESULT_OK, null))
        assertEquals(listOf(ShareOutcome.Completed), outcomes)
        controller.pause().stop().destroy()
    }

    @Test
    fun eachRuntimeSurfaceCanResolveVideoIndependently() {
        val owner = Robolectric.buildActivity(Owner::class.java).create()
        val hosts = owner.get().lease.hosts
        val registry = hosts.composeRegistry()
        val other = hosts.composeRegistry()
        assertNotSame(registry, other)
        val scene = TestScene().node(2, 1, 0f, 0f, 160f, 90f)
        val table = scene.table(VideoPlayer.KEY, VideoPlayer.WORDS)
        val session = hosts.video.createSession(2, VideoPlayerConfig())
        scene.primary(2, 0).set(table, 2, VideoPlayer.SESSION_ID, session)
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), { null }, state, registry)
        val node = state[scene.id(2)]!!
        assertTrue(registry.componentAtSlot(node.componentSlot) is NvVideoComposeComponent)
        assertNotNull(node.component)
        assertNull(other.componentAtSlot(node.componentSlot))
        owner.destroy()
    }

    @Test
    fun overlappingRecreationKeepsLiveSessionsUntilSurfaceOrFinalLeaseTeardown() {
        val outgoing = Robolectric.buildActivity(Owner::class.java).create()
        val replacement = Robolectric.buildActivity(Owner::class.java).create()
        val hosts = outgoing.get().lease.hosts
        val config = VideoPlayerConfig(sourceUri = "", volume = 1f)
        hosts.video.createSession(1, config)
        val current = hosts.video.createSession(2, config)
        hosts.video.onSurfaceTeardown(1)
        outgoing.destroy()
        assertSame(hosts, replacement.get().lease.hosts)
        assertEquals(1, hosts.video.sessionCount())
        assertEquals(1f, hosts.video.playbackState(2, current).volume, 0f)
        registerChooser(replacement.get())
        val statuses = mutableListOf<Int>()
        hosts.share.share(0, 1, SharePayload(filePaths = listOf("content://notes/inbox.md"))) { status, _ ->
            statuses.add(status)
        }
        assertEquals(1, replacement.get().requests.size)
        assertTrue(statuses.isEmpty())
        replacement.destroy()
        assertEquals(0, hosts.video.sessionCount())
        assertEquals(listOf(WireCodec.ModStatus.CANCELLED.code), statuses)
        assertFalse(hosts.share.onActivityResult(replacement.get().requests.single(), Activity.RESULT_OK, null))
        val next = Robolectric.buildActivity(Owner::class.java).create()
        assertNotSame(hosts, next.get().lease.hosts)
        next.destroy()
    }
}
