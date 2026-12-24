package io.github.nativeview.http

import android.content.Context
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpCacheConfig
import io.github.nativeview.hybrid.HttpCachePolicy
import io.github.nativeview.hybrid.HttpClient
import io.github.nativeview.hybrid.HttpConflictPolicy
import io.github.nativeview.hybrid.HttpCookieConfig
import io.github.nativeview.hybrid.HttpCookieMode
import io.github.nativeview.hybrid.HttpEngine
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpNetworkConstraints
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpTlsConfig
import io.github.nativeview.hybrid.HttpTlsVersion
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.TransferInfo
import io.github.nativeview.hybrid.TransferProgress
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.SocketPolicy
import okio.Buffer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.TimeUnit

// The module guide shows these regions, so they compile and run here.

// #region platform-engine
fun platformClient(context: Context) = HttpClient(PlatformEngine.get(context))
// #endregion platform-engine

// #region quickstart
suspend fun loadProfile(http: HttpClient, url: String): String {
    val response = http.send(
        HttpRequest(
            url = url,
            headers = listOf(HttpHeader("Accept", "application/json")),
            timeoutMs = 5_000,
            followRedirects = true,
        ),
    )
    return response.body.decodeToString()
}
// #endregion quickstart

// #region read-stream
suspend fun readLog(http: HttpClient, url: String, show: (ByteArray) -> Unit) = coroutineScope {
    // Without credits only the response head arrives, so nothing is missed before the collectors run.
    val stream = http.openStream(0, HttpRequest(url = url), initialReadCredits = 0)
    val failure = launch(Dispatchers.Unconfined) {
        val end = http.streamClosed.first { it.streamId == stream }
        if (end.status != 0) throw DirectException(end.status, "the log broke off")
    }
    launch(Dispatchers.Unconfined) {
        http.streamChunk
            .filter { it.streamId == stream }
            .onEach { part ->
                show(part.chunk)
                http.grantReadCredits(stream, part.chunk.size)
            }
            .first { it.eof }
    }
    try {
        http.grantReadCredits(stream, 64 * 1024)
        failure.join()
    } finally {
        http.cancelStream(stream)
    }
}
// #endregion read-stream

// #region push-body
suspend fun sendNotes(http: HttpClient, url: String, notes: List<String>) {
    val request = HttpRequest(method = HttpMethod.Post, url = url, bodySource = HttpBodySource.Stream)
    val stream = http.openStream(0, request, initialReadCredits = 64 * 1024)
    // Suspends until there is room for more, so a slow connection slows the loop down.
    for (note in notes) http.writeStreamChunk(stream, note, eof = false)
    http.writeStreamChunk(stream, "", eof = true)
}
// #endregion push-body

// #region download
class MapDownload(private val http: HttpClient, private val session: Long = 0) {
    fun start(url: String, file: File): String = http.startDownload(
        session,
        DownloadRequest(
            url = url,
            destPath = file.path,
            conflictPolicy = HttpConflictPolicy.FailIfExists,
            mode = HttpTransferMode.Foreground,
        ),
    )

    fun progress(id: String): Flow<TransferProgress> =
        http.transferProgress.map { it.progress }.filter { it.transferId == id }

    /** Returns what [resume] needs; keep it for as long as the pause lasts. */
    suspend fun pause(id: String): ByteArray? = http.pauseTransfer(id)

    fun resume(id: String, token: ByteArray): String = http.resumeTransfer(
        session,
        ResumeTransferRequest(
            transferId = id,
            resumeToken = token,
            conflictPolicy = HttpConflictPolicy.FailIfExists,
            mode = HttpTransferMode.Foreground,
        ),
    )
}
// #endregion download

// #region session
val accountSession = HttpSessionConfig(
    engine = HttpEngine.Platform,
    schemePolicy = HttpSchemePolicy.HttpsOnly,
    tls = HttpTlsConfig(minVersion = HttpTlsVersion.Tls12, maxVersion = HttpTlsVersion.Tls13),
    proxy = HttpProxyConfig.System,
    cache = HttpCacheConfig(policy = HttpCachePolicy.UseProtocol, memoryCapacityBytes = 4L * 1024 * 1024),
    cookies = HttpCookieConfig(mode = HttpCookieMode.Ephemeral),
    constraints = HttpNetworkConstraints(allowsCellular = true, allowsExpensive = true, allowsConstrained = true),
    redirectPolicy = HttpRedirectPolicy.Follow(maxHops = 5),
    defaultHeaders = listOf(HttpHeader("Accept-Language", "en")),
)

fun signOut(http: HttpClient, session: Long) {
    // Cancels what is running and forgets the session's cookies and cache.
    http.closeSession(session)
}
// #endregion session

