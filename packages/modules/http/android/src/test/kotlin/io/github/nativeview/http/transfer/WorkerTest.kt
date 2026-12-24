package io.github.nativeview.http.transfer

import android.app.NotificationManager
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.work.ForegroundInfo
import androidx.work.ForegroundUpdater
import androidx.work.ListenableWorker.Result
import androidx.work.testing.TestListenableWorkerBuilder
import androidx.work.workDataOf
import com.google.common.util.concurrent.ListenableFuture
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.Stopped
import io.github.nativeview.http.eventually
import io.github.nativeview.http.network
import io.github.nativeview.hybrid.HttpTransferState
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.Shadows.shadowOf
import java.util.UUID
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

class WorkerTest : BackgroundHarness() {
    private val promotions = AtomicInteger()
    private val notices get() = shadowOf(fixture.context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)

    /** The worker `WorkManager` would create, with [promote] in place of its foreground service. */
    private fun worker(id: String, promote: (CallbackToFutureAdapter.Completer<Void>) -> Unit = { it.set(null) }): TransferWorker {
        val updater = object : ForegroundUpdater {
            override fun setForegroundAsync(context: Context, id: UUID, foregroundInfo: ForegroundInfo): ListenableFuture<Void> {
                promotions.incrementAndGet()
                return CallbackToFutureAdapter.getFuture { completer -> promote(completer) }
            }
        }
        return TestListenableWorkerBuilder<TransferWorker>(fixture.context)
            .setInputData(workDataOf(Background.KEY to transfer(id).spec.key))
            .setForegroundUpdater(updater).build()
    }

    private val titled = options { copy(notificationTitle = "Map of Berlin") }

    @Test
    fun withoutForegroundPermissionItNeitherAsksAgainNorNotifies() {
        for (refusal in listOf(IllegalStateException("in the background"), SecurityException("no such type"))) {
            val id = download("/crawl", titled)
            promotions.set(0)
            assertEquals(Result.success(), runBlocking { worker(id) { it.setException(refusal) }.doWork() })
            assertEquals(HttpTransferState.Completed, infoOf(id).state)
            assertEquals(1, promotions.get())
            assertEquals(0, notices.size())
        }
    }

    @Test
    fun updatesTheNotificationWithoutStartingTheServiceAgain() {
        val id = download("/crawl", titled)
        assertEquals(Result.success(), runBlocking { worker(id).doWork() })
        assertEquals(1, promotions.get())
        val shown = notices.allNotifications.single()
        assertEquals("Map of Berlin", shown.extras.getString("android.title"))
        assertTrue(shown.extras.getInt("android.progress") in 1..100)
    }

    @Test
    fun aStoppedWorkerLeavesNoNotification() {
        val info = transfer(download()).info
        val notice = Notice(fixture.context, "Map", "key")
        val asked = AtomicInteger()
        notice.update(info) { asked.getAndIncrement() > 0 }
        assertEquals(0, notices.size())
        Notice(fixture.context, "Map", "key").update(info) { true }
        assertEquals(0, notices.size())
        // The key whose hash is zero.
        assertNotEquals(0, Notice(fixture.context, "Map", "").foreground(info).notificationId)
    }

    @Test
    fun aWorkerStoppedWhileItAsksForTheForegroundDoesNotRun() = runBlocking {
        val id = download(mode = titled)
        val attempt = launch(start = CoroutineStart.UNDISPATCHED) { worker(id) { }.doWork() }
        attempt.cancel()
        attempt.join()
        Thread.sleep(300)
        assertTrue(fixture.requests.isEmpty())
        assertEquals(HttpTransferState.Queued, infoOf(id).state)
    }

    @Test
    fun aStopThatComesBeforeTheRunHolds() {
        val id = download()
        val signal = StopSignal().apply { raise(StopCause.Suspended) }
        assertTrue(engine.transfers.run(transfer(id), signal))
        assertTrue(fixture.requests.isEmpty())
        assertEquals(HttpTransferState.Queued, infoOf(id).state)
        assertEquals(false, engine.transfers.run(transfer(id)))
        assertArrayEquals(content, dest.readBytes())
    }

    @Test
    fun theNextAttemptWaitsForTheLastToEnd() {
        val id = download()
        val transfer = transfer(id)
        val first = StopSignal()
        assertTrue(transfer.begin(first, null))
        var again: Boolean? = null
        val second = thread { again = engine.transfers.run(transfer) }
        first.raise(StopCause.Suspended)
        Thread.sleep(200)
        assertTrue(second.isAlive && fixture.requests.isEmpty())
        assertTrue(transfer.conclude(first, Stopped(StopCause.Suspended), null))
        second.join()
        assertEquals("a retry would have been delayed", false, again)
        assertEquals(HttpTransferState.Completed, infoOf(id).state)

        dest.delete()
        val other = transfer(download())
        assertTrue(other.begin(StopSignal(), null))
        val waiting = StopSignal()
        val third = thread { again = engine.transfers.run(other, waiting) }
        Thread.sleep(100)
        waiting.raise(StopCause.Suspended)
        third.join()
        assertEquals(true, again)
    }

    /** Android 15 blocks apps in the background this way until the system starts their job. */
    @Test
    @Suppress("DEPRECATION")
    fun aHiddenNetworkIsNoFailure() {
        val connectivity = fixture.context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
        val visible = connectivity.activeNetworkInfo
        val id = download()
        shadowOf(connectivity).setActiveNetworkInfo(null)
        repeat(8) { assertTrue(engine.transfers.run(transfer(id))) }
        assertTrue(fixture.requests.isEmpty())
        assertEquals(HttpTransferState.WaitingForConnectivity, infoOf(id).state)
        shadowOf(connectivity).setActiveNetworkInfo(visible)
        assertEquals(false, engine.transfers.run(transfer(id)))
        assertEquals(HttpTransferState.Completed, infoOf(id).state)
    }

    @Test
    fun waitingForAPermittedNetworkIsNoFailure() {
        val restricted = config.constraints.copy(allowsConstrained = false, allowsExpensive = false)
        val id = download { copy(constraints = restricted) }
        fixture.context.network(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        repeat(8) {
            assertTrue(engine.transfers.run(transfer(id)))
            assertEquals(HttpTransferState.WaitingForConnectivity, infoOf(id).state)
        }
        assertTrue(fixture.requests.isEmpty())
        fixture.context.network(NetworkCapabilities.NET_CAPABILITY_INTERNET, NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        assertEquals(false, engine.transfers.run(transfer(id)))
        eventually { infoOf(id).state == HttpTransferState.Completed }
    }
}
