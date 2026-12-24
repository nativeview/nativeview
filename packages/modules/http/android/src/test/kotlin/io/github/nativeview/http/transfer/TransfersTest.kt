package io.github.nativeview.http.transfer

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.Fixture
import io.github.nativeview.http.RawServer
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.http.assertStatus
import io.github.nativeview.http.eventually
import io.github.nativeview.http.payload
import io.github.nativeview.http.unsigned
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpConflictPolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.TransferStateEvent
import io.github.nativeview.hybrid.UploadRequest
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okhttp3.mockwebserver.SocketPolicy
import okio.Buffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TransfersTest {
    @get:Rule
    internal val fixture = Fixture()
    private val engine get() = fixture.engine
    private val events get() = fixture.events
    private val content = payload(600_000)
    private lateinit var directory: File
    private val dest get() = File(directory, "file.bin")

    @Before
    fun createDirectory() {
        directory = fixture.file("downloads").apply { mkdirs() }
        fixture.route = { serve(it) }
    }

    /** Serves [content] with byte ranges, slowly for paths containing `slow`. */
    private fun serve(
        request: RecordedRequest,
        etag: String? = "\"v1\"",
        range: (Int) -> String = { "bytes $it-${content.size - 1}/${content.size}" },
    ): MockResponse {
        val offset = request.getHeader("Range")?.removePrefix("bytes=")?.removeSuffix("-")?.toInt()
        val valid = offset != null && request.getHeader("If-Range") == etag
        val response = MockResponse().setBody(Buffer().write(content, if (valid) offset!! else 0, content.size - (if (valid) offset!! else 0)))
        if (valid) response.setResponseCode(206).setHeader("Content-Range", range(offset!!))
        etag?.let { response.setHeader("ETag", it) }
        if ("slow" in request.path!!) response.throttleBody(20_000, 20, TimeUnit.MILLISECONDS)
        return response
    }

    private fun download(path: String = "/", session: Long = 0, edit: DownloadRequest.() -> DownloadRequest = { this }) =
        engine.startDownload(session, DownloadRequest(url = fixture.url(path), destPath = dest.path, mode = HttpTransferMode.Foreground).edit())

    private fun resume(token: ByteArray, session: Long = 0, edit: ResumeTransferRequest.() -> ResumeTransferRequest = { this }) =
        engine.resumeTransfer(session, ResumeTransferRequest(resumeToken = token, mode = HttpTransferMode.Foreground).edit())

    private fun completes(id: String) {
        events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        assertEquals(listOf("file.bin"), leftovers())
    }

    private fun fails(id: String, message: String) {
        val failed = events.awaitState(id, HttpTransferState.Failed)
        assertTrue(failed.errorMessage, failed.errorMessage!!.contains(message))
        assertFalse(dest.exists() && dest.length() == content.size.toLong())
        assertTrue(leftovers().toString(), leftovers().none { "nvpart" in it })
    }

    private fun leftovers() = directory.list()!!.toList()

    private fun pausedAfter(bytes: Long, path: String = "/slow", edit: DownloadRequest.() -> DownloadRequest = { this }): Pair<String, ByteArray> {
        val id = download(path, edit = edit)
        eventually { engine.listTransfers(0).single { it.transferId == id }.bytesTransferred > bytes }
        val token = checkNotNull(engine.pauseTransfer(id))
        events.awaitState(id, HttpTransferState.Paused)
        return id to token
    }

    @Test
    fun downloadsAtomicallyWithProgress() {
        val sha = MessageDigest.getInstance("SHA-256").digest(content)
        val id = download { copy(expectedSha256 = sha, transferId = "mine", headers = listOf(HttpHeader("X-A", "1"))) }
        assertEquals("mine", id)
        completes(id)
        assertEquals(
            listOf(HttpTransferState.Queued, HttpTransferState.Running, HttpTransferState.Completed),
            events.statesOf(id),
        )
        val info = engine.listTransfers(0).single()
        assertEquals(HttpTransferState.Completed, info.state)
        assertEquals(content.size.toLong(), info.bytesTransferred)
        assertEquals(content.size.toLong(), info.totalBytes)
        assertEquals("1", fixture.requests.single().getHeader("X-A"))
        assertEquals("identity", fixture.requests.single().getHeader("Accept-Encoding"))
        val progress = events.progress.map { it.progress.bytesTransferred }
        assertEquals(progress.sorted(), progress)
        assertEquals(content.size.toLong(), progress.last())
        assertTrue("${progress.size} events", progress.size <= content.size / NvHttpPolicy.PROGRESS_MIN_BYTES_DELTA + 8)
        assertNotNull(events.states.last().metrics)
        assertNull(engine.pauseTransfer(id))
    }

    @Test
    fun reportsFailuresAndLeavesNothingBehind() {
        fails(download { copy(expectedSha256 = ByteArray(32)) }, "SHA-256")
        fixture.route = { MockResponse().setResponseCode(404) }
        fails(download(), "HTTP 404")
        assertEquals(404, engine.listTransfers(0).last().statusCode!!.toInt())
        fixture.route = { serve(it).setSocketPolicy(SocketPolicy.DISCONNECT_DURING_RESPONSE_BODY) }
        fails(download(), "")
        dest.mkdirs()
        assertStatus(ModStatus.INVALID_ARG) { download() }
        dest.delete()
        fixture.route = { r -> serve(r).also { dest.mkdirs() } }
        fails(download(), "directory")
    }

    @Test
    fun rejectsInvalidRequests() {
        assertStatus(ModStatus.INVALID_ARG) { download { copy(destPath = " ") } }
        assertStatus(ModStatus.INVALID_ARG) { download { copy(expectedSha256 = ByteArray(5)) } }
        assertStatus(ModStatus.INVALID_ARG) { download { copy(headers = listOf(HttpHeader("Range", "bytes=0-1"))) } }
        assertStatus(ModStatus.PERMISSION_DENIED) { download { copy(url = "ftp://a/b") } }
        assertStatus(ModStatus.NOT_FOUND) { download(session = 9) }
        assertStatus(ModStatus.NOT_FOUND) { engine.pauseTransfer("none") }
        assertStatus(ModStatus.NOT_FOUND) { engine.cancelTransfer("none") }
        assertStatus(ModStatus.CODEC) { resume(byteArrayOf(1, 2, 3)) }
        assertStatus(ModStatus.CODEC) { resume(ByteArray(0)) }
        assertTrue(engine.listTransfers(0).isEmpty())
        assertTrue(events.states.isEmpty())
    }

    @Test
    fun neverReplacesAFileItMustNot() {
        dest.writeText("precious")
        assertStatus(ModStatus.INVALID_ARG) { download { copy(conflictPolicy = HttpConflictPolicy.FailIfExists) } }
        dest.delete()
        // The file appears while the download runs.
        val id = download("/slow") { copy(conflictPolicy = HttpConflictPolicy.FailIfExists) }
        events.awaitState(id, HttpTransferState.Running)
        dest.writeText("precious")
        fails(id, "exists")
        assertEquals("precious", dest.readText())
        dest.delete()
        completes(download { copy(conflictPolicy = HttpConflictPolicy.FailIfExists) })
        dest.writeText("old")
        completes(download { copy(conflictPolicy = HttpConflictPolicy.Overwrite) })
    }

    @Test
    fun onlyOneOfManyWinsTheName() {
        val ids = List(8) { download("/slow") { copy(conflictPolicy = HttpConflictPolicy.FailIfExists) } }
        eventually { ids.all { id -> events.statesOf(id).last() in Transfer.finished } }
        assertEquals(1, ids.count { events.statesOf(it).last() == HttpTransferState.Completed })
        completes(ids.single { events.statesOf(it).last() == HttpTransferState.Completed })
    }

    @Test
    fun pausesAndResumes() {
        val sha = MessageDigest.getInstance("SHA-256").digest(content)
        val (id, token) = pausedAfter(100_000)
        assertFalse(dest.exists())
        assertArrayEquals(token, engine.pauseTransfer(id))
        val partial = directory.listFiles()!!.single().length()

        val resumed = resume(token) { copy(transferId = id, expectedSha256 = sha) }
        assertEquals(id, resumed)
        eventually { events.statesOf(id).last() == HttpTransferState.Completed }
        completes(id)
        val request = fixture.requests.last()
        assertEquals("bytes=$partial-", request.getHeader("Range"))
        assertEquals("\"v1\"", request.getHeader("If-Range"))
        assertEquals(1, engine.listTransfers(0).size)
    }

    @Test
    fun pausingBeforeTheFirstByteYieldsAUsableToken() {
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        val id = download()
        val token = checkNotNull(engine.pauseTransfer(id))
        fixture.route = { serve(it) }
        completes(resume(token))
        assertNull(fixture.requests.last().getHeader("Range"))
        assertEquals(HttpTransferState.Paused, events.statesOf(id).last())
    }

    @Test
    fun aChangedFileStartsOver() {
        val (_, token) = pausedAfter(100_000)
        fixture.route = { serve(it, etag = "\"v2\"") }
        completes(resume(token))
        assertNotNull(fixture.requests.last().getHeader("Range"))
    }

    @Test
    fun withoutAStrongValidatorItStartsOver() {
        for (headers in listOf(listOf("ETag: W/\"weak\""), emptyList(), listOf("Last-Modified: Wed, 21 Oct 2015 07:28:00 GMT", "Date: Wed, 21 Oct 2015 07:28:00 GMT"))) {
            fixture.route = { r -> serve(r, etag = null).apply { headers.forEach { addHeader(it) } } }
            val (_, token) = pausedAfter(50_000)
            completes(resume(token))
            assertNull(fixture.requests.last().getHeader("Range"))
            dest.delete()
        }
        val date = "Wed, 21 Oct 2015 07:28:00 GMT"
        fixture.route = { r -> serve(r, etag = null).addHeader("Last-Modified: $date").addHeader("Date: Wed, 21 Oct 2015 07:29:00 GMT") }
        val (_, token) = pausedAfter(50_000)
        fixture.route = { r -> serve(r, etag = date) }
        completes(resume(token))
        assertEquals(date, fixture.requests.last().getHeader("If-Range"))
    }

    @Test
    fun checksEveryPartOfAPartialResponse() {
        val size = content.size
        val answers = listOf<Pair<(Int) -> String, String>>(
            { at: Int -> "bytes ${at + 1}-${size - 1}/$size" } to "starts at",
            { at: Int -> "bytes $at-${size - 2}/$size" } to "ends at",
            { at: Int -> "bytes $at-${size - 1}/*" } to "",
            { at: Int -> "bytes $at-$size/${size + 1}" } to "instead of",
            { at: Int -> "bytes $at-${size - 1}/${size - 5}" } to "Content-Range",
            { _: Int -> "junk" } to "Content-Range",
        )
        for ((range, message) in answers) {
            fixture.route = { serve(it) }
            val (_, token) = pausedAfter(50_000)
            fixture.route = { r -> serve(r, range = range) }
            val id = resume(token)
            // An unknown total is fine as long as the size known before confirms the end.
            if (message.isEmpty()) completes(id) else fails(id, message)
            dest.delete()
        }
        fixture.route = { MockResponse().setResponseCode(206).setHeader("Content-Range", "bytes 0-9/100").setBody("0123456789") }
        fails(download(), "ends at")
        fixture.route = { MockResponse().setResponseCode(206).setHeader("Content-Range", "bytes 0-9/*").setBody("0123456789") }
        fails(download(), "size of the file")
        fixture.route = { serve(it) }
        val (_, token) = pausedAfter(50_000)
        fixture.route = { MockResponse().setResponseCode(416) }
        fails(resume(token), "HTTP 416")
    }

    @Test
    fun aPartialResponseThatBreaksOffNeverCompletes() {
        val (_, token) = pausedAfter(50_000)
        val offset = directory.listFiles()!!.single().length()
        val server = fixture.closeLater(RawServer { socket, _ ->
            socket.send("HTTP/1.1 206 Partial\r\nContent-Range: bytes $offset-${content.size - 1}/${content.size}\r\nETag: \"v1\"\r\n\r\nshort")
        })
        val decoded = ResumeToken.decode(token)
        val moved = ResumeToken(server.url, decoded.validator, decoded.bytes, decoded.tempPath, decoded.destPath, decoded.totalBytes)
        fails(resume(moved.encode()), "ended at byte")
    }

    @Test
    fun aRejectedResumeLeavesThePausedTransferAlone() {
        val (id, token) = pausedAfter(50_000)
        val active = download("/slow") { copy(destPath = dest.path + ".other", transferId = "busy") }
        val partial = File(ResumeToken.decode(token).tempPath)
        val length = partial.length()
        dest.writeText("in the way")
        assertStatus(ModStatus.INVALID_ARG) { resume(token) { copy(transferId = "busy") } }
        assertStatus(ModStatus.INVALID_ARG) { resume(token) { copy(expectedSha256 = ByteArray(3)) } }
        assertStatus(ModStatus.INVALID_ARG) { resume(token) { copy(conflictPolicy = HttpConflictPolicy.FailIfExists) } }
        assertStatus(ModStatus.INVALID_ARG) { resume(token) { copy(headers = listOf(HttpHeader("A", "\n"))) } }
        assertStatus(ModStatus.NOT_FOUND) { resume(token, session = 77) }
        assertEquals(length, partial.length())
        assertEquals(HttpTransferState.Paused, engine.listTransfers(0).single { it.transferId == id }.state)
        assertArrayEquals(token, engine.pauseTransfer(id))
        engine.cancelTransfer(active)
        events.awaitState(active, HttpTransferState.Cancelled)
        val resumed = resume(token)
        events.awaitState(resumed, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        assertTrue(engine.listTransfers(0).none { it.transferId == id })
    }

    @Test
    fun aPartialFileHasOneOwner() {
        val (_, token) = pausedAfter(50_000)
        fixture.route = { r -> serve(r).setBodyDelay(500, TimeUnit.MILLISECONDS) }
        val first = resume(token)
        assertStatus(ModStatus.INVALID_ARG) { resume(token) }
        completes(first)
    }

    @Test
    fun activeIdsCannotBeReused() {
        val id = download("/slow") { copy(transferId = "a") }
        assertStatus(ModStatus.INVALID_ARG) { download { copy(transferId = "a") } }
        engine.pauseTransfer(id)
        assertStatus(ModStatus.INVALID_ARG) { download { copy(transferId = "a") } }
        engine.cancelTransfer(id)
        events.awaitState(id, HttpTransferState.Cancelled)
        completes(download { copy(transferId = "a") })
        assertEquals(1, engine.listTransfers(0).size)
    }

    @Test
    fun cancellingAlwaysWinsExactlyOnce() {
        repeat(40) { round ->
            val id = download("/slow") { copy(destPath = "${dest.path}.$round") }
            if (round % 4 != 0) eventually { engine.listTransfers(0).single { it.transferId == id }.bytesTransferred > 0 }
            val pauser = thread { engine.pauseTransfer(id) }
            val canceller = thread {
                if (round % 2 == 0) Thread.sleep((round % 7).toLong())
                engine.cancelTransfer(id)
            }
            pauser.join()
            canceller.join()
            events.awaitState(id, HttpTransferState.Cancelled)
            eventually { events.statesOf(id).last() == HttpTransferState.Cancelled }
            assertEquals(1, events.statesOf(id).count { it == HttpTransferState.Cancelled })
            assertTrue(leftovers().toString(), leftovers().isEmpty())
            engine.cancelTransfer(id)
        }
        Thread.sleep(100)
        assertTrue(events.states.groupBy { it.transferId }.values.all { it.last().state == HttpTransferState.Cancelled })
    }

    @Test
    fun closingTheSessionCancelsEverythingItStarted() {
        val session = fixture.session()
        val running = download("/slow", session)
        val paused = download("/slow", session) { copy(destPath = dest.path + ".2") }
        engine.pauseTransfer(paused)
        val survivor = download("/slow") { copy(destPath = dest.path + ".3") }
        engine.closeSession(session)
        events.awaitState(running, HttpTransferState.Cancelled)
        events.awaitState(paused, HttpTransferState.Cancelled)
        events.awaitState(survivor, HttpTransferState.Completed)
        assertEquals(listOf("file.bin.3"), leftovers())
        assertStatus(ModStatus.NOT_FOUND) { engine.listTransfers(session) }
        assertStatus(ModStatus.INVALID_ARG) { engine.closeSession(0) }
    }

    @Test
    fun eventsMayCallBackIntoTheEngine() {
        events.onEvent = { event ->
            if (event is TransferStateEvent && event.state == HttpTransferState.Running) {
                engine.pauseTransfer(event.transferId)
                engine.cancelTransfer(event.transferId)
            }
        }
        events.awaitState(download("/slow"), HttpTransferState.Cancelled)
        assertTrue(leftovers().isEmpty())
    }

    @Test
    fun limitsTheTotalTime() {
        fails(download("/slow") { copy(timeoutMs = 200) }, "timed out")
        assertEquals(0xFFFF_FFFFL, (-1).unsigned)
    }

    @Test
    fun aRedirectToAnotherOriginDropsTheRange() {
        val (_, token) = pausedAfter(50_000)
        val other = MockWebServer()
        fixture.closeLater(AutoCloseable { other.shutdown() })
        other.enqueue(MockResponse().setBody(Buffer().write(content)))
        fixture.route = { MockResponse().setResponseCode(302).setHeader("Location", other.url("/cdn")) }
        completes(resume(token) { copy(headers = listOf(HttpHeader("Authorization", "secret"))) })
        val request = other.takeRequest()
        assertNull(request.getHeader("Range"))
        assertNull(request.getHeader("Authorization"))
    }

    @Test
    fun resumesToAnotherDestinationDirectory() {
        val (_, token) = pausedAfter(50_000)
        val elsewhere = File(directory, "new/place.bin")
        val id = resume(token) { copy(destPath = elsewhere.path) }
        events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(content, elsewhere.readBytes())
        assertEquals(listOf("new"), leftovers())
        assertEquals(listOf("place.bin"), elsewhere.parentFile!!.list()!!.toList())
    }

    private fun upload(path: String = "/", edit: UploadRequest.() -> UploadRequest = { this }): String {
        val file = fixture.file("upload", content)
        return engine.startUpload(
            0,
            UploadRequest(url = fixture.url(path), method = HttpMethod.Put, body = HttpBodySource.File(file.path, 0, null), mode = HttpTransferMode.Foreground).edit(),
        )
    }

    @Test
    fun uploadsFromDisk() {
        fixture.route = { MockResponse().setResponseCode(201) }
        val id = upload()
        assertEquals(201, events.awaitState(id, HttpTransferState.Completed).statusCode!!.toInt())
        assertArrayEquals(content, fixture.requests.single().body.readByteArray())
        assertEquals(content.size.toLong(), engine.listTransfers(0).single().bytesTransferred)
        assertEquals(content.size.toLong(), events.progress.last().progress.totalBytes)
        for (code in listOf(302, 500)) {
            fixture.route = { MockResponse().setResponseCode(code).setHeader("Location", "/") }
            assertEquals("HTTP $code", events.awaitState(upload(), HttpTransferState.Failed).errorMessage)
        }
        assertStatus(ModStatus.INVALID_ARG) { upload { copy(body = HttpBodySource.Stream) } }
        assertStatus(ModStatus.IO_ERROR) { upload { copy(body = HttpBodySource.File("/none", 0, null)) } }
    }

    @Test
    fun uploadsCannotBePausedButCancelled() {
        fixture.route = { MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE) }
        val id = upload()
        assertStatus(ModStatus.UNSUPPORTED) { engine.pauseTransfer(id) }
        assertTrue(HttpTransferState.Paused !in events.statesOf(id))
        engine.cancelTransfer(id)
        events.awaitState(id, HttpTransferState.Cancelled)
    }
}
