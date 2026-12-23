package io.github.nativeview.http.transfer

import android.net.NetworkCapabilities
import android.util.Log
import androidx.work.NetworkType
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.testing.SynchronousExecutor
import androidx.work.testing.TestDriver
import androidx.work.testing.WorkManagerTestInitHelper
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.Fixture
import io.github.nativeview.http.PlatformEngine
import io.github.nativeview.http.RawServer
import io.github.nativeview.http.RawServer.Companion.send
import io.github.nativeview.http.Recorder
import io.github.nativeview.http.Session
import io.github.nativeview.http.assertStatus
import io.github.nativeview.http.eventually
import io.github.nativeview.http.payload
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpClientIdentity
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.UploadRequest
import okhttp3.mockwebserver.MockResponse
import okio.Buffer
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.UUID
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class BackgroundTest {
    @get:Rule
    internal val fixture = Fixture()
    private val content = payload(400_000)
    private val dest get() = fixture.file("background.bin")
    private lateinit var driver: TestDriver
    private lateinit var work: WorkManager
    private lateinit var engine: PlatformEngine
    private lateinit var events: Recorder

    @Before
    fun startWorkManager() {
        val configuration = androidx.work.Configuration.Builder()
            .setMinimumLoggingLevel(Log.ERROR).setExecutor(SynchronousExecutor()).build()
        WorkManagerTestInitHelper.initializeTestWorkManager(fixture.context, configuration)
        driver = checkNotNull(WorkManagerTestInitHelper.getTestDriver(fixture.context))
        work = WorkManager.getInstance(fixture.context)
        engine = fixture.engine
        events = fixture.events
        PlatformEngine.replace(engine)
        fixture.route = { r ->
            val offset = r.getHeader("Range")?.removePrefix("bytes=")?.removeSuffix("-")?.toInt() ?: 0
            MockResponse().setHeader("ETag", "\"v\"").setBody(Buffer().write(content, offset, content.size - offset)).apply {
                if (offset > 0) setResponseCode(206).setHeader("Content-Range", "bytes $offset-${content.size - 1}/${content.size}")
                if ("slow" in r.path!!) throttleBody(20_000, 20, TimeUnit.MILLISECONDS)
            }
        }
    }

    @After
    fun forgetEngine() = PlatformEngine.replace(null)

    /** A new process: nothing survives but files and scheduled work. */
    private fun restart() {
        engine = PlatformEngine(fixture.context)
        PlatformEngine.replace(engine)
        events = fixture.closeLater(Recorder(engine))
    }

    private fun options(edit: BackgroundTransferOptions.() -> BackgroundTransferOptions = { this }) =
        HttpTransferMode.Background(BackgroundTransferOptions().edit())

    private fun download(session: Long = 0, path: String = "/", mode: HttpTransferMode = options()) =
        engine.startDownload(session, DownloadRequest(url = fixture.url(path), destPath = dest.path, mode = mode))

    private fun scheduled() = work.getWorkInfosByTag(Background.TAG).get()

    private fun admit(id: UUID = scheduled().single { !it.state.isFinished }.id) = driver.setAllConstraintsMet(id)

    @Test
    fun waitsForItsConstraintsThenCompletes() {
        val id = download(mode = options { copy(requiresUnmetered = true, requiresCharging = true, discretionary = true) })
        val info = scheduled().single()
        assertEquals(NetworkType.UNMETERED, info.constraints.requiredNetworkType)
        assertTrue(info.constraints.requiresCharging() && info.constraints.requiresBatteryNotLow())
        assertEquals(WorkInfo.State.ENQUEUED, info.state)
        assertTrue(fixture.requests.isEmpty())
        assertEquals(HttpTransferState.Queued, engine.listTransfers(0).single().state)
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        eventually { scheduled().single().state == WorkInfo.State.SUCCEEDED }
    }

    @Test
    fun mapsNetworkAndTimeConstraints() {
        val base = Session.standardConfig
        fun spec(edit: BackgroundTransferOptions.() -> BackgroundTransferOptions = { this }, cellular: Boolean = true, expensive: Boolean = true) =
            TransferSpec(
                "key",
                Payload.Download(DownloadRequest(mode = options(edit)), File("x")),
                base.copy(constraints = base.constraints.copy(allowsCellular = cellular, allowsExpensive = expensive), backgroundSessionId = "sync"),
            )
        fun constraints(spec: TransferSpec) = Background.request(spec).workSpec.constraints
        assertEquals(NetworkType.CONNECTED, constraints(spec()).requiredNetworkType)
        assertEquals(NetworkType.UNMETERED, constraints(spec(expensive = false)).requiredNetworkType)
        val network = checkNotNull(constraints(spec(cellular = false)).requiredNetworkRequest)
        assertTrue(network.hasTransport(NetworkCapabilities.TRANSPORT_WIFI))
        assertFalse(network.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR))
        val later = System.currentTimeMillis() + 60_000
        val delayed = Background.request(spec({ copy(earliestBeginUnixMs = later) }))
        assertTrue(delayed.workSpec.initialDelay in 55_000..60_000)
        assertEquals(0, Background.request(spec({ copy(earliestBeginUnixMs = 1) })).workSpec.initialDelay)
        assertTrue("nativeview-http:sync" in delayed.tags)
    }

    @Test
    fun aRestartedProcessFinishesTheTransfer() {
        val config = Session.standardConfig.copy(backgroundSessionId = "sync", userAgent = "Kept/1")
        val id = download(engine.createSession(config))
        restart()
        assertTrue("unclaimed transfers belong to no session", engine.listTransfers(0).isEmpty())
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertEquals("Kept/1", fixture.requests.single().getHeader("User-Agent"))
        assertArrayEquals(content, dest.readBytes())

        restart()
        val session = engine.createSession(config)
        assertStatus(ModStatus.INVALID_ARG) { engine.createSession(config) }
        val info = engine.listTransfers(session).single()
        assertEquals(id to HttpTransferState.Completed, info.transferId to info.state)
        assertEquals(session, info.sessionId)
        engine.ackBackgroundSession("other")
        assertEquals(1, engine.listTransfers(session).size)
        engine.ackBackgroundSession("sync")
        assertTrue(engine.listTransfers(session).isEmpty())
        restart()
        assertTrue(engine.listTransfers(engine.createSession(config)).isEmpty())
        assertStatus(ModStatus.INVALID_ARG) { engine.ackBackgroundSession(" ") }
    }

    @Test
    fun aRestartedProcessContinuesWhereTheOldOneStopped() {
        val id = download(path = "/slow")
        val transfer = engine.transfers.byKey(keys().single())!!
        val run = kotlin.concurrent.thread { engine.transfers.run(transfer) }
        eventually { transfer.info.bytesTransferred > 100_000 }
        transfer.suspendRun()
        run.join()
        assertEquals(HttpTransferState.WaitingForConnectivity, engine.listTransfers(0).single().state)
        restart()
        assertEquals(HttpTransferState.Queued, engine.listTransfers(0).single().state)
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        assertTrue(fixture.requests.last().getHeader("Range")!!.removePrefix("bytes=").removeSuffix("-").toInt() > 100_000)
        assertEquals("\"v\"", fixture.requests.last().getHeader("If-Range"))
    }

    @Test
    fun pausesCancelsAndResumesWhileScheduled() {
        val id = download()
        val token = checkNotNull(engine.pauseTransfer(id))
        assertEquals(WorkInfo.State.CANCELLED, scheduled().single().state)
        restart()
        assertEquals(HttpTransferState.Paused, engine.listTransfers(0).single().state)
        assertStatus(ModStatus.INVALID_ARG) {
            engine.resumeTransfer(0, ResumeTransferRequest(resumeToken = token, expectedSha256 = ByteArray(1), mode = options()))
        }
        val resumed = engine.resumeTransfer(0, ResumeTransferRequest(transferId = id, resumeToken = token, mode = options()))
        admit()
        events.awaitState(resumed, HttpTransferState.Completed)

        val doomed = download()
        engine.cancelTransfer(doomed)
        events.awaitState(doomed, HttpTransferState.Cancelled)
        assertTrue(scheduled().all { it.state.isFinished })
        restart()
        assertEquals(HttpTransferState.Cancelled, engine.listTransfers(0).single { it.transferId == doomed }.state)
    }

    @Test
    fun closingTheSessionCancelsScheduledTransfers() {
        val session = engine.createSession(Session.standardConfig)
        val id = download(session)
        engine.closeSession(session)
        events.awaitState(id, HttpTransferState.Cancelled)
        assertEquals(WorkInfo.State.CANCELLED, scheduled().single().state)
    }

    @Test
    fun retriesLostConnectionsButNotForever() {
        val dead = fixture.closeLater(RawServer { _, _ -> })
        val id = engine.startDownload(0, DownloadRequest(url = dead.url, destPath = dest.path, mode = options()))
        val transfer = engine.transfers.byKey(keys().single())!!
        repeat(5) {
            assertTrue(engine.transfers.run(transfer))
            assertEquals(HttpTransferState.WaitingForConnectivity, engine.listTransfers(0).single().state)
        }
        assertFalse(engine.transfers.run(transfer))
        events.awaitState(id, HttpTransferState.Failed)
    }

    @Test
    fun aRunThatIsStillEndingDoesNotEndTheTransfer() {
        val id = download(path = "/slow")
        val transfer = engine.transfers.byKey(keys().single())!!
        val run = kotlin.concurrent.thread { engine.transfers.run(transfer) }
        eventually { transfer.info.bytesTransferred > 0 }
        assertTrue(engine.transfers.run(transfer))
        engine.cancelTransfer(id)
        run.join()
        assertFalse(engine.transfers.run(transfer))
    }

    @Test
    fun aVerdictIsNotRetried() {
        fixture.route = { MockResponse().setResponseCode(410) }
        val id = download()
        admit()
        assertEquals("HTTP 410", events.awaitState(id, HttpTransferState.Failed).errorMessage)
    }

    @Test
    fun uploadsInTheBackgroundWithoutSendingAPostTwice() {
        val upload = { method: HttpMethod, url: String ->
            engine.startUpload(0, UploadRequest(url = url, method = method, body = HttpBodySource.Bytes("data".toByteArray()), mode = options()))
        }
        val id = upload(HttpMethod.Post, fixture.url())
        restart()
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertEquals("data", fixture.requests.single().body.readUtf8())

        val swallowing = fixture.closeLater(RawServer { socket, _ -> socket.getInputStream().read(ByteArray(4)) })
        val post = upload(HttpMethod.Post, swallowing.url)
        val transfer = engine.transfers.byKey(keys().single { engine.transfers.byKey(it)!!.id == post })!!
        assertTrue(engine.transfers.run(transfer))
        assertFalse(engine.transfers.run(transfer))
        assertTrue(events.awaitState(post, HttpTransferState.Failed).errorMessage!!.contains("may have it"))
        assertEquals(1, swallowing.heads.size)

        val put = upload(HttpMethod.Put, swallowing.url)
        val repeated = engine.transfers.byKey(keys().single { engine.transfers.byKey(it)!!.id == put })!!
        assertTrue(engine.transfers.run(repeated))
        assertTrue(engine.transfers.run(repeated))
        assertEquals(3, swallowing.heads.size)
    }

    private fun keys() = File(fixture.context.noBackupFilesDir, "nativeview-http/transfers").list().orEmpty()
        .filter { it.endsWith(".request") }.map { it.removeSuffix(".request") }

    @Test
    fun refusesWhatAnotherProcessCouldNotDo() {
        val identity = HttpClientIdentity.Pkcs12(ByteArray(1), "x")
        val spec = Session.standardConfig.copy(tls = Session.standardConfig.tls.copy(clientIdentity = identity))
        assertStatus(ModStatus.INVALID_ARG) { engine.createSession(spec) }
        assertStatus(ModStatus.UNSUPPORTED) {
            engine.startUpload(0, UploadRequest(url = fixture.url(), method = HttpMethod.Put, body = HttpBodySource.Bytes(ByteArray(2 shl 20)), mode = options()))
        }
        assertTrue(keys().isEmpty())
        assertTrue(scheduled().isEmpty())
    }

    @Test
    fun ignoresDamagedJournalEntries() {
        val id = download()
        val directory = File(fixture.context.noBackupFilesDir, "nativeview-http/transfers")
        File(directory, "junk.request").writeText("junk")
        File(directory, "junk.progress").writeText("junk")
        restart()
        assertEquals(id, engine.listTransfers(0).single().transferId)
        assertEquals(1, keys().size)
        directory.listFiles()!!.forEach { it.writeBytes(ByteArray(0)) }
        restart()
        assertTrue(engine.listTransfers(0).isEmpty())
        assertNull(directory.listFiles()!!.firstOrNull())
    }

    @Test
    fun showsANotificationWhenTitled() {
        val id = download(path = "/slow", mode = options { copy(notificationTitle = "Map of Berlin") })
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        val channels = androidx.core.app.NotificationManagerCompat.from(fixture.context).notificationChannels
        assertEquals("Transfers", channels.single().name)
    }

    @Test
    fun keepsRequestHeadersInTheJournal() {
        engine.startDownload(0, DownloadRequest(url = fixture.url(), destPath = dest.path, headers = listOf(HttpHeader("X-Key", "k")), mode = options()))
        restart()
        admit()
        eventually { fixture.requests.isNotEmpty() }
        assertEquals("k", fixture.requests.first().getHeader("X-Key"))
    }
}
