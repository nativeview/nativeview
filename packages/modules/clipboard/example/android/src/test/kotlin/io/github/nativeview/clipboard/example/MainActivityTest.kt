package io.github.nativeview.clipboard.example

import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.NvClipboardPolicy
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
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

        // Write PNG -> stages file in cacheDir & exposes content:// URI via ShowcaseFileProvider.
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_PNG).performClick()
        assertNull(activity.controller.lastError)
        assertEquals(true, activity.controller.formatPresence[ClipboardFormat.ImagePng])
        assertEquals(false, activity.controller.formatPresence[ClipboardFormat.FileList])
        assertTrue(File(activity.cacheDir, "nv_clipboard.png").isFile)

        // Read PNG back through Android ContentResolver -> ShowcaseFileProvider.
        activity.findByTag<Button>(MainActivity.TAG_BTN_READ_PNG).performClick()
        assertNull(activity.controller.lastError)
        assertArrayEquals(expectedPng, activity.controller.lastPngBytes)

        // Write File URI list -> verify format probe & read back exact URI list.
        val expectedFiles = listOf(
            "content://${ShowcaseFileProvider.authority(activity)}/docs/one.txt",
            "content://${ShowcaseFileProvider.authority(activity)}/docs/two.pdf",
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
    fun validationProbesRejectInvalidPayloadsWithoutClobberingClipboard() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()

        // Seed clipboard with valid plain text first.
        activity.findByTag<EditText>(MainActivity.TAG_INPUT_PLAIN).setText("keep-me-intact")
        activity.findByTag<Button>(MainActivity.TAG_BTN_WRITE_TEXT).performClick()
        assertEquals("keep-me-intact", activity.host.readText(ShowcaseController.DEFAULT_SURFACE_TOKEN))

        for (probe in ValidationProbe.entries) {
            activity.findByTag<Button>("probe_${probe.tagKey}").performClick()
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
    fun showcaseFileProviderRejectsTraversalOutsideCacheDir() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val traversalUri = Uri.parse("content://${ShowcaseFileProvider.authority(activity)}/cache/..%2Fsecret.txt")
        var rejected = false
        try {
            ShowcaseFileProvider.resolveContainedFile(activity, traversalUri)
        } catch (_: SecurityException) {
            rejected = true
        }
        assertTrue("ShowcaseFileProvider must reject path traversal", rejected)
    }
}
