package io.github.nativeview.clipboard.example

import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.NvClipboardPolicy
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
import org.robolectric.annotation.Config
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class MainActivityTest {

    private fun <T : View> MainActivity.findByTag(tag: String): T {
        @Suppress("UNCHECKED_CAST")
        return window.decorView.findViewWithTag<View>(tag) as T
    }

    @Test
    fun plainTextRichTextAndClearRoundTripThroughAndroidClipboardManager() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

        // Policy summary exposes single-source NvClipboardPolicy limits.
        val policyText = activity.findByTag<TextView>(MainActivity.TAG_POLICY_SUMMARY).text.toString()
        assertTrue(policyText.contains(NvClipboardPolicy.CLIPBOARD_MAX_FILE_LIST_COUNT.toString()))
        assertTrue(policyText.contains(NvClipboardPolicy.CLIPBOARD_MAX_IMAGE_PNG_BYTES.toString()))

        // Default pre-populated file URIs match ShowcaseFileProvider's staging path segment.
        val defaultFiles = activity.findByTag<EditText>(MainActivity.TAG_INPUT_FILES).text.toString()
        val expectedPrefix =
            "content://${ShowcaseFileProvider.authority(activity)}/${ShowcaseFileProvider.CACHE_SEGMENT}/"
        assertTrue(defaultFiles.startsWith(expectedPrefix))

        // Plain text write -> verify Android ClipboardManager -> read back -> probe formats.
        val plainInput = activity.findByTag<EditText>(MainActivity.TAG_INPUT_PLAIN)
        plainInput.setText("Android Showcase UTF-8")
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_TEXT).performClick()

        assertEquals("Android Showcase UTF-8", cm.primaryClip?.getItemAt(0)?.text?.toString())
        assertTrue(activity.controller.hasText)
        assertEquals(true, activity.controller.formatPresence[ClipboardFormat.PlainText])

        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_TEXT).performClick()
        assertEquals("Android Showcase UTF-8", activity.controller.lastPlainText)
        assertNull(activity.controller.lastError)
        assertNull(activity.controller.lastErrorStatus)

        // Rich text (plain + HTML) write -> read back.
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_RICH_PLAIN).setText("Rich Plain")
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_RICH_HTML).setText("<b>Rich HTML</b>")
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_RICH).performClick()

        assertEquals(true, activity.controller.formatPresence[ClipboardFormat.Html])
        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_RICH).performClick()
        assertEquals("Rich Plain", activity.controller.lastRich?.plainText)
        assertEquals("<b>Rich HTML</b>", activity.controller.lastRich?.html)

        // Clear clipboard removes clip and updates format probes.
        activity.findByTag<Button>(MainActivity.TAG_BTN_CLEAR).performClick()
        assertFalse(activity.controller.hasText)
        assertEquals(false, activity.controller.formatPresence[ClipboardFormat.PlainText])
        assertEquals(false, activity.controller.formatPresence[ClipboardFormat.Html])

        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_TEXT).performClick()
        assertNull(activity.controller.lastPlainText)
    }

    @Test
    fun pngImageAndFileUriListRoundTripViaShowcaseFileProvider() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val expectedPng = Payloads.makeSamplePngBytes()

        // PNG starts with single-source NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.
        for ((idx, sigByte) in NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.withIndex()) {
            assertEquals(sigByte.toByte(), expectedPng[idx])
        }

        // Write PNG -> stages file in cacheDir/nv_clipboard & exposes content:// URI via ShowcaseFileProvider.
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_PNG).performClick()
        assertNull(activity.controller.lastError)
        assertNull(activity.controller.lastErrorStatus)
        assertEquals(true, activity.controller.formatPresence[ClipboardFormat.ImagePng])
        assertEquals(false, activity.controller.formatPresence[ClipboardFormat.FileList])
        val stagedFile = File(ShowcaseFileProvider.stagingDir(activity), "nv_clipboard.png")
        assertTrue(stagedFile.isFile)

        // ContentResolver.query returns OpenableColumns.DISPLAY_NAME and SIZE for the staged PNG.
        val stagedUri = ShowcaseFileProvider.uriForFile(activity.applicationContext, stagedFile)
        val cursor = activity.contentResolver.query(stagedUri, null, null, null, null)
        assertNotNull("ShowcaseFileProvider.query must return a non-null cursor", cursor)
        cursor!!.use { c ->
            assertTrue(c.moveToFirst())
            assertEquals(
                "nv_clipboard.png",
                c.getString(c.getColumnIndexOrThrow(OpenableColumns.DISPLAY_NAME)),
            )
            assertEquals(
                expectedPng.size.toLong(),
                c.getLong(c.getColumnIndexOrThrow(OpenableColumns.SIZE)),
            )
        }

        // Read PNG back through Android ContentResolver -> ShowcaseFileProvider.
        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_PNG).performClick()
        assertNull(activity.controller.lastError)
        assertArrayEquals(expectedPng, activity.controller.lastPngBytes)

        // Write File URI list -> verify format probe & read back exact URI list.
        val expectedFiles = listOf(
            "content://${ShowcaseFileProvider.authority(activity)}/${ShowcaseFileProvider.CACHE_SEGMENT}/one.txt",
            "content://${ShowcaseFileProvider.authority(activity)}/${ShowcaseFileProvider.CACHE_SEGMENT}/two.pdf",
        )
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_FILES)
            .setText(expectedFiles.joinToString("\n"))
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_FILES).performClick()
        assertNull(activity.controller.lastError)
        assertEquals(true, activity.controller.formatPresence[ClipboardFormat.FileList])
        assertEquals(false, activity.controller.formatPresence[ClipboardFormat.ImagePng])

        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_FILES).performClick()
        assertEquals(expectedFiles, activity.controller.lastFiles)

        val status = activity.findByTag<TextView>(MainActivity.TAG_STATUS_READOUT).text.toString()
        assertTrue(status.contains("Files (2)"))
    }

    @Test
    fun validationProbesRejectInvalidPayloadsWithTypedInvalidArgStatus() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()

        // Seed clipboard with valid plain text first.
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_PLAIN).setText("keep-me-intact")
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_TEXT).performClick()
        assertEquals("keep-me-intact", activity.host.readText(ShowcaseController.DEFAULT_SURFACE_TOKEN))

        for (probe in ValidationProbe.entries) {
            activity.findByTag<Button>("probe_${probe.tagKey}").performClick()
            assertEquals(
                "probe ${probe.name} must record typed INVALID_ARG status",
                WireCodec.ModStatus.INVALID_ARG.code,
                activity.controller.lastErrorStatus,
            )
            val err = activity.controller.lastError
            assertNotNull("probe ${probe.name} must record an error", err)
            assertTrue(
                "probe ${probe.name} should fail with INVALID_ARG, got: $err",
                err!!.contains("INVALID_ARG"),
            )
            // Prior valid clipboard content stays intact after every rejected write.
            assertEquals("keep-me-intact", activity.host.readText(ShowcaseController.DEFAULT_SURFACE_TOKEN))
        }

        val logText = activity.findByTag<TextView>(MainActivity.TAG_OPERATION_LOG).text.toString()
        assertTrue(logText.contains("ERR:"))
        assertTrue(logText.contains("INVALID_ARG"))
    }

    @Test
    fun showcaseFileProviderEnforcesContainmentAuthorityReadOnlyAndUriGeneration() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val authority = ShowcaseFileProvider.authority(activity)

        // Stage a valid file inside cacheDir/nv_clipboard so write-mode rejection tests reach mode checks.
        val stagingDir = ShowcaseFileProvider.stagingDir(activity).apply { mkdirs() }
        val stagedFile = File(stagingDir, "sample.txt").apply { writeText("hello") }
        val validUri = ShowcaseFileProvider.uriForFile(activity.applicationContext, stagedFile)

        // 1. contentResolver.openFileDescriptor rejects path traversal.
        val traversalUri = Uri.parse("content://$authority/${ShowcaseFileProvider.CACHE_SEGMENT}/..%2Fsecret.txt")
        assertThrowsSecurityException("path traversal via ContentResolver") {
            activity.contentResolver.openFileDescriptor(traversalUri, "r")
        }

        // 2. resolveContainedFile and ContentResolver reject wrong authority & wrong scheme.
        val wrongAuthorityUri = Uri.parse("content://evil.other.provider/${ShowcaseFileProvider.CACHE_SEGMENT}/sample.txt")
        assertThrowsSecurityException("wrong authority in resolveContainedFile") {
            ShowcaseFileProvider.resolveContainedFile(activity, wrongAuthorityUri)
        }
        val wrongSchemeUri = Uri.parse("file://$authority/${ShowcaseFileProvider.CACHE_SEGMENT}/sample.txt")
        assertThrowsSecurityException("non-content scheme in resolveContainedFile") {
            ShowcaseFileProvider.resolveContainedFile(activity, wrongSchemeUri)
        }

        // 3. contentResolver.openFileDescriptor rejects write modes ("w", "rw").
        for (mode in listOf("w", "rw")) {
            assertThrowsSecurityException("write mode '$mode' via ContentResolver") {
                activity.contentResolver.openFileDescriptor(validUri, mode)
            }
        }

        // 4. uriForFile rejects files outside stagingDir (never aliases via file.name) and nested files.
        val outsideFile = File(activity.cacheDir, "outside.txt").apply { writeText("nope") }
        assertThrowsSecurityException("out-of-root file in uriForFile") {
            ShowcaseFileProvider.uriForFile(activity.applicationContext, outsideFile)
        }
        val nestedDir = File(stagingDir, "nested").apply { mkdirs() }
        val nestedFile = File(nestedDir, "child.txt").apply { writeText("nope") }
        assertThrowsSecurityException("nested file in uriForFile") {
            ShowcaseFileProvider.uriForFile(activity.applicationContext, nestedFile)
        }

        // 5. %00 (NUL) and ASCII control characters throw SecurityException (never raw IOException).
        val nulUri = Uri.parse("content://$authority/${ShowcaseFileProvider.CACHE_SEGMENT}/bad%00name.txt")
        assertThrowsSecurityException("NUL segment in resolveContainedFile") {
            ShowcaseFileProvider.resolveContainedFile(activity, nulUri)
        }
        assertThrowsSecurityException("NUL segment via ContentResolver") {
            activity.contentResolver.openFileDescriptor(nulUri, "r")
        }
        val ctrlUri = Uri.parse("content://$authority/${ShowcaseFileProvider.CACHE_SEGMENT}/bad%0Aname.txt")
        assertThrowsSecurityException("ASCII control char segment in resolveContainedFile") {
            ShowcaseFileProvider.resolveContainedFile(activity, ctrlUri)
        }
        val nulFile = File(stagingDir, "bad\u0000name.txt")
        assertThrowsSecurityException("NUL path in uriForFile") {
            ShowcaseFileProvider.uriForFile(activity.applicationContext, nulFile)
        }
    }

    @Test
    fun activityLifecycleDetachesOnDestroyAndRestoresStateAcrossConfigChange() {
        val controller1 = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity1 = controller1.get()

        activity1.findByTag<EditText>(MainActivity.TAG_INPUT_PLAIN).setText("Saved Plain Draft")
        activity1.findByTag<EditText>(MainActivity.TAG_INPUT_RICH_HTML).setText("<i>Saved HTML</i>")
        activity1.findByTag<Button>("probe_${ValidationProbe.BadPngHeader.tagKey}").performClick()
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity1.controller.lastErrorStatus)

        val savedState = Bundle()
        controller1.saveInstanceState(savedState)
        controller1.destroy()
        assertNull("onDestroy must detach controller.onChanged", activity1.controller.onChanged)

        val activity2 = Robolectric.buildActivity(MainActivity::class.java).setup(savedState).get()
        assertEquals("Saved Plain Draft", activity2.findByTag<EditText>(MainActivity.TAG_INPUT_PLAIN).text.toString())
        assertEquals("<i>Saved HTML</i>", activity2.findByTag<EditText>(MainActivity.TAG_INPUT_RICH_HTML).text.toString())
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, activity2.controller.lastErrorStatus)
        assertNotNull(activity2.controller.lastError)
        assertTrue(activity2.controller.logEntries.any { it.contains("INVALID_ARG") })
    }

    private fun assertThrowsSecurityException(label: String, block: () -> Unit) {
        try {
            block()
            fail("Expected SecurityException for $label")
        } catch (_: SecurityException) {
            // Expected.
        }
    }
}
