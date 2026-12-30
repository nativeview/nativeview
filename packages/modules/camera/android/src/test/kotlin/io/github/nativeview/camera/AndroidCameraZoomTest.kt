package io.github.nativeview.camera

import android.os.Build
import io.github.nativeview.camera.CameraFixtures.FakePipeline
import io.github.nativeview.camera.CameraFixtures.assertNoPendingRamp
import io.github.nativeview.camera.CameraFixtures.createHost
import io.github.nativeview.camera.CameraFixtures.withRampInFlight
import io.github.nativeview.camera.CameraFixtures.withZoomSession
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraErrorCode
import io.github.nativeview.hybrid.CameraSessionConfig
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraZoomTest {
    @Test
    fun setZoomWinsOverAnInFlightRampTick() = withRampInFlight(
        interrupt = { host, sid -> host.setZoom(1L, sid, 2.5f) },
    ) { host, sid, pipe ->
        assertEquals(2.5f, host.currentZoomOf(sid))
        assertEquals(2.5f, pipe.zoomHistory.last(), 0f)
    }

    @Test
    fun cancelZoomRampFromCallerStopsAtTheDeliveredZoom() = withRampInFlight(
        interrupt = { host, sid -> host.cancelZoomRamp(1L, sid) },
    ) { host, sid, pipe ->
        val paused = pipe.zoomHistory.last()
        assertTrue(paused > 1f && paused < 8f)
        assertEquals(paused, host.currentZoomOf(sid))
    }

    @Test
    fun stoppingOrClosingWaitsForInFlightRampDelivery() {
        withRampInFlight({ host, sid -> host.setActive(1L, sid, false) }) { host, sid, pipe ->
            assertEquals(pipe.zoomHistory.last(), host.currentZoomOf(sid))
        }
        val closeActions = listOf<(AndroidCameraHost, Int) -> Unit>(
            { host, sid -> host.closeSession(1L, sid) },
            { host, _ -> host.onSurfaceTeardown(1L) },
            { host, _ -> host.close() },
        )
        for (close in closeActions) withRampInFlight(close) { host, sid, pipe ->
            assertTrue(pipe.released)
            assertNull(host.currentZoomOf(sid))
        }
    }

    @Test
    fun exponentialZoomRampAndCancel() = withZoomSession { host, sid, pipe, scheduler ->
        val reached = CountDownLatch(1)
        pipe.onZoom = { if (it >= 4f - 1e-4f) reached.countDown() }

        // At two doublings per second even the largest allowed tick (0.5 s)
        // cannot reach 4x from 1x. Observe delivery to the pipeline itself.
        host.rampZoom(1L, sid, 4f, 2f)
        assertTrue("zoom never reached the pipeline", reached.await(10, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        val steps = pipe.zoomHistory.toList()
        assertTrue(steps.first() > 1f && steps.first() < 4f)
        assertTrue(steps.zipWithNext().all { (a, b) -> a < b })
        assertEquals(4f, steps.last(), 1e-4f)
        assertEquals(steps.last(), host.currentZoomOf(sid))

        // Cancel on the first reverse step, before a second tick can run.
        val cancelled = CountDownLatch(1)
        pipe.onZoom = {
            host.cancelZoomRamp(1L, sid)
            cancelled.countDown()
        }
        host.rampZoom(1L, sid, 1f, 0.5f)
        assertTrue("reverse zoom never started", cancelled.await(10, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(steps.size + 1, pipe.zoomHistory.size)
        val paused = pipe.zoomHistory.last()
        assertTrue(paused > 1f && paused < steps.last())
        assertEquals(paused, host.currentZoomOf(sid))
    }

    @Test
    fun failedDirectWritePreservesDeliveredZoomAndAllowsRampToSameTarget() = withZoomSession { host, sid, pipe, scheduler ->
        val failure = IllegalStateException("camera refused zoom")
        pipe.beforeZoom = { throw failure }
        assertSame(failure, assertThrows(IllegalStateException::class.java) { host.setZoom(1L, sid, 3f) })
        assertTrue(pipe.zoomHistory.isEmpty())
        assertEquals(1f, host.currentZoomOf(sid))

        pipe.beforeZoom = {}
        val reached = CountDownLatch(1)
        pipe.onZoom = { if (it == 3f) reached.countDown() }
        host.rampZoom(1L, sid, 3f, 8f)
        assertTrue("ramp to previously rejected zoom did not run", reached.await(5, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(3f, host.currentZoomOf(sid))
        assertEquals(3f, pipe.zoomHistory.last())
    }

    @Test
    fun transientRampFailureRetriesFromDeliveredZoom() = withZoomSession { host, sid, pipe, scheduler ->
        val reached = CountDownLatch(1)
        var beforeRetry: Float? = null
        pipe.beforeZoom = {
            pipe.beforeZoom = {
                beforeRetry = host.currentZoomOf(sid)
                pipe.beforeZoom = {}
            }
            throw IllegalStateException("transient control failure")
        }
        pipe.onZoom = { if (it == 3f) reached.countDown() }
        host.rampZoom(1L, sid, 3f, 8f)
        assertTrue("scheduled ramp died after one rejected tick", reached.await(5, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(1f, beforeRetry)
        assertEquals(3f, host.currentZoomOf(sid))
        assertEquals(3f, pipe.zoomHistory.last())
    }

    @Test
    fun rejectedFinalTickIsRetriedBeforeRampStops() = withZoomSession { host, sid, pipe, scheduler ->
        // The smallest time step still covers this distance at the maximum rate.
        val target = 1.0002f
        val reached = CountDownLatch(1)
        pipe.beforeZoom = {
            pipe.beforeZoom = {}
            throw IllegalStateException("rejected last step")
        }
        pipe.onZoom = { if (it == target) reached.countDown() }
        host.rampZoom(1L, sid, target, CameraPolicySupport.maxZoomRampRate)
        assertTrue("last step was never retried", reached.await(5, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(listOf(target), pipe.zoomHistory.toList())
        assertEquals(target, host.currentZoomOf(sid))
    }

    @Test
    fun configureSessionCommitsClampedZoomAfterInFlightDelivery() = withRampInFlight(
        interrupt = { host, sid ->
            host.configureSession(1L, 2L, sid, CameraSessionConfig(deviceId = "1", zoom = 8f, active = true)) {
                assertEquals(WireCodec.ModStatus.OK.code, it)
            }
        },
    ) { host, sid, pipe ->
        assertEquals("1", host.deviceOf(sid)?.id)
        assertEquals(3f, host.currentZoomOf(sid))
        assertEquals(3f, pipe.zoomHistory.last())
    }

    @Test
    fun reentrantZoomTakesPrecedenceOverReturningTick() = withZoomSession { host, sid, pipe, scheduler ->
        val changed = CountDownLatch(1)
        pipe.onZoom = {
            pipe.onZoom = {}
            host.setZoom(1L, sid, 2f)
            changed.countDown()
        }
        host.rampZoom(1L, sid, 5f, 1f)
        assertTrue(changed.await(5, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(2f, host.currentZoomOf(sid))
        assertEquals(2f, pipe.zoomHistory.last())
    }

    @Test
    fun permanentRampFailureStopsAfterFourAttemptsAndReportsOnce() = withZoomSession { host, sid, pipe, scheduler ->
        val attempts = AtomicInteger()
        val finished = CountDownLatch(1)
        val errors = mutableListOf<Triple<Long, Int, Int>>()
        host.events.observer = object : CameraEventObserver {
            override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {
                errors.add(Triple(targetToken, sessionId, code))
                finished.countDown()
            }
        }
        pipe.beforeZoom = {
            if (attempts.incrementAndGet() > 4) finished.countDown()
            error("permanent failure")
        }
        host.rampZoom(1L, sid, 3f, 2f)
        assertTrue(finished.await(5, TimeUnit.SECONDS))
        assertEquals(4, attempts.get())
        scheduler.assertNoPendingRamp()
        assertEquals(listOf(Triple(1L, sid, CameraErrorCode.ManualControlUnsupported.rawValue)), errors)
        assertEquals(1f, host.currentZoomOf(sid))
        assertTrue(pipe.zoomHistory.isEmpty())
        pipe.beforeZoom = {}
        host.setZoom(1L, sid, 2f)
        assertEquals(2f, host.currentZoomOf(sid))
    }

    @Test
    fun successfulStepsResetConsecutiveFailureCount() = withZoomSession { host, sid, pipe, scheduler ->
        val attempts = AtomicInteger()
        val rejected = setOf(1, 2, 4, 5)
        val reached = CountDownLatch(1)
        pipe.beforeZoom = {
            if (attempts.incrementAndGet() in rejected) error("temporary failure")
        }
        pipe.onZoom = { if (it == 2f) reached.countDown() }
        host.rampZoom(1L, sid, 2f, 1f)
        assertTrue(reached.await(5, TimeUnit.SECONDS))
        scheduler.assertNoPendingRamp()
        assertEquals(2f, host.currentZoomOf(sid))
    }

    private fun withBlockedRamp(checkOther: (AndroidCameraHost, Int, FakePipeline) -> Unit) {
        val pipes = ArrayList<FakePipeline>()
        createHost(pipelinesOut = pipes).use { host ->
            val a = host.open(1L, "0")
            val b = host.open(2L, "1")
            val entered = CountDownLatch(1)
            val unblock = CountDownLatch(1)
            pipes[0].beforeZoom = {
                entered.countDown()
                check(unblock.await(10, TimeUnit.SECONDS))
            }
            host.rampZoom(1L, a, 3f, 1f)
            try {
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                checkOther(host, b, pipes[1])
            } finally {
                unblock.countDown()
            }
        }
        assertTrue(pipes[0].releaseSignal.await(5, TimeUnit.SECONDS))
    }

    @Test
    fun blockedRampDoesNotDelaySecondSessionsRamp() = withBlockedRamp { host, b, pipe ->
        val reached = CountDownLatch(1)
        pipe.onZoom = { if (it == 2f) reached.countDown() }
        host.rampZoom(2L, b, 2f, 8f)
        assertTrue("session B's ramp stalled behind A", reached.await(2, TimeUnit.SECONDS))
    }

    @Test
    fun closeStopsOtherSessionsBeforeWaitingForBlockedRamp() = withBlockedRamp { host, _, pipe ->
        val closer = Executors.newSingleThreadExecutor()
        try {
            val result = closer.submit { host.close() }
            assertTrue("session B still bound behind A", pipe.releaseSignal.await(2, TimeUnit.SECONDS))
            assertFalse(result.isDone)
        } finally {
            closer.shutdown()
        }
    }

    @Test
    fun twoInFlightRampsCanFinishClosingIndependently() = withBlockedRamp { host, b, pipe ->
        val entered = CountDownLatch(1)
        val unblock = CountDownLatch(1)
        pipe.beforeZoom = {
            entered.countDown()
            check(unblock.await(10, TimeUnit.SECONDS))
        }
        host.rampZoom(2L, b, 2f, 1f)
        val closer = Executors.newSingleThreadExecutor()
        try {
            assertTrue(entered.await(5, TimeUnit.SECONDS))
            lateinit var worker: Thread
            val closing = CountDownLatch(1)
            val result = closer.submit {
                worker = Thread.currentThread()
                closing.countDown()
                host.close()
            }
            assertTrue(closing.await(5, TimeUnit.SECONDS))
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (worker.state != Thread.State.WAITING) {
                check(!result.isDone && System.nanoTime() < deadline)
                check(!pipe.releaseSignal.await(1, TimeUnit.MILLISECONDS))
            }
            unblock.countDown()
            assertTrue("B should close as soon as its tick returns", pipe.releaseSignal.await(2, TimeUnit.SECONDS))
            assertFalse(result.isDone)
        } finally {
            unblock.countDown()
            closer.shutdown()
        }
    }

    private fun AndroidCameraHost.open(token: Long, device: String): Int {
        var sid = -1
        openSession(token, token, CameraSessionConfig(deviceId = device, active = true)) { status, id ->
            assertEquals(WireCodec.ModStatus.OK.code, status)
            sid = id!!
        }
        return sid
    }

    @Test
    fun blockedZoomDoesNotDelayAnotherSessionsZoomOrClose() {
        val pipes = ArrayList<FakePipeline>()
        createHost(pipelinesOut = pipes).use { host ->
            val a = host.open(1L, "0")
            val b = host.open(2L, "1")
            val entered = CountDownLatch(1)
            val release = CountDownLatch(1)
            val pool = Executors.newFixedThreadPool(2)
            pipes[0].beforeZoom = {
                entered.countDown()
                check(release.await(10, TimeUnit.SECONDS))
            }
            val blocked = pool.submit { host.setZoom(1L, a, 5f) }
            try {
                assertTrue(entered.await(5, TimeUnit.SECONDS))
                val independent = pool.submit {
                    host.setZoom(2L, b, 2f)
                    host.closeSession(2L, b)
                }
                independent.get(2, TimeUnit.SECONDS)
                assertFalse(blocked.isDone)
                assertEquals(listOf(2f), pipes[1].zoomHistory.toList())
                assertTrue(pipes[1].released)
                assertNull(host.currentZoomOf(b))
            } finally {
                release.countDown()
                pool.shutdown()
                blocked.get(5, TimeUnit.SECONDS)
                assertTrue(pool.awaitTermination(5, TimeUnit.SECONDS))
            }
            assertEquals(5f, host.currentZoomOf(a))
        }
    }
}
