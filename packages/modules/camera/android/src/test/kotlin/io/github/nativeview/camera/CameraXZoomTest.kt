package io.github.nativeview.camera

import android.content.pm.PackageManager
import android.os.Build
import androidx.camera.core.Camera
import androidx.camera.core.CameraControl
import androidx.concurrent.futures.CallbackToFutureAdapter
import androidx.lifecycle.LifecycleOwner
import com.google.common.util.concurrent.ListenableFuture
import androidx.lifecycle.LifecycleRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.RecordingOptions
import java.lang.reflect.Proxy
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class CameraXZoomTest {
    // Capture the scheduled command so a test can run even a dequeued, subsequently cancelled tick.
    private class RampScheduler : ScheduledThreadPoolExecutor(1) {
        lateinit var tick: Runnable
        override fun scheduleAtFixedRate(command: Runnable, initialDelay: Long, period: Long, unit: TimeUnit): ScheduledFuture<*> {
            tick = command
            return super.scheduleAtFixedRate(command, 1, 1, TimeUnit.DAYS)
        }
    }

    private val scheduler = RampScheduler().apply { removeOnCancelPolicy = true }
    private lateinit var host: AndroidCameraHost
    private var sid = -1
    private lateinit var lifecycle: LifecycleRegistry
    private var onWrite: (Float) -> Unit = {}
    private var zoomResult: ListenableFuture<Void>? = null
    private val torchWrites = mutableListOf<Boolean>()
    private val mainTasks = ArrayDeque<Runnable>()
    private var deferMain = false
    private val lenses = mutableListOf<List<Float>>()
    private var boundZoom = Float.NaN
    private val backend = CameraXTestBackend { spec ->
        boundZoom = spec.config.zoom
        val writes = CopyOnWriteArrayList<Float>()
        lenses.add(writes)
        val control = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(CameraControl::class.java)) { _, method, args ->
            when (method.name) {
                "setZoomRatio" -> {
                    val ratio = args!![0] as Float
                    writes.add(ratio)
                    onWrite(ratio)
                    zoomResult.also { zoomResult = null }
                }
                "enableTorch" -> {
                    torchWrites.add(args!![0] as Boolean)
                    null
                }
                else -> null
            }
        } as CameraControl
        Proxy.newProxyInstance(javaClass.classLoader, arrayOf(Camera::class.java)) { _, method, _ ->
            if (method.name == "getCameraControl") control else null
        } as Camera
    }

    @Before
    fun open() {
        val delegate = object : CameraActivityDelegate, LifecycleOwner {
            override val lifecycleOwner: LifecycleOwner get() = this
            override val lifecycle = LifecycleRegistry(this)
            override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {}
        }
        lifecycle = delegate.lifecycle
        host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            activityDelegate = delegate,
            discovery = CameraFixtures.FakeDiscovery(),
            pipelineFactory = { context, disk, executor -> CameraXSessionPipeline(context, disk, executor, backend) },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { if (deferMain) mainTasks.addLast(it) else it.run() },
            rampScheduler = scheduler,
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        host.openSession(1L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1f, active = true)) { status, id ->
            assertEquals(WireCodec.ModStatus.OK.code, status)
            sid = id!!
        }
        assertZoom(1f)
    }

    @After
    fun close() {
        deferMain = false
        if (::host.isInitialized) host.close()
        scheduler.shutdownNow()
    }

    private fun assertZoom(expected: Float) {
        assertEquals(expected, host.currentZoomOf(sid))
        assertEquals("camera writes = ${lenses.last()}", expected, lenses.last().last())
    }

    private fun configure(device: String, zoom: Float, expectedStatus: Int = WireCodec.ModStatus.OK.code) {
        var result: Int? = null
        host.configureSession(1L, 2L, sid, CameraSessionConfig(deviceId = device, active = true, zoom = zoom)) { result = it }
        assertEquals(expectedStatus, result)
    }

    private fun assertReboundAt(zoom: Float) {
        assertZoom(zoom)
        assertEquals("stale zoom in the CameraX bind request", zoom, boundZoom, 0f)
        assertEquals("exactly one zoom command on the new camera", listOf(zoom), lenses.last())
    }

    @Test
    fun failedFutureIsRetriedOnEnsureAppliedEvenForTheSameRatio() {
        zoomResult = CallbackToFutureAdapter.getFuture { it.setException(IllegalStateException("inactive")) }
        host.setZoom(1L, sid, 3f)
        host.setActive(1L, sid, true)
        assertEquals(listOf(1f, 3f, 3f), lenses.single())
    }

    @Test
    fun cancelledFutureIsRetriedOnSameTargetRamp() {
        val pending = CallbackToFutureAdapter.getFuture<Void> { "pending zoom" }
        zoomResult = pending
        host.setZoom(1L, sid, 3f)
        assertTrue(pending.cancel(false))
        host.rampZoom(1L, sid, 3f, 1f)
        assertEquals(listOf(1f, 3f, 3f), lenses.single())
        assertTrue(scheduler.queue.isEmpty())
    }

    @Test
    fun obsoleteCompletionCannotInvalidateANewerWriteOfTheSameRatio() {
        val pending = CallbackToFutureAdapter.getFuture<Void> { "older zoom" }
        zoomResult = pending
        host.setZoom(1L, sid, 3f)
        host.setActive(1L, sid, false)
        host.setActive(1L, sid, true)
        assertTrue(pending.cancel(false))
        host.setActive(1L, sid, true)
        assertReboundAt(3f)
    }

    @Test
    fun zoomExceptionCannotSuppressTorchOnRollback() {
        host.setTorch(1L, sid, CameraTorchMode.On)
        torchWrites.clear()
        onWrite = {
            onWrite = {}
            error("zoom unavailable")
        }
        backend.failAfterUnbind = true
        configure("1", 1f, WireCodec.ModStatus.IO_ERROR.code)
        assertEquals(listOf(true), torchWrites)
    }

    @Test
    fun pauseMidRampThenResumeRestoresLastDeliveredStep() {
        host.rampZoom(1L, sid, 4f, 2f)
        scheduler.submit(scheduler.tick).get(5, TimeUnit.SECONDS)
        host.setActive(1L, sid, false)
        val paused = host.currentZoomOf(sid)!!
        assertTrue(paused > 1f && paused < 4f)
        assertZoom(paused)
        host.setActive(1L, sid, true)
        scheduler.tick.run()
        assertEquals(listOf("0", "0"), backend.bindHistory)
        assertReboundAt(paused)
    }

    @Test
    fun directZoomSurvivesPauseAndResumeEvenWhenSameTargetRampIsANoOp() {
        host.setZoom(1L, sid, 3f)
        host.setActive(1L, sid, false)
        host.setActive(1L, sid, true)
        host.rampZoom(1L, sid, 3f, 1f)
        assertEquals(listOf("0", "0"), backend.bindHistory)
        assertReboundAt(3f)
    }

    @Test
    fun queuedResumeUsesLatestZoomSetWhileUnbound() {
        host.setActive(1L, sid, false)
        host.setZoom(1L, sid, 2f)
        deferMain = true
        host.setActive(1L, sid, true)
        host.setZoom(1L, sid, 3f)
        mainTasks.removeFirst().run()
        assertEquals(listOf("0", "0"), backend.bindHistory)
        assertReboundAt(3f)
    }

    @Test
    fun failedLensSwitchRestoresCurrentZoomOnTheOriginalDevice() {
        host.setZoom(1L, sid, 3f)
        backend.failAfterUnbind = true
        configure("1", 1f, WireCodec.ModStatus.IO_ERROR.code)
        assertEquals(listOf("0", "1", "0"), backend.bindHistory)
        assertEquals("0", host.deviceOf(sid)?.id)
        assertReboundAt(3f)
    }

    @Test
    fun failedSwitchAndRollbackCancelRampButPreserveZoomForNextResume() {
        host.setZoom(1L, sid, 3f)
        host.rampZoom(1L, sid, 8f, 1f)
        backend.failAfterUnbind = true
        backend.failRestore = true
        configure("1", 1f, WireCodec.ModStatus.IO_ERROR.code)
        backend.failRestore = false
        scheduler.tick.run()
        assertEquals(3f, host.currentZoomOf(sid))
        host.setActive(1L, sid, true)
        assertEquals(listOf("0", "1", "0", "0"), backend.bindHistory)
        assertReboundAt(3f)
    }

    @Test
    fun inactiveReconfigureCancelsOldTicksAndResumesAtNewDeviceLimit() {
        host.setZoom(1L, sid, 5f)
        host.rampZoom(1L, sid, 8f, 1f)
        var status: Int? = null
        host.configureSession(1L, 3L, sid, CameraSessionConfig(deviceId = "1", zoom = 8f, active = false)) { status = it }
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(3f, host.currentZoomOf(sid))
        host.setActive(1L, sid, true)
        scheduler.tick.run()
        assertEquals(listOf("0", "1"), backend.bindHistory)
        assertReboundAt(3f)
    }

    @Test
    fun lifecycleObserverFollowsOnlyTheBoundCamera() {
        assertEquals(1, lifecycle.observerCount)
        configure("0", 2f)
        assertEquals(1, lifecycle.observerCount)
        host.setActive(1L, sid, false)
        assertEquals(0, lifecycle.observerCount)
        host.setActive(1L, sid, true)
        assertEquals(1, lifecycle.observerCount)
        host.closeSession(1L, sid)
        assertEquals(0, lifecycle.observerCount)
    }

    @Test
    fun pauseBeforeQueuedRecordingPreventsBitrateRebind() {
        deferMain = true
        var status: Int? = null
        host.startRecording(1L, 3L, sid, RecordingOptions(outputPath = "video.mp4", videoBitrateBps = 2_000_000)) { status = it }
        host.setActive(1L, sid, false)
        while (mainTasks.isNotEmpty()) mainTasks.removeFirst().run()
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, status)
        assertEquals(listOf("0"), backend.bindHistory)
    }

    @Test
    fun bitrateRebindKeepsCurrentZoom() {
        host.setZoom(1L, sid, 3f)
        var status: Int? = null
        host.startRecording(1L, 3L, sid, RecordingOptions(outputPath = "video.mp4", videoBitrateBps = 2_000_000)) { status = it }
        // There is no video capture use case in the test backend.
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, status)
        assertEquals(listOf("0", "0"), backend.bindHistory)
        assertReboundAt(3f)
    }

    @Test
    fun configureSessionCannotDeliverAnOldRampTickToTheNewLens() {
        host.setZoom(1L, sid, 5f)
        host.rampZoom(1L, sid, 8f, 1f)
        val start = CountDownLatch(1)
        val done = CountDownLatch(1)
        val ready = CountDownLatch(1)
        lateinit var worker: Thread
        val inFlight = scheduler.submit {
            worker = Thread.currentThread()
            ready.countDown()
            check(start.await(5, TimeUnit.SECONDS))
            try {
                scheduler.tick.run()
            } finally {
                done.countDown()
            }
        }
        assertTrue(ready.await(5, TimeUnit.SECONDS))
        // Run the old tick exactly when the new control receives its first 1x write.
        // If publication already holds the delivery lock the worker will wait for it.
        onWrite = {
            onWrite = {}
            start.countDown()
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (!done.await(1, TimeUnit.MILLISECONDS) && worker.state != Thread.State.WAITING) {
                check(System.nanoTime() < deadline)
            }
        }
        configure("1", 1f)
        inFlight.get(5, TimeUnit.SECONDS)
        assertEquals("1", host.deviceOf(sid)?.id)
        assertReboundAt(1f)
    }

    @Test
    fun configureSessionRacingRampHasNoDivergences() {
        var divergences = 0
        repeat(300) {
            configure("0", 5f)
            host.rampZoom(1L, sid, 8f, 1f)
            val tick = scheduler.submit(scheduler.tick)
            configure("1", 1f)
            tick.get(5, TimeUnit.SECONDS)
            val writes = lenses.last()
            if (host.currentZoomOf(sid) != 1f || writes.singleOrNull() != 1f) divergences++
        }
        assertEquals(0, divergences)
    }
}
