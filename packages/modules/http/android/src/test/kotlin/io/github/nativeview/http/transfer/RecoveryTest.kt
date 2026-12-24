package io.github.nativeview.http.transfer

import io.github.nativeview.http.Session
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.Stopped
import io.github.nativeview.http.eventually
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpConflictPolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.UploadRequest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.security.MessageDigest

/** What the next process makes of the files a dead one left. */
class RecoveryTest : BackgroundHarness() {
    private fun leftovers() = dest.parentFile!!.list()!!.toList()

    /** Runs a download up to the point where all of [content] is in its partial file. */
    private fun arrived(conflict: HttpConflictPolicy, sha256: ByteArray? = null): Transfer {
        val transfer = transfer(download { copy(conflictPolicy = conflict, expectedSha256 = sha256) })
        assertTrue(transfer.begin(StopSignal(), null))
        transfer.temp!!.writeBytes(content)
        transfer.describe("\"v\"", 200, 0, content.size.toLong())
        transfer.moved(content.size.toLong(), content.size.toLong())
        transfer.checkpoint()
        return transfer
    }

    private fun completes(id: String) {
        assertEquals(HttpTransferState.Completed, infoOf(id).state)
        assertArrayEquals(content, dest.readBytes())
        assertEquals(listOf(dest.name), leftovers())
        assertTrue(fixture.requests.isEmpty())
        // Later processes agree, and the work that is still scheduled finds nothing to do.
        restart()
        assertEquals(HttpTransferState.Completed, infoOf(id).state)
        if (scheduled().any { !it.state.isFinished }) admit()
        eventually { scheduled().all { it.state.isFinished } }
        assertTrue(fixture.requests.isEmpty())
    }

    @Test
    fun aProcessThatDiesBeforeTheMoveCompletesOnRestart() {
        for (conflict in listOf(HttpConflictPolicy.FailIfExists, HttpConflictPolicy.Overwrite)) {
            if (conflict == HttpConflictPolicy.Overwrite) dest.writeText("old")
            val transfer = arrived(conflict)
            transfer.received()
            restart()
            completes(transfer.id)
            engine.ackBackgroundSession("sync")
            dest.delete()
        }
    }

    @Test
    fun aProcessThatDiesAfterClaimingTheNameCompletesOnRestart() {
        val transfer = arrived(HttpConflictPolicy.FailIfExists)
        transfer.received()
        assertTrue(dest.createNewFile())
        restart()
        completes(transfer.id)
    }

    @Test
    fun aProcessThatDiesAfterTheMoveCompletesOnRestart() {
        for (conflict in listOf(HttpConflictPolicy.FailIfExists, HttpConflictPolicy.Overwrite)) {
            if (conflict == HttpConflictPolicy.Overwrite) dest.writeText("old")
            val transfer = arrived(conflict)
            transfer.received()
            transfer.spec.delivery!!.move()
            restart()
            completes(transfer.id)
            engine.ackBackgroundSession("sync")
            dest.delete()
        }
    }

    @Test
    fun aMoveToAnotherDirectoryCompletesOnRestart() {
        val elsewhere = fixture.file("elsewhere").apply { mkdirs() }
        for (step in 0..2) {
            val token = ResumeToken(fixture.url(), "\"v\"", content.size.toLong(), File(elsewhere, "partial").path, dest.path, content.size.toLong())
            File(token.tempPath).writeBytes(content)
            val transfer = transfer(engine.resumeTransfer(session, ResumeTransferRequest(resumeToken = token.encode(), conflictPolicy = HttpConflictPolicy.FailIfExists, mode = options())))
            val delivery = transfer.spec.delivery!!
            assertTrue(transfer.begin(StopSignal(), null))
            delivery.stage(StopSignal())
            assertTrue("the partial file stays until the move", File(token.tempPath).exists())
            transfer.received()
            if (step == 1) dest.createNewFile()
            // Death between the rename and the removal of the partial file.
            if (step == 2) File("${dest.path}.nvpart.${transfer.spec.key}").renameTo(dest)
            restart()
            completes(transfer.id)
            assertTrue(elsewhere.list()!!.isEmpty())
            engine.ackBackgroundSession("sync")
            dest.delete()
        }
    }

    @Test
    fun aFileThatAppearedMeanwhileIsNotReplaced() {
        val transfer = arrived(HttpConflictPolicy.FailIfExists)
        transfer.received()
        dest.writeText("precious")
        restart()
        val info = infoOf(transfer.id)
        assertEquals(HttpTransferState.Failed, info.state)
        assertTrue(info.errorMessage!!.contains("exists"))
        assertEquals("precious", dest.readText())
        assertEquals(listOf(dest.name), leftovers())
    }