// #region background-download
class MapDownloads(context: Context) {
    private val http = HttpClient(PlatformEngine.get(context))
    private val session = http.createSession(
        HttpSessionConfig(
            schemePolicy = HttpSchemePolicy.HttpAndHttps,
            tls = HttpTlsConfig(minVersion = HttpTlsVersion.Tls12, maxVersion = HttpTlsVersion.Tls13),
            proxy = HttpProxyConfig.System,
            redirectPolicy = HttpRedirectPolicy.Follow(maxHops = 5),
            constraints = HttpNetworkConstraints(
                allowsCellular = true,
                allowsExpensive = true,
                allowsConstrained = true,
            ),
            // The same id gives the transfers back after the app restarts.
            backgroundSessionId = "maps",
        ),
    )

    fun start(url: String, file: File): String = http.startDownload(
        session,
        DownloadRequest(
            url = url,
            destPath = file.path,
            mode = HttpTransferMode.Background(
                BackgroundTransferOptions(requiresUnmetered = true, notificationTitle = "Offline map"),
            ),
        ),
    )

    /** Call on launch: returns what finished while the app was not running. */
    fun collectFinished(): List<TransferInfo> {
        val finished = http.listTransfers(session).filter { it.state == HttpTransferState.Completed }
        http.ackBackgroundSession("maps")
        return finished
    }
}
// #endregion background-download

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class GuideExampleTest {
    @get:Rule
    internal val fixture = Fixture()

    @Test
    fun theGuideWorks() {
        androidx.work.testing.WorkManagerTestInitHelper.initializeTestWorkManager(fixture.context)
        PlatformEngine.replace(fixture.engine)
        try {
            assertEquals("ok", runBlocking { loadProfile(platformClient(fixture.context), fixture.url()) })
            assertEquals("application/json", fixture.requests.single().getHeader("Accept"))
            val downloads = MapDownloads(fixture.context)
            val id = downloads.start(fixture.url(), fixture.file("map"))
            assertTrue(downloads.collectFinished().isEmpty())
            val work = androidx.work.WorkManager.getInstance(fixture.context).getWorkInfosByTag("nativeview-http:maps").get().single()
            androidx.work.testing.WorkManagerTestInitHelper.getTestDriver(fixture.context)!!.setAllConstraintsMet(work.id)
            fixture.events.awaitState(id, HttpTransferState.Completed)
            assertEquals(listOf(id), downloads.collectFinished().map { it.transferId })
            assertTrue(downloads.collectFinished().isEmpty())
        } finally {
            PlatformEngine.replace(null)
        }
    }

    @Test
    fun streamsGoBothWays() = runBlocking {
        val http = HttpClient(fixture.engine)
        val log = payload(300_000)
        fixture.route = { r ->
            when (r.path) {
                "/log" -> MockResponse().setBody(Buffer().write(log))
                "/cut" -> MockResponse().setBody("half").setSocketPolicy(SocketPolicy.DISCONNECT_DURING_RESPONSE_BODY)
                else -> MockResponse()
            }
        }
        val received = ByteArrayOutputStream()
        readLog(http, fixture.url("/log"), received::write)
        assertArrayEquals(log, received.toByteArray())
        val broken = runCatching { readLog(http, fixture.url("/cut")) {} }
        assertTrue(broken.exceptionOrNull() is DirectException)

        sendNotes(http, fixture.url("/notes"), listOf("one ", "two ", "three"))
        eventually { fixture.requests.any { it.path == "/notes" } }
        assertEquals("one two three", fixture.requests.single { it.path == "/notes" }.body.readUtf8())
    }

    @Test
    fun aDownloadPausesAndResumesInASession() = runBlocking {
        val http = HttpClient(fixture.engine)
        val session = http.createSession(accountSession.copy(schemePolicy = HttpSchemePolicy.HttpAndHttps, proxy = HttpProxyConfig.Direct))
        val map = payload(400_000)
        fixture.route = { r ->
            val start = r.getHeader("Range")?.removePrefix("bytes=")?.substringBefore('-')?.toInt()
            val answer = MockResponse().setHeader("ETag", "\"1\"")
            if (start == null) {
                answer.setBody(Buffer().write(map)).throttleBody(20_000, 50, TimeUnit.MILLISECONDS)
            } else {
                answer.setResponseCode(206)
                    .setHeader("Content-Range", "bytes $start-${map.size - 1}/${map.size}")
                    .setBody(Buffer().write(map, start, map.size - start))
            }
        }
        val download = MapDownload(http, session)
        val file = fixture.file("map-guide").also { it.delete() }
        val firstBytes = CompletableDeferred<String>()
        val watcher = launch(Dispatchers.Unconfined) {
            http.transferProgress.collect { if (it.progress.bytesTransferred > 0) firstBytes.complete(it.progress.transferId) }
        }
        val id = download.start(fixture.url("/map"), file)
        assertEquals(id, withTimeout(10_000) { firstBytes.await() })
        assertEquals(id, withTimeout(10_000) { download.progress(id).first() }.transferId)
        watcher.cancel()
        val token = download.pause(id)!!
        assertFalse(file.exists())
        assertEquals(id, download.resume(id, token))
        fixture.events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(map, file.readBytes())
        assertEquals("en", fixture.requests.first().getHeader("Accept-Language"))
        signOut(http, session)
        assertStatus(ModStatus.NOT_FOUND) { http.listTransfers(session) }
    }
}
