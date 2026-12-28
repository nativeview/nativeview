package io.github.nativeview.share

import android.app.Activity
import android.content.ComponentName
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
    fun privateAttachmentExposesOnlyReadAccessAndUsesTheRequestedMetadata() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val data = byteArrayOf(0, -1, 42)
        val uri = Uri.parse(AttachmentProvider.stage(activity, "résumé.pdf", "application/pdf",
            java.nio.ByteBuffer.wrap(data)))
        val resolver = activity.contentResolver
        assertEquals("content", uri.scheme)
        assertEquals("application/pdf", resolver.getType(uri))
        resolver.query(uri, null, null, null, null)!!.use { cursor ->
            assertTrue(cursor.moveToFirst())
            assertEquals("résumé.pdf", cursor.getString(0))
            assertEquals(3L, cursor.getLong(1))
        }
        assertTrue(resolver.openInputStream(uri)!!.use { it.readBytes().contentEquals(data) })
        assertTrue(runCatching { resolver.openFileDescriptor(uri, "w")?.close() }.isFailure)
        assertTrue(runCatching {
            AttachmentProvider.stage(activity, "../bad", "text/plain", java.nio.ByteBuffer.wrap(data))
        }.isFailure)
    }

    @Test
    fun rejectedAttachmentsDoNotLeaveCacheFiles() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = NativeShareHost(activity)
        val cache = java.io.File(activity.cacheDir, "nv-share")
        fun entries() = cache.list()?.toSet().orEmpty()
        val before = entries()
        fun stage(name: String, url: String? = null, paths: List<String> = emptyList()) =
            host.stageAttachment(null, null, url, paths, null, name, "text/plain", java.nio.ByteBuffer.wrap(byteArrayOf(42)))
        assertTrue(runCatching { stage("file.txt", "javascript:alert(1)") }.isFailure)
        assertTrue(runCatching { stage("file.txt", paths = List(16) { "content://test/$it" }) }.isFailure)
        // Malformed attachment names must throw IllegalArgumentException (INVALID_ARG) BEFORE chooser probe.
        for (badName in listOf("CON .txt", "COM0", "LPT0.txt", "COM\u00b9.pdf", "LPT\u00b2 .bin", "COM\u00b3")) {
            val err = runCatching { stage(badName) }.exceptionOrNull()
            assertTrue("expected IllegalArgumentException for $badName, got $err", err is IllegalArgumentException)
        }
        registerChooserAndSendTargets(activity)
        assertTrue(runCatching { stage("CON .txt") }.isFailure)
        assertEquals(before, entries())
        val uri = stage("file.txt")
        assertEquals(before.size + 1, entries().size)
        host.discardAttachment(uri)
        assertEquals(before, entries())
    }

    @Test
    fun canShareReflectsResolvedSendActivity() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)
        assertFalse(host.canShare(1L))

        registerChooserAndSendTargets(activity)
        assertTrue(host.canShare(1L))
        host.dispose()
    }

    @Test
    fun rejectsEmptyPayloadBlockedSchemesEmptyAuthorityNbspAndFileUris() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerChooserAndSendTargets(activity)
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)

        var lastStatus = 0
        host.share(1L, 1L, SharePayload(null, null, null, emptyList(), null)) { st, _ -> lastStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, lastStatus)

        for (badUrl in listOf(
            "javascript:alert(1)",
            "https:///",
            "http://?q=1",
            "https://#frag",
            "https://nativeview.org\u00A0bad",
            "https://nativeview.org\u2007bad",
            "https://nativeview.org\u202Fbad",
        )) {
            lastStatus = 0
            host.share(1L, 2L, SharePayload(null, null, badUrl, emptyList(), null)) { st, _ -> lastStatus = st }
            assertEquals("Expected INVALID_ARG for $badUrl", WireCodec.ModStatus.INVALID_ARG.code, lastStatus)
        }

        // NBSP-only text has no visible content.
        lastStatus = 0
        host.share(1L, 3L, SharePayload(null, "\u00A0\u2007\u202F", null, emptyList(), null)) { st, _ -> lastStatus = st }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, lastStatus)

        // file:// and empty-authority content:/// URIs are rejected.
        for (badFile in listOf("file:///sdcard/secret.txt", "/tmp/raw.txt", "content:///no-authority")) {
            lastStatus = 0
            host.share(1L, 4L, SharePayload(null, null, null, listOf(badFile), null)) { st, _ -> lastStatus = st }
            assertEquals("Expected INVALID_ARG for $badFile", WireCodec.ModStatus.INVALID_ARG.code, lastStatus)
        }
        host.dispose()
    }

    @Test
    fun chosenComponentBroadcastCompletesEvenWhenActivityResultReturnsCanceled() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerChooserAndSendTargets(activity)
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)

        var doneStatus: Int? = null
        var doneResult: ShareResult? = null
        var callbackCount = 0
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
            callbackCount += 1
            doneStatus = status
            doneResult = res
        }

        val started = Shadows.shadowOf(activity).nextStartedActivityForResult
        assertNotNull(started)
        assertEquals(Intent.ACTION_CHOOSER, started.intent.action)
        assertNotNull(started.intent.getParcelableExtra<android.content.IntentSender>(Intent.EXTRA_CHOSEN_COMPONENT_INTENT_SENDER))

        @Suppress("DEPRECATION")
        val target = started.intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        assertNotNull(target)
        assertEquals(Intent.ACTION_SEND, target!!.action)
        assertEquals("text/plain", target.type)
        assertEquals("Check this out\nhttps://nativeview.org", target.getStringExtra(Intent.EXTRA_TEXT))
        assertEquals("NativeView", target.getStringExtra(Intent.EXTRA_SUBJECT))

        // Real Android ChooserActivity broadcasts EXTRA_CHOSEN_COMPONENT and returns RESULT_CANCELED.
        val chosenBroadcast = Intent(host.chosenBroadcastAction())
            .setPackage(activity.packageName)
            .putExtra(AndroidShareHost.EXTRA_NV_REQUEST_CODE, started.requestCode)
            .putExtra(
                Intent.EXTRA_CHOSEN_COMPONENT,
                ComponentName("com.example.mail", "com.example.mail.ComposeActivity"),
            )
        activity.sendBroadcast(chosenBroadcast)
        Shadows.shadowOf(activity.mainLooper).idle()

        assertEquals(1, callbackCount)
        assertEquals(WireCodec.ModStatus.OK.code, doneStatus)
        assertEquals(ShareOutcome.Completed, doneResult?.outcome)
        assertEquals("com.example.mail/.ComposeActivity", doneResult?.activityType)

        // Subsequent RESULT_CANCELED from ChooserActivity is consumed without double-invoking onDone.
        assertTrue(host.onActivityResult(started.requestCode, Activity.RESULT_CANCELED, null))
        assertEquals(1, callbackCount)
        host.dispose()
    }

    @Test
    fun chooserDismissalWithoutChosenComponentReportsDismissedAndDisposeCancelsPending() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        registerChooserAndSendTargets(activity)
        val host = AndroidShareHost(activity, activity = activity, mainExecutor = directExecutor)

        var dismissedResult: ShareResult? = null
        host.share(1L, 50L, SharePayload(null, "Hello", null, emptyList(), null)) { _, res ->
            dismissedResult = res
        }
        val first = Shadows.shadowOf(activity).nextStartedActivityForResult
        assertTrue(host.onActivityResult(first.requestCode, Activity.RESULT_CANCELED, null))
        assertEquals(ShareOutcome.Dismissed, dismissedResult?.outcome)
        assertNull(dismissedResult?.activityType)

        var disposedStatus: Int? = null
        host.share(1L, 51L, SharePayload(null, "Pending on dispose", null, emptyList(), null)) { st, _ ->
            disposedStatus = st
        }
        host.dispose()
        assertEquals(WireCodec.ModStatus.CANCELLED.code, disposedStatus)
    }

    @Test
    fun approvedLocalFilesRequireAnExplicitContentUriResolver() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val path = java.io.File(activity.cacheDir, "approved.md").apply { writeText("# Export") }
        val allowed = Uri.parse("content://example.approved/report")
        val external = Uri.parse("content://another.app/item")
        fun chooser(host: NativeShareHost, vararg files: String) =
            host.buildChooserIntent("Notes", null, null, files.toList(), null)

        assertNull(chooser(NativeShareHost(activity), path.path))
        var calls = 0
        val host = NativeShareHost(activity) { file ->
            calls++
            require(file == path)
            allowed
        }
        val intent = chooser(host, path.path, external.toString())!!
        assertEquals(1, calls)
        @Suppress("DEPRECATION")
        val send = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        assertEquals(Intent.ACTION_SEND_MULTIPLE, send.action)
        assertEquals(allowed, send.clipData!!.getItemAt(0).uri)
        assertEquals(external, send.clipData!!.getItemAt(1).uri)
        for (i in listOf(intent, send)) {
            assertTrue(i.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
            assertEquals(0, i.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        }
        assertNull(chooser(host, "file://" + path.path))
        assertNull(chooser(host, "relative.md"))
        assertNull(chooser(host, path.path, "/private/note"))
        assertNull(chooser(NativeShareHost(activity) { Uri.fromFile(it) }, path.path))
        assertNull(chooser(NativeShareHost(activity) { Uri.parse("content:///invalid") }, path.path))
        assertNull(chooser(NativeShareHost(activity) { throw SecurityException() }, path.path))
        assertNull(chooser(NativeShareHost(activity) { null }, path.path))
    }

    @Test
    fun multipleContentUrisAttachClipDataAndGrantFlagsOnBothIntents() {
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
        assertTrue((chooser!!.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0)
        @Suppress("DEPRECATION")
        val target = chooser.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)
        assertNotNull(target)
        assertEquals(Intent.ACTION_SEND_MULTIPLE, target!!.action)
        assertTrue((target.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0)
        assertNotNull(target.clipData)
        assertEquals(2, target.clipData!!.itemCount)
        assertEquals(Uri.parse("content://io.github.nativeview.files/1"), target.clipData!!.getItemAt(0).uri)
        assertEquals(Uri.parse("content://io.github.nativeview.files/2"), target.clipData!!.getItemAt(1).uri)
        @Suppress("DEPRECATION")
        val uris = target.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
        assertEquals(2, uris?.size)
        assertNull(nativeHost.buildChooserIntent("Bad", null, null, listOf("/tmp/raw.txt"), null))
    }
}