    @Test
    fun aLostFileIsDownloadedAgain() {
        val transfer = arrived(HttpConflictPolicy.Overwrite)
        transfer.received()
        transfer.temp!!.delete()
        dest.writeText("something else")
        restart()
        assertEquals(HttpTransferState.Queued, infoOf(transfer.id).state)
        admit()
        events.awaitState(transfer.id, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
    }

    @Test
    fun aCompletePartialFileIsNotRequestedAgain() {
        val sha256 = MessageDigest.getInstance("SHA-256").digest(content)
        for ((digest, state) in listOf(null to HttpTransferState.Completed, sha256 to HttpTransferState.Completed, ByteArray(32) to HttpTransferState.Failed)) {
            val transfer = arrived(HttpConflictPolicy.FailIfExists, digest)
            restart()
            admit()
            events.awaitState(transfer.id, state)
            assertEquals(state == HttpTransferState.Completed, dest.exists())
            assertTrue(leftovers().none { "nvpart" in it })
            dest.delete()
        }
        assertTrue(fixture.requests.isEmpty())
    }

    @Test
    fun aStopBeforeTheMoveKeepsThePartialFile() {
        val partial = fixture.file("elsewhere.partial", content)
        val token = ResumeToken(fixture.url(), "\"v\"", content.size.toLong(), partial.path, dest.path, content.size.toLong())
        val transfer = transfer(engine.resumeTransfer(session, ResumeTransferRequest(resumeToken = token.encode(), mode = options())))
        val signal = StopSignal()
        assertTrue(transfer.begin(signal, null))
        transfer.spec.delivery!!.stage(signal)
        signal.raise(StopCause.Paused)
        val stopped = assertThrows(Stopped::class.java) {
            Download(transfer, transfer.spec.payload as Payload.Download, signal).finish()
        }
        transfer.conclude(signal, stopped, null)
        assertArrayEquals(content, partial.readBytes())
        assertTrue(leftovers().isEmpty())
        val again = engine.resumeTransfer(session, ResumeTransferRequest(resumeToken = engine.pauseTransfer(transfer.id)!!, mode = options()))
        admit()
        events.awaitState(again, HttpTransferState.Completed)
        assertArrayEquals(content, dest.readBytes())
        assertFalse(partial.exists())
    }

    private fun stored() = journal.listFiles()!!.joinToString { it.readBytes().toString(Charsets.ISO_8859_1) }

    @Test
    fun credentialsLeaveTheJournalOnceATransferHasSettled() {
        engine.closeSession(session)
        val secretive = config.copy(
            defaultHeaders = listOf(HttpHeader("X-Key", "hush-default")),
            proxy = HttpProxyConfig.Manual("http://proxy.test", "me", "hush-proxy", emptyList()),
        )
        val headers = listOf(HttpHeader("Authorization", "hush-header"))
        session = engine.createSession(secretive)
        fun start() = download { copy(headers = headers) }

        val finished = start()
        for (secret in listOf("hush-default", "hush-proxy", "hush-header")) assertTrue(secret, secret in stored())
        admit()
        events.awaitState(finished, HttpTransferState.Completed)
        assertFalse("hush" in stored())

        dest.delete()
        engine.cancelTransfer(start())
        assertFalse("hush" in stored())
        engine.pauseTransfer(start())
        assertFalse("hush" in stored())
        fixture.route = { okhttp3.mockwebserver.MockResponse().setResponseCode(403) }
        val failed = start()
        admit()
        events.awaitState(failed, HttpTransferState.Failed)
        assertFalse("hush" in stored())

        val body = HttpBodySource.Bytes("hush-body".toByteArray())
        val upload = engine.startUpload(session, UploadRequest(url = fixture.url(), method = HttpMethod.Put, headers = headers, body = body, mode = options()))
        assertTrue("hush-body" in stored())
        engine.cancelTransfer(upload)
        assertFalse("hush" in stored())

        val before = engine.listTransfers(session).map { it.copy(sessionId = 0) }.sortedBy { it.transferId }
        restart()
        assertEquals(before, engine.listTransfers(session).map { it.copy(sessionId = 0) }.sortedBy { it.transferId })
        engine.ackBackgroundSession("sync")
        assertTrue(engine.listTransfers(session).none { it.state in Transfer.finished })
    }

    @Test
    fun credentialsLeaveTheJournalWhenTheProcessDiedBeforeRemovingThem() {
        val request = DownloadRequest(url = fixture.url(), destPath = dest.path, headers = listOf(HttpHeader("A", "hush")), mode = options())
        val id = download { request }
        val file = File(journal, "${keys().single()}.request")
        val original = file.readBytes()
        engine.cancelTransfer(id)
        file.writeBytes(original)
        restart()
        assertEquals(HttpTransferState.Cancelled, infoOf(id).state)
        assertFalse("hush" in stored())
        assertEquals("sync", engine.transfers.byKey(keys().single())!!.spec.session.backgroundSessionId)
        assertEquals(Session.standardConfig.userAgent, transfer(id).spec.settled().session.userAgent)
    }
}
