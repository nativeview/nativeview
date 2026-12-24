package io.github.nativeview.http.transfer

import android.net.NetworkCapabilities
import androidx.work.NetworkType
import androidx.work.WorkInfo
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.RawServer
import io.github.nativeview.http.Session
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.assertStatus
import io.github.nativeview.http.eventually
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpClientIdentity
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.UploadRequest
import okhttp3.mockwebserver.MockResponse
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.concurrent.thread

class BackgroundTest : BackgroundHarness() {
    @Test
    fun waitsForItsConstraintsThenCompletes() {
        val id = download(mode = options { copy(requiresUnmetered = true, requiresCharging = true, discretionary = true) })
        val info = scheduled().single()
        assertEquals(NetworkType.UNMETERED, info.constraints.requiredNetworkType)
        assertTrue(info.constraints.requiresCharging() && info.constraints.requiresBatteryNotLow())
        assertEquals(WorkInfo.State.ENQUEUED, info.state)
        assertTrue(fixture.requests.isEmpty())
        assertEquals(HttpTransferState.Queued, engine.listTransfers(session).single().state)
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
        assertFalse("a VPN over Wi-Fi is fine", network.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN))
        val later = System.currentTimeMillis() + 60_000
        val delayed = Background.request(spec({ copy(earliestBeginUnixMs = later) }))
        assertTrue(delayed.workSpec.initialDelay in 55_000..60_000)
        assertEquals(0, Background.request(spec({ copy(earliestBeginUnixMs = 1) })).workSpec.initialDelay)
        assertTrue("nativeview-http:sync" in delayed.tags)
    }

    @Test
    fun aRestartedProcessFinishesTheTransfer() {
        val id = download()
        restart(claim = false)
        assertTrue("unclaimed transfers belong to no session", engine.listTransfers(0).isEmpty())
        admit()
        events.awaitState(id, HttpTransferState.Completed)
        assertEquals("Kept/1", fixture.requests.single().getHeader("User-Agent"))
        assertArrayEquals(content, dest.readBytes())

        restart()
        assertStatus(ModStatus.INVALID_ARG) { engine.createSession(config) }
        val info = engine.listTransfers(session).single()
        assertEquals(id to HttpTransferState.Completed, info.transferId to info.state)
        assertEquals(session, info.sessionId)
        engine.ackBackgroundSession("other")
        assertEquals(1, engine.listTransfers(session).size)
        engine.ackBackgroundSession("sync")
        assertTrue(engine.listTransfers(session).isEmpty())
        restart()
        assertTrue(engine.listTransfers(session).isEmpty())
        assertStatus(ModStatus.INVALID_ARG) { engine.ackBackgroundSession(" ") }
    }

    @Test
    fun aRestartedProcessContinuesWhereTheOldOneStopped() {
        val id = download(path = "/slow")
        val transfer = engine.transfers.byKey(keys().single())!!
        val signal = StopSignal()
        val run = thread { engine.transfers.run(transfer, signal) }
        eventually { transfer.info.bytesTransferred > 100_000 }
        signal.raise(StopCause.Suspended)
        run.join()
        assertEquals(HttpTransferState.WaitingForConnectivity, engine.listTransfers(session).single().state)
        restart()
        assertEquals(HttpTransferState.Queued, engine.listTransfers(session).single().state)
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
        assertEquals(HttpTransferState.Paused, engine.listTransfers(session).single().state)
        assertStatus(ModStatus.INVALID_ARG) {
            engine.resumeTransfer(session, ResumeTransferRequest(resumeToken = token, expectedSha256 = ByteArray(1), mode = options()))
        }
        val resumed = engine.resumeTransfer(session, ResumeTransferRequest(transferId = id, resumeToken = token, mode = options()))
        admit()
        events.awaitState(resumed, HttpTransferState.Completed)

        val doomed = download()
        engine.cancelTransfer(doomed)
        events.awaitState(doomed, HttpTransferState.Cancelled)
        assertTrue(scheduled().all { it.state.isFinished })
        restart()
        assertEquals(HttpTransferState.Cancelled, engine.listTransfers(session).single { it.transferId == doomed }.state)
    }

    @Test
    fun closingTheSessionCancelsScheduledTransfers() {
        val id = download()
        engine.closeSession(session)
        events.awaitState(id, HttpTransferState.Cancelled)
        assertEquals(WorkInfo.State.CANCELLED, scheduled().single().state)
    }

    @Test
    fun retriesLostConnectionsButNotForever() {
        val dead = fixture.closeLater(RawServer { _, _ -> })
        val id = engine.startDownload(session, DownloadRequest(url = dead.url, destPath = dest.path, mode = options()))
        val transfer = engine.transfers.byKey(keys().single())!!
        repeat(5) {
            assertTrue(engine.transfers.run(transfer))
            assertEquals(HttpTransferState.WaitingForConnectivity, engine.listTransfers(session).single().state)
        }
        assertFalse(engine.transfers.run(transfer))
        events.awaitState(id, HttpTransferState.Failed)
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
            engine.startUpload(session, UploadRequest(url = url, method = method, body = HttpBodySource.Bytes("data".toByteArray()), mode = options()))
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

    @Test
    fun refusesWhatAnotherProcessCouldNotDo() {
        val identity = HttpClientIdentity.Pkcs12(ByteArray(1), "x")
        val spec = Session.standardConfig.copy(tls = Session.standardConfig.tls.copy(clientIdentity = identity))
        assertStatus(ModStatus.INVALID_ARG) { engine.createSession(spec) }
        assertStatus(ModStatus.UNSUPPORTED) {
            engine.startUpload(session, UploadRequest(url = fixture.url(), method = HttpMethod.Put, body = HttpBodySource.Bytes(ByteArray(2 shl 20)), mode = options()))
        }
        // Nothing could acknowledge it, or give it back after a restart.
        for (anonymous in listOf(0, fixture.session())) {
            assertStatus(ModStatus.UNSUPPORTED) { engine.startDownload(anonymous, DownloadRequest(url = fixture.url(), destPath = dest.path, mode = options())) }
        }
        assertTrue(keys().isEmpty())
        assertTrue(scheduled().isEmpty())
    }

    @Test
    fun ignoresDamagedJournalEntries() {
        val id = download()
        val directory = journal
        File(directory, "junk.request").writeText("junk")
        File(directory, "junk.progress").writeText("junk")
        // A process that died while it wrote or deleted an entry leaves these.
        File(directory, "half.request.new").writeText("secret")
        File(directory, "gone.progress").writeText("junk")
        restart()
        assertEquals(id, engine.listTransfers(session).single().transferId)
        assertEquals(2, directory.list()!!.size)
        directory.listFiles()!!.forEach { it.writeBytes(ByteArray(0)) }
        restart()
        assertTrue(engine.listTransfers(session).isEmpty())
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
        engine.startDownload(session, DownloadRequest(url = fixture.url(), destPath = dest.path, headers = listOf(HttpHeader("X-Key", "k")), mode = options()))
        restart()
        admit()
        eventually { fixture.requests.isNotEmpty() }
        assertEquals("k", fixture.requests.first().getHeader("X-Key"))
    }
}
