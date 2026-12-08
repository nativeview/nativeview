package io.github.nativeview.filesystem.showcase

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.view.View
import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.host.BinReader
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FileFilter
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind
import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun click(activity: ShowcaseActivity, tag: String) {
        val view = activity.window.decorView.findViewWithTag<View>(tag)
        assertNotNull("expected view with tag '$tag'", view)
        view.performClick()
    }

    @Test
    fun startupQueriesAllStandardDirectoriesAndDisplaysRealAndroidPaths() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        val dirs = activity.model.directories
        assertEquals(StandardPathKind.entries.size, dirs.size)
        for (kind in StandardPathKind.entries) {
            val resolved = dirs[kind]
            assertNotNull("expected directory for $kind", resolved)
            assertTrue("expected existing directory for $kind: $resolved", File(resolved!!).isDirectory)
        }
        assertEquals(activity.applicationContext.filesDir.absolutePath, dirs[StandardPathKind.Data])
        assertEquals(activity.applicationContext.cacheDir.absolutePath, dirs[StandardPathKind.Cache])

        val rendered = activity.directoriesView.text.toString()
        assertTrue(rendered.contains(activity.applicationContext.filesDir.absolutePath))
        assertTrue(rendered.contains(activity.applicationContext.cacheDir.absolutePath))

        // Individual directory button click refreshes cleanly.
        click(activity, "btn_dir_temp")
        assertTrue(activity.statusView.text.toString().contains("Temp ->"))

        controller.destroy()
    }

    @Test
    fun sandboxWriteReadBytesExistsListAndDeleteRoundTrip() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        activity.pathInput.setText("docs/greeting.txt")
        activity.contentInput.setText("Android sandbox round-trip")
        click(activity, ShowcaseActivity.TAG_BTN_WRITE_TEXT)

        assertEquals(true, activity.model.lastExistsResult)
        assertTrue(activity.listingView.text.toString().contains("docs/greeting.txt"))

        click(activity, ShowcaseActivity.TAG_BTN_EXISTS)
        assertEquals(true, activity.model.lastExistsResult)

        click(activity, ShowcaseActivity.TAG_BTN_READ)
        assertEquals("Android sandbox round-trip", activity.model.lastReadback)
        assertTrue(activity.readbackView.text.toString().contains("Android sandbox round-trip"))

        // Binary sample with embedded NUL byte.
        activity.pathInput.setText("bin/sample.dat")
        click(activity, ShowcaseActivity.TAG_BTN_WRITE_BYTES)
        val raw = activity.model.readFile("bin/sample.dat")
        assertArrayEquals(ShowcaseModel.SAMPLE_BYTES, raw)
        assertTrue(activity.model.lastReadback.startsWith("hex("))

        // Delete and verify missing file read reports NOT_FOUND in both model and UI.
        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertEquals(false, activity.model.lastExistsResult)
        click(activity, ShowcaseActivity.TAG_BTN_READ)
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, activity.model.lastErrorStatus)
        assertTrue(activity.errorView.text.toString().contains("NOT_FOUND"))

        // Deleting a non-empty directory must report IO_ERROR (directory not empty), not "Nothing to delete".
        activity.pathInput.setText("docs")
        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, activity.model.lastErrorStatus)
        assertTrue(activity.model.lastError.orEmpty().contains("directory not empty"))
        assertEquals(true, activity.model.lastExistsResult)

        // Delete text file, then empty directory deletes cleanly.
        activity.pathInput.setText("docs/greeting.txt")
        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertEquals(false, activity.model.lastExistsResult)
        assertNull(activity.model.lastErrorStatus)

        activity.pathInput.setText("docs")
        click(activity, ShowcaseActivity.TAG_BTN_DELETE)
        assertEquals(false, activity.model.lastExistsResult)
        assertNull(activity.model.lastErrorStatus)

        // Strict UTF-8 and control-byte preview formatting (TAB/LF/CRLF permitted; other control bytes & invalid UTF-8 -> hex).
        assertEquals("hello\tline\nnext", ShowcaseModel.formatBytesPreview("hello\tline\nnext".toByteArray()))
        assertEquals("first\r\nsecond\r\n", ShowcaseModel.formatBytesPreview("first\r\nsecond\r\n".toByteArray()))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0x41, 0x0B, 0x42)).startsWith("hex(3 B):"))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0x41, 0x0C, 0x42)).startsWith("hex(3 B):"))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0x41, 0x0E, 0x42)).startsWith("hex(3 B):"))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0x41, 0x1B, 0x42)).startsWith("hex(3 B):"))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0x41, 0x7F, 0x42)).startsWith("hex(3 B):"))
        assertTrue(ShowcaseModel.formatBytesPreview(byteArrayOf(0xFF.toByte(), 0xFE.toByte())).startsWith("hex(2 B):"))

        controller.destroy()
    }

    @Test
    fun safPickersAndSaveFileLaunchIntentsAndForwardActivityResults() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()
        val shadow = shadowOf(activity)

        // 1. Open Single Document -> granted URI
        click(activity, ShowcaseActivity.TAG_BTN_OPEN_SINGLE)
        val singleReq = shadow.nextStartedActivityForResult
        assertNotNull(singleReq)
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, singleReq.intent.action)
        assertTrue(singleReq.intent.hasCategory(Intent.CATEGORY_OPENABLE))
        assertEquals(ActivityPickerDelegate.REQ_OPEN_SINGLE, singleReq.requestCode)

        val grantedSingle = Uri.parse("content://com.android.externalstorage.documents/document/one.txt")
        shadow.receiveResult(singleReq.intent, Activity.RESULT_OK, Intent().setData(grantedSingle))
        assertEquals(listOf(grantedSingle.toString()), activity.model.lastPickedPaths)
        assertTrue(activity.pickerResultView.text.toString().contains(grantedSingle.toString()))

        // 2. Open Single Document -> user cancels (RESULT_CANCELED) -> OK + emptyList()
        click(activity, ShowcaseActivity.TAG_BTN_OPEN_SINGLE)
        val canceledSingle = shadow.nextStartedActivityForResult
        shadow.receiveResult(canceledSingle.intent, Activity.RESULT_CANCELED, null)
        assertEquals(emptyList<String>(), activity.model.lastPickedPaths)
        assertNull(activity.model.lastError)
        assertTrue(activity.pickerResultView.text.toString().contains("dismissed"))

        // 3. Open Multiple Documents -> ClipData with 2 URIs
        click(activity, ShowcaseActivity.TAG_BTN_OPEN_MULTI)
        val multiReq = shadow.nextStartedActivityForResult
        assertNotNull(multiReq)
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, multiReq.intent.action)
        assertTrue(multiReq.intent.getBooleanExtra(Intent.EXTRA_ALLOW_MULTIPLE, false))
        val uriA = Uri.parse("content://docs/a.png")
        val uriB = Uri.parse("content://docs/b.jpg")
        val clip = ClipData.newRawUri("docs", uriA).apply { addItem(ClipData.Item(uriB)) }
        shadow.receiveResult(multiReq.intent, Activity.RESULT_OK, Intent().apply { clipData = clip })
        assertEquals(listOf(uriA.toString(), uriB.toString()), activity.model.lastPickedPaths)

        // 4. Open Directory Tree -> granted tree URI
        click(activity, ShowcaseActivity.TAG_BTN_OPEN_TREE)
        val treeReq = shadow.nextStartedActivityForResult
        assertNotNull(treeReq)
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, treeReq.intent.action)
        val treeUri = Uri.parse("content://com.android.externalstorage.documents/tree/primary%3ADocuments")
        shadow.receiveResult(treeReq.intent, Activity.RESULT_OK, Intent().setData(treeUri))
        assertEquals(listOf(treeUri.toString()), activity.model.lastPickedPaths)

        // 5. Save File -> ACTION_CREATE_DOCUMENT with EXTRA_TITLE + cancel + grant
        activity.saveNameInput.setText("report-2026.txt")
        click(activity, ShowcaseActivity.TAG_BTN_SAVE_FILE)
        val saveReq = shadow.nextStartedActivityForResult
        assertNotNull(saveReq)
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, saveReq.intent.action)
        assertEquals("report-2026.txt", saveReq.intent.getStringExtra(Intent.EXTRA_TITLE))
        val savedUri = Uri.parse("content://docs/report-2026.txt")
        shadow.receiveResult(saveReq.intent, Activity.RESULT_OK, Intent().setData(savedUri))
        assertEquals(savedUri.toString(), activity.model.lastSavedUri)

        // Save File canceled -> OK + null URI
        click(activity, ShowcaseActivity.TAG_BTN_SAVE_FILE)
        val saveCancelReq = shadow.nextStartedActivityForResult
        shadow.receiveResult(saveCancelReq.intent, Activity.RESULT_CANCELED, null)
        assertNull(activity.model.lastSavedUri)
        assertNull(activity.model.lastError)

        // 6. Active cancel ignores late onActivityResult
        click(activity, ShowcaseActivity.TAG_BTN_OPEN_SINGLE)
        val inFlight = shadow.nextStartedActivityForResult
        assertNotNull(activity.model.pendingRequestId)
        click(activity, ShowcaseActivity.TAG_BTN_CANCEL_PICKER)
        assertNull(activity.model.pendingRequestId)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, activity.model.lastErrorStatus)
        assertTrue(activity.pickerResultView.text.toString().contains("CANCELLED"))
        shadow.receiveResult(inFlight.intent, Activity.RESULT_OK, Intent().setData(Uri.parse("content://docs/late.txt")))
        assertEquals(WireCodec.ModStatus.CANCELLED.code, activity.model.lastErrorStatus)
        assertTrue("late result after cancel must not overwrite canceled state", activity.pickerResultView.text.toString().contains("CANCELLED"))

        controller.destroy()
    }

    @Test
    fun validationProbesAssertExactInvalidArgAndCanonicalFilterSanitizer() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        for (probe in ValidationProbe.entries) {
            click(activity, "btn_probe_${probe.name.lowercase()}")
            assertEquals(
                "probe ${probe.label} must assert ModStatus.INVALID_ARG",
                WireCodec.ModStatus.INVALID_ARG,
                activity.model.lastProbeStatus,
            )
            assertNull("passing probe must not record an unexpected error", activity.model.lastError)
        }

        // Direct checks against canonical AndroidFilesystemHost sanitizer + MIME resolver.
        assertEquals("png", AndroidFilesystemHost.sanitizeExtension("  *.PNG "))
        assertEquals("tar.gz", AndroidFilesystemHost.sanitizeExtension("...tar.gz"))
        assertNull(AndroidFilesystemHost.sanitizeExtension(""))
        assertNull(AndroidFilesystemHost.sanitizeExtension("bad/ext"))
        assertNull(AndroidFilesystemHost.sanitizeExtension("a;b"))
        assertNull(AndroidFilesystemHost.sanitizeExtension("a\u0000b"))
        assertArrayEquals(
            arrayOf("*/*"),
            AndroidFilesystemHost.mimeTypesFor(listOf(FileFilter("Broken", listOf("bad/ext", "a;b")))),
        )
        assertArrayEquals(
            arrayOf("*/*"),
            AndroidFilesystemHost.mimeTypesFor(listOf(FileFilter("All", listOf("*.*")))),
        )

        // Bounded log cap + Clear Log button.
        repeat(ShowcaseModel.MAX_LOG_ENTRIES + 10) {
            activity.model.queryDirectory(StandardPathKind.Cache)
        }
        assertEquals(ShowcaseModel.MAX_LOG_ENTRIES, activity.model.logs.size)
        click(activity, ShowcaseActivity.TAG_BTN_CLEAR_LOG)
        assertTrue(activity.model.logs.isEmpty())
        assertEquals("(log empty)", activity.logView.text.toString())

        controller.destroy()
    }

    @Test
    fun onDestroyDetachesPickerAndCancelsInFlightRequest() {
        val controller = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = controller.get()

        click(activity, ShowcaseActivity.TAG_BTN_OPEN_SINGLE)
        assertNotNull(activity.model.pendingRequestId)

        controller.destroy()

        assertNull(activity.model.pendingRequestId)
        assertEquals(WireCodec.ModStatus.CANCELLED.code, activity.model.lastErrorStatus)
        assertTrue(activity.model.lastPickerSummary.contains("CANCELLED"))

        var detachedStatus = 0
        activity.host.pickFiles(ShowcaseModel.SURFACE_TOKEN, 999L, FilePickerOptions()) { st, _ ->
            detachedStatus = st
        }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, detachedStatus)
    }

    @Test
    fun activityPickerDelegateClearsPendingCallbackWhenStartActivityThrows() {
        val throwingActivity = object : Activity() {
            @Deprecated("Deprecated in Java")
            override fun startActivityForResult(intent: Intent?, requestCode: Int) {
                throw android.content.ActivityNotFoundException("no SAF handler")
            }
        }
        val delegate = ActivityPickerDelegate(throwingActivity)
        var callbackInvoked = false
        try {
            delegate.launchOpenSingle(arrayOf("*/*")) { callbackInvoked = true }
            fail("expected ActivityNotFoundException")
        } catch (_: android.content.ActivityNotFoundException) {
            // expected
        }
        // Stale onActivityResult after failed launch must NOT invoke cleared callback.
        assertTrue(delegate.onActivityResult(ActivityPickerDelegate.REQ_OPEN_SINGLE, Activity.RESULT_OK, Intent().setData(Uri.parse("content://stale"))))
        assertFalse("failed launch must clear pending callback", callbackInvoked)
    }

    @Test
    fun generatedWireAndBinRoundTripsMatchSpec() {
        val filter = FileFilter(name = "Documents", extensions = listOf("txt", "md", "pdf"))
        val pickOpts = FilePickerOptions(
            title = "Select Docs",
            initialDir = "/data/user/0/app/files",
            filters = listOf(filter),
            allowMultiple = true,
            pickDirectories = false,
        )
        val saveOpts = SaveFileOptions(
            title = "Save Export",
            defaultName = "notes.md",
            initialDir = "/data/user/0/app/files",
            filters = listOf(filter),
        )

        val pickWire = WireCodec.Writer().also { pickOpts.encodeWire(it) }.toByteArray()
        val pickWireReader = WireCodec.Reader(pickWire)
        assertEquals(pickOpts, FilePickerOptions.decodeWire(pickWireReader))
        pickWireReader.requireEnd()

        val saveWire = WireCodec.Writer().also { saveOpts.encodeWire(it) }.toByteArray()
        val saveWireReader = WireCodec.Reader(saveWire)
        assertEquals(saveOpts, SaveFileOptions.decodeWire(saveWireReader))
        saveWireReader.requireEnd()

        val pickBin = BinWriter().also { pickOpts.encodeBin(it) }.toByteArray()
        assertEquals(pickOpts, FilePickerOptions.decodeBin(BinReader(pickBin)))

        val saveBin = BinWriter().also { saveOpts.encodeBin(it) }.toByteArray()
        assertEquals(saveOpts, SaveFileOptions.decodeBin(BinReader(saveBin)))

        for (kind in StandardPathKind.entries) {
            assertEquals(kind, StandardPathKind.fromRaw(kind.rawValue))
        }
        try {
            StandardPathKind.fromRaw(99)
            fail("expected IllegalArgumentException for unknown StandardPathKind")
        } catch (_: IllegalArgumentException) {
            // expected
        }
    }
}
