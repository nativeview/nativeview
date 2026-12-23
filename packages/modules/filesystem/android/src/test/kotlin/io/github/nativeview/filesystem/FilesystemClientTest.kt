package io.github.nativeview.filesystem

import android.net.Uri
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AccessMode
import io.github.nativeview.hybrid.FileFilter
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemCapabilities
import io.github.nativeview.hybrid.FilesystemClient
import io.github.nativeview.hybrid.FilesystemDirectConstants
import io.github.nativeview.hybrid.GrantState
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind
import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class FilesystemClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    private class StubPickerDelegate(
        private val holdPending: Boolean = false,
    ) : DocumentPickerDelegate {
        var cleared = false

        override fun launchOpenSingle(mimeTypes: Array<String>, onResult: (Uri?) -> Unit) {
            if (!holdPending) onResult(Uri.parse("content://example/doc/1"))
        }

        override fun launchOpenMultiple(mimeTypes: Array<String>, onResult: (List<Uri>) -> Unit) {
            if (!holdPending) {
                onResult(listOf(Uri.parse("content://example/doc/1"), Uri.parse("content://example/doc/2")))
            }
        }

        override fun launchOpenTree(onResult: (Uri?) -> Unit) {
            if (!holdPending) onResult(Uri.parse("content://example/tree/root"))
        }

        override fun launchCreateDocument(suggestedName: String, mimeType: String, onResult: (Uri?) -> Unit) {
            if (!holdPending) onResult(Uri.parse("content://example/saved/$suggestedName"))
        }

        override fun clearCallbacks() {
            cleared = true
        }
    }

    private class MockFilesystemTransport : NvTransport {
        override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
            assertEquals(FilesystemDirectConstants.SERVICE_ID, serviceId)
            if (methodId == FilesystemDirectConstants.METHOD_CAPABILITIES) {
                val w = WireCodec.Writer()
                FilesystemCapabilities(
                    supportsAppStorage = true,
                    supportsUserDirs = true,
                    supportsPickFiles = true,
                    supportsPickDirectories = true,
                    supportsSaveInPlace = true,
                    supportsFileIo = true,
                    supportsPersistableGrants = true,
                    supportsRawPaths = false,
                ).encodeWire(w)
                return w.toByteArray()
            }
            if (methodId == FilesystemDirectConstants.METHOD_STANDARD_PATH) {
                val r = WireCodec.Reader(request)
                val kind = StandardPathKind.fromRaw(r.readU8())
                r.requireEnd()
                return "/mock/${kind.name.lowercase()}".toByteArray(Charsets.UTF_8)
            }
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown sync")
        }

        override fun invokeAsync(
            serviceId: Int,
            methodId: Int,
            request: ByteArray,
            onDone: NvTransport.Completion,
        ): NvTransport.CancelHandle {
            assertEquals(FilesystemDirectConstants.SERVICE_ID, serviceId)
            when (methodId) {
                FilesystemDirectConstants.METHOD_PICK_FILES -> {
                    val w = WireCodec.Writer()
                    w.putU32(1)
                    w.putStr("content://mock/picked.txt")
                    onDone.onComplete(WireCodec.ModStatus.OK.code, w.toByteArray())
                }
                FilesystemDirectConstants.METHOD_SAVE_FILE -> {
                    val r = WireCodec.Reader(request)
                    val opts = SaveFileOptions.decodeWire(r)
                    r.requireEnd()
                    if (opts.defaultName == null) {
                        onDone.onComplete(WireCodec.ModStatus.OK.code, byteArrayOf(0))
                    } else {
                        val bytes = "content://mock/${opts.defaultName}".toByteArray(Charsets.UTF_8)
                        onDone.onComplete(WireCodec.ModStatus.OK.code, byteArrayOf(1) + bytes)
                    }
                }
                else -> onDone.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
            }
            return NvTransport.CancelHandle {}
        }

        override fun subscribeEvents(
            serviceId: Int,
            listener: NvTransport.EventListener,
        ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
    }

    @Test
    fun inProcessAndDefaultRegistryClientUsesAndroidFilesystemHost() = runTest {
        val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()
        val host = AndroidFilesystemHost(
            context = ctx,
            pickerDelegate = StubPickerDelegate(),
            mainExecutor = Executor { it.run() },
        )
        NvServiceRegistry.registerProvider(FilesystemDirectConstants.SERVICE_ID, host)

        val client = FilesystemClient()
        val caps = client.capabilities()
        assertTrue(caps.supportsAppStorage)
        assertTrue(caps.supportsFileIo)
        assertTrue(caps.supportsPersistableGrants)
        assertFalse(caps.supportsRawPaths)

        val dataPath = client.standardPath(StandardPathKind.Data)
        assertTrue(dataPath.isNotEmpty())

        // Local file I/O + grant lifecycle via FilesystemClient.
        val sampleFile = File(dataPath, "v2_sample.bin")
        val payload = byteArrayOf(1, 2, 3, 127, -1)
        client.writeFile(sampleFile.absolutePath, payload)
        assertArrayEquals(payload, client.readFile(sampleFile.absolutePath))
        assertArrayEquals(payload, client.readFile(sampleFile.toURI().toString()))
        assertEquals(GrantState.Granted, client.checkGrant(sampleFile.absolutePath, AccessMode.ReadWrite))
        assertEquals(GrantState.Granted, client.requestGrant(sampleFile.absolutePath, AccessMode.Read))
        val token = client.persistGrant(sampleFile.absolutePath, AccessMode.ReadWrite)
        assertEquals(sampleFile.canonicalPath, client.resolveGrant(token))
        client.releaseGrant(token)
        client.deleteFile(sampleFile.absolutePath)
        assertEquals(GrantState.Denied, client.checkGrant(sampleFile.absolutePath, AccessMode.Read))

        val picked = client.pickFiles(
            FilePickerOptions(
                title = "Open",
                filters = listOf(FileFilter("Text", listOf("txt"))),
                allowMultiple = true,
                pickDirectories = false,
            ),
        )
        assertEquals(2, picked.size)
        assertEquals("content://example/doc/1", picked[0])

        val saved = client.saveFile(SaveFileOptions(title = "Save", defaultName = "report.txt"))
        assertEquals("content://example/saved/report.txt", saved)

        // Coroutine cancellation cancels pending host request.
        val hangingHost = AndroidFilesystemHost(
            context = ctx,
            pickerDelegate = StubPickerDelegate(holdPending = true),
            mainExecutor = Executor { it.run() },
        )
        val hangingClient = FilesystemClient(hangingHost)
        val job = async { hangingClient.pickFiles(FilePickerOptions()) }
        testScheduler.runCurrent()
        job.cancel()
        assertTrue(job.isCancelled)
    }

    @Test
    fun mockTransportClientRoundTripsStandardPathPickAndSave() = runTest {
        val client = FilesystemClient(MockFilesystemTransport())
        assertEquals("/mock/cache", client.standardPath(StandardPathKind.Cache))
        assertEquals(listOf("content://mock/picked.txt"), client.pickFiles(FilePickerOptions()))
        assertEquals("content://mock/export.csv", client.saveFile(SaveFileOptions(defaultName = "export.csv")))
        assertNull(client.saveFile(SaveFileOptions(defaultName = null)))
    }

    @Test
    fun reviewRegressionsCapabilitiesDirsUriSecurityAndReleaseGrant() = runTest {
        val baseCtx = ApplicationProvider.getApplicationContext<android.content.Context>()
        val tempUriPerms = HashMap<String, Int>()
        val ctx = object : android.content.ContextWrapper(baseCtx) {
            override fun getApplicationContext(): android.content.Context = this
            override fun checkCallingOrSelfUriPermission(uri: Uri, modeFlags: Int): Int {
                val held = tempUriPerms[uri.toString()] ?: 0
                return if ((held and modeFlags) == modeFlags) {
                    android.content.pm.PackageManager.PERMISSION_GRANTED
                } else {
                    android.content.pm.PackageManager.PERMISSION_DENIED
                }
            }
        }

        // Finding 11: picker capabilities reflect attached pickerDelegate.
        val noPickerHost = AndroidFilesystemHost(context = ctx, pickerDelegate = null)
        val noPickerCaps = noPickerHost.capabilities(0L)
        assertFalse(noPickerCaps.supportsPickFiles)
        assertFalse(noPickerCaps.supportsPickDirectories)
        assertFalse(noPickerCaps.supportsSaveInPlace)
        noPickerHost.attachPicker(StubPickerDelegate())
        val withPickerCaps = noPickerHost.capabilities(0L)
        assertTrue(withPickerCaps.supportsPickFiles)
        assertTrue(withPickerCaps.supportsPickDirectories)
        assertTrue(withPickerCaps.supportsSaveInPlace)

        val client = FilesystemClient(noPickerHost)
        val dataPath = client.standardPath(StandardPathKind.Data)
        val dir = File(dataPath, "keep_dir").apply { mkdirs() }
        val inner = File(dir, "inside.txt").apply { writeText("keep") }

        // Finding 3 & 10: read/write/delete on directory returns IO_ERROR and leaves directory intact.
        for (op in listOf<suspend () -> Unit>(
            { client.readFile(dir.absolutePath) },
            { client.writeFile(dir.absolutePath, byteArrayOf(1)) },
            { client.deleteFile(dir.absolutePath) },
        )) {
            try {
                op()
                fail("expected IO_ERROR on directory")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.IO_ERROR.code, e.statusCode())
            }
        }
        assertTrue(inner.exists())

        // Finding 6: RFC 8089 URI security (non-local host, malformed %, localhost boundary, case-insensitive).
        val spaced = File(dir, "hello world.txt").apply { writeBytes("ok".toByteArray()) }
        val encoded = spaced.absolutePath.replace(" ", "%20")
        assertArrayEquals("ok".toByteArray(), client.readFile("FILE://LOCALHOST$encoded"))
        for (bad in listOf(
            "file://evil.com/etc/passwd",
            "file://localhostfoo/etc/passwd",
            "file:///tmp/a%00b",
            "file:///tmp/a%ZZb",
            "file:///tmp/a%2",
            "file://localhost",
        )) {
            try {
                client.readFile(bad)
                fail("expected INVALID_ARG for $bad")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
        }
        try {
            client.readFile("https://example.com/a.txt")
            fail("expected UNSUPPORTED for https://")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
        }

        // Finding 8: checkGrant consults temporary URI grants, returns Prompt on lower mode,
        // and releaseGrant on non-persisted content:// returns NOT_FOUND.
        val safUri = "content://example/doc/temp1"
        assertEquals(GrantState.Prompt, client.checkGrant(safUri, AccessMode.Read))
        tempUriPerms[safUri] = android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION
        assertEquals(GrantState.Granted, client.checkGrant(safUri, AccessMode.Read))
        assertEquals(GrantState.Prompt, client.checkGrant(safUri, AccessMode.ReadWrite))
        tempUriPerms[safUri] = android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or
            android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        assertEquals(GrantState.Granted, client.checkGrant(safUri, AccessMode.ReadWrite))
        try {
            client.releaseGrant("content://example/ungranted/1")
            fail("expected NOT_FOUND for unpersisted content:// grant")
        } catch (e: DirectException) {
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, e.statusCode())
        }

        // Finding 9: I/O executes on the configured background ioExecutor, not caller thread.
        val callerThread = Thread.currentThread()
        val workerThreadRef = java.util.concurrent.atomic.AtomicReference<Thread>(callerThread)
        val latch = java.util.concurrent.CountDownLatch(1)
        noPickerHost.readFile(0L, 42L, spaced.absolutePath) { status, _ ->
            assertEquals(WireCodec.ModStatus.OK.code, status)
            workerThreadRef.set(Thread.currentThread())
            latch.countDown()
        }
        assertTrue(latch.await(5, java.util.concurrent.TimeUnit.SECONDS))
        assertTrue("AndroidFilesystemHost I/O must run off caller thread", workerThreadRef.get() !== callerThread)

        dir.deleteRecursively()
    }
}
