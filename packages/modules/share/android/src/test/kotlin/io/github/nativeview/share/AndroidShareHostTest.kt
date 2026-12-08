package io.github.nativeview.share

import android.app.Activity
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.ResolveInfo
import android.net.Uri
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ShareOutcome
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.hybrid.ShareResult
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class AndroidShareHostTest {

    private val directExecutor = Executor { it.run() }

    private fun registerChooserAndSendTargets(activity: Activity) {
        val shadowPm = Shadows.shadowOf(activity.packageManager)
        val info = ResolveInfo().apply {
            activityInfo = ActivityInfo().apply {
                packageName = "com.example.sharer"
                name = "com.example.sharer.ShareActivity"
            }
        }
        val sendProbe = Intent(Intent.ACTION_SEND).setType("text/plain")
        shadowPm.addResolveInfoForIntent(sendProbe, info)
        val chooserProbe = Intent(Intent.ACTION_CHOOSER)
        shadowPm.addResolveInfoForIntent(chooserProbe, info)
    }

    @Test
    fun canShareReflectsResolvedSendActivity() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)
        assertFalse(host.canShare(1L))

        registerChooserAndSendTargets(activity)
        assertTrue(host.canShare(1L))
    }

    @Test
    fun rejectsEmptyPayloadBlockedSchemesAndFileUris() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerChooserAndSendTargets(activity)
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)

        var lastStatus = 0
        host.share(1L, 1L, SharePayload(null, null, null, emptyList(), null)) { st, _ -> lastStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, lastStatus)

        host.share(1L, 2L, SharePayload(null, null, "javascript:alert(1)", emptyList(), null)) { st, _ -> lastStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, lastStatus)

        host.share(1L, 3L, SharePayload(null, null, null, listOf("file:///sdcard/secret.txt"), null)) { st, _ -> lastStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, lastStatus)
    }

    @Test
    fun launchesChooserWithCombinedTextUrlAndCompletesViaActivityResult() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerChooserAndSendTargets(activity)
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)

        var doneStatus: Int? = null
        var doneResult: ShareResult? = null
        host.share(
            surfaceToken = 1L,
            requestId = 42L,
            payload = SharePayload(
                title = "Share Link",
                text = "Check this out",
                url = "https://nativeview.org",
                filePaths = emptyList(),
                subject = "NativeView",
            ),
        ) { status, res ->
            doneStatus = status
            doneResult = res
        }

        val started = Shadows.shadowOf(activity).nextStartedActivityForResult
        assertNotNull(started)
        assertEquals(Intent.ACTION_CHOOSER, started.intent.action)
        @Suppress("DEPRECATION")
        val target = started.intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        assertNotNull(target)
        assertEquals(Intent.ACTION_SEND, target!!.action)
        assertEquals("text/plain", target.type)
        assertEquals("Check this out\nhttps://nativeview.org", target.getStringExtra(Intent.EXTRA_TEXT))
        assertEquals("NativeView", target.getStringExtra(Intent.EXTRA_SUBJECT))

        assertTrue(host.onActivityResult(started.requestCode, Activity.RESULT_OK, null))
        assertEquals(WireCodec.ModStatus.OK.code, doneStatus)
        assertEquals(ShareOutcome.Completed, doneResult?.outcome)
    }

    @Test
    fun multipleContentUrisBuildActionSendMultipleIntent() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val nativeHost = NativeShareHost(activity)
        val chooser = nativeHost.buildChooserIntent(
            "Files",
            null,
            null,
            listOf("content://io.github.nativeview.files/1", "content://io.github.nativeview.files/2"),
            null,
        )
        assertNotNull(chooser)
        @Suppress("DEPRECATION")
        val target = chooser!!.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        assertNotNull(target)
        assertEquals(Intent.ACTION_SEND_MULTIPLE, target!!.action)
        @Suppress("DEPRECATION")
        val uris = target.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
        assertEquals(2, uris?.size)
        assertNull(nativeHost.buildChooserIntent("Bad", null, null, listOf("/tmp/raw.txt"), null))
    }
}
