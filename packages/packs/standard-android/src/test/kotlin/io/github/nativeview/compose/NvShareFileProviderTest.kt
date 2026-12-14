package io.github.nativeview.compose

import android.content.Intent
import android.net.Uri
import android.app.Activity
import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvShareFileProviderTest {
    @Suppress("DEPRECATION")
    @Test
    fun chooserCarriesAReadGrantOnlyForStagedFiles() {
        val context = Robolectric.buildActivity(Activity::class.java).setup().get()
        val provider = context.packageManager.resolveContentProvider(
            "${context.packageName}.nativeview.share", 0,
        )!!
        assertFalse(provider.exported)
        assertTrue(provider.grantUriPermissions)
        val root = File(context.cacheDir, "nv_share").apply { mkdirs() }
        val nested = File(root, "handoff").apply { mkdirs() }
        val report = File(nested, "Résumé 1.md").apply { writeText("# Résumé\n\nHello 👋\n") }
        val otherCache = File(context.cacheDir, "other.md").apply { writeText("not staged") }
        val lookalike = File(context.cacheDir, "nv_share_extra").apply { mkdirs() }
        val privateFile = File(context.filesDir, "notes.db").apply { writeText("private") }
        val host = NvShareFileProvider.host(context)
        fun chooser(file: File) = host.buildChooserIntent(null, null, null, listOf(file.path), null)
        val chosen = chooser(report)!!
        val send = chosen.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)!!
        val uri = send.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)!!
        assertEquals("content", uri.scheme)
        assertEquals(provider.authority, uri.authority)
        assertEquals(report.name, uri.lastPathSegment)
        for (intent in listOf(chosen, send)) {
            assertTrue(intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
            assertEquals(0, intent.flags and Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            assertEquals(uri, intent.clipData!!.getItemAt(0).uri)
        }
        assertArrayEquals(report.readBytes(), context.contentResolver.openInputStream(uri)!!.use { it.readBytes() })

        assertNull(chooser(root))
        assertNull(chooser(nested))
        assertNull(chooser(File(root, "missing.md")))
        assertNull(chooser(File(root, "../other.md")))
        assertNull(chooser(otherCache))
        assertNull(chooser(File(lookalike, "other.md").apply { writeText("not staged") }))
        assertNull(chooser(privateFile))
        val alias = File(nested, "shortcut")
        java.nio.file.Files.createSymbolicLink(alias.toPath(), privateFile.toPath())
        assertNull(chooser(alias))
    }
}
