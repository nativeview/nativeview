package io.github.nativeview.camera.showcase

import android.content.pm.PackageManager
import androidx.camera.core.Preview
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraDiscoveryBackend
import io.github.nativeview.camera.CameraFrameCallback
import io.github.nativeview.camera.CameraSessionPipeline
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

internal open class StubCameraPipeline : CameraSessionPipeline {
    override fun bind(
        sessionId: Int,
        config: CameraSessionConfig,
        device: CameraDeviceInfo,
        format: CameraFormatInfo?,
        lifecycleOwner: LifecycleOwner?,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        onDone: (Int) -> Unit,
    ) = onDone(WireCodec.ModStatus.OK.code)
    override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {}
    override fun setFrameCallback(callback: CameraFrameCallback?) {}
    override fun setActive(active: Boolean) {}
    override fun setZoom(zoom: Float) {}
    override fun setTorch(mode: CameraTorchMode) {}
    override fun focusPoint(x: Float, y: Float) {}
    override fun setExposureBias(ev: Float) {}
    override fun setManualExposure(iso: Float, durationNs: Long) {}
    override fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {}
    override fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {}
    override fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) =
        onDone(WireCodec.ModStatus.OK.code, CapturedPhoto())
    override fun takeSnapshot(opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) =
        onDone(WireCodec.ModStatus.OK.code, CapturedPhoto())
    override fun startRecording(
        opts: RecordingOptions,
        onProgress: (Long, Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onRecordingFinalized: () -> Unit,
        onStarted: (Int) -> Unit,
    ) = onStarted(WireCodec.ModStatus.OK.code)
    override fun pauseRecording() {}
    override fun resumeRecording() {}
    override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) =
        onDone(WireCodec.ModStatus.OK.code, RecordedVideo())
    override fun release() {}
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ControllerLifecycleTest {

    @Test
    fun deviceListChangedDuringInFlightRefreshTriggersFollowUpPass() {
        val deviceList = mutableListOf(
            CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f),
        )
        var listCalls = 0
        var injectOnCall = false
        lateinit var host: AndroidCameraHost
        val hotPlugDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = deviceList.isNotEmpty(), maxConcurrentSessions = 1)
            override fun listDevices(): List<CameraDeviceInfo> {
                listCalls++
                val snapshot = deviceList.toList()
                if (injectOnCall) {
                    injectOnCall = false
                    deviceList.add(
                        CameraDeviceInfo(id = "1", name = "External (1)", position = CameraPosition.External, neutralZoom = 1.0f),
                    )
                    // Fires while `refreshHardware()` is actively in flight.
                    host.events.emitDeviceListChanged()
                }
                return snapshot
            }
            override fun listFormats(deviceId: String) = listOf(
                CameraFormatInfo(formatId = deviceId.toIntOrNull() ?: 1, videoWidth = 1920, videoHeight = 1080),
            )
        }
        host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = hotPlugDiscovery,
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertEquals(listOf("0"), ctrl.devices.map { it.id })
        val callsAfterInit = listCalls

        // Trigger a refresh during which a hot-plug arrives; `refreshPending` must drive a second pass.
        injectOnCall = true
        ctrl.refreshHardware()
        assertEquals(callsAfterInit + 2, listCalls)
        assertEquals(listOf("0", "1"), ctrl.devices.map { it.id })
        ctrl.dispose()
    }

    @Test
    fun switchDeviceGuardsOverlapPreservesStateOnFailureAndDismissesStaleCompletions() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, minZoom = 1f, maxZoom = 6f, neutralZoom = 1f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, minZoom = 1f, maxZoom = 3f, neutralZoom = 1f)
        val fmtBack = listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160))
        val fmtFront = listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080))
        val twoDevDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = true, maxConcurrentSessions = 2)
            override fun listDevices() = listOf(back, front)
            override fun listFormats(deviceId: String) = if (deviceId == "0") fmtBack else fmtFront
        }

        var bindCalls = 0
        var deferBind = false
        var deferredDone: ((Int) -> Unit)? = null
        val pipeline = object : StubCameraPipeline() {
            override fun bind(
                sessionId: Int,
                config: CameraSessionConfig,
                device: CameraDeviceInfo,
                format: CameraFormatInfo?,
                lifecycleOwner: LifecycleOwner?,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                onDone: (Int) -> Unit,
            ) {
                bindCalls++
                if (deferBind) {
                    deferredDone = onDone
                } else {
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = twoDevDiscovery,
            pipelineFactory = { _, _, _ -> pipeline },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        ctrl.openSession()
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertTrue(ctrl.setZoom(2.5f))
        assertEquals(2.5f, ctrl.zoom, 1e-4f)

        // 1. Rapid double-tap while switch is in flight must not dispatch duplicate configureSession.
        deferBind = true
        val bindsBeforeSwitch = bindCalls
        ctrl.switchDevice()
        assertTrue(ctrl.isSwitchingDevice)
        ctrl.switchDevice()
        assertEquals(bindsBeforeSwitch + 1, bindCalls)

        // 2. configureSession failure must preserve selectedDevice, formats, and zoom, and clear switching guard.
        deferredDone!!.invoke(WireCodec.ModStatus.IO_ERROR.code)
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertEquals(2.5f, ctrl.zoom, 1e-4f)
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, ctrl.lastStatusCode)
        assertNotNull(ctrl.lastError)

        // 3. Stale completion after session close must be dismissed without mutating state.
        ctrl.switchDevice()
        assertTrue(ctrl.isSwitchingDevice)
        val staleSwitchDone = deferredDone!!
        assertTrue(ctrl.closeSession())
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals(WireCodec.ModStatus.OK.code, ctrl.lastStatusCode)
        assertNull(ctrl.lastError)

        staleSwitchDone.invoke(WireCodec.ModStatus.OK.code)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertEquals(2.5f, ctrl.zoom, 1e-4f)

        // 4. Retry switch on a fresh session succeeds cleanly once previous failure/close cleared state.
        deferBind = false
        ctrl.openSession()
        ctrl.switchDevice()
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtFront, ctrl.formats)
        assertEquals(1.0f, ctrl.zoom, 1e-4f)
        assertNull(ctrl.lastError)

        ctrl.dispose()
    }

    @Test
    fun initWindowHotPlugDoesNotDropEvent() {
        val deviceList = mutableListOf(
            CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f),
        )
        var listCalls = 0
        var injectedDuringInit = false
        lateinit var host: AndroidCameraHost
        val initHotPlugDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = deviceList.isNotEmpty(), maxConcurrentSessions = 1)
            override fun listDevices(): List<CameraDeviceInfo> {
                listCalls++
                val snapshot = deviceList.toList()
                if (!injectedDuringInit) {
                    injectedDuringInit = true
                    deviceList.add(
                        CameraDeviceInfo(id = "1", name = "External (1)", position = CameraPosition.External, neutralZoom = 1.0f),
                    )
                    // Fires during ShowcaseController.init while initial refreshHardware() is running.
                    host.events.emitDeviceListChanged()
                }
                return snapshot
            }
            override fun listFormats(deviceId: String) = listOf(
                CameraFormatInfo(formatId = deviceId.toIntOrNull() ?: 1, videoWidth = 1920, videoHeight = 1080),
            )
        }
        host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = initHotPlugDiscovery,
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertEquals(2, listCalls)
        assertEquals(listOf("0", "1"), ctrl.devices.map { it.id })
        ctrl.dispose()
    }

    @Test
    fun multiThreadedHotPlugCoalescingAndConcurrentSwitchSafety() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, neutralZoom = 1.0f)
        val ext = CameraDeviceInfo(id = "2", name = "External (2)", position = CameraPosition.External, neutralZoom = 1.0f)
        val devicesLock = Any()
        val deviceList = mutableListOf(back, front)
        val fmtById = mapOf(
            "0" to listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160)),
            "1" to listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080)),
            "2" to listOf(CameraFormatInfo(formatId = 30, videoWidth = 1280, videoHeight = 720)),
        )

        val enteredFirstPass = CountDownLatch(1)
        val releaseFirstPass = CountDownLatch(1)
        val blockNextRefresh = AtomicInteger(0)
        val listDeviceCalls = AtomicInteger(0)

        val threadedDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = synchronized(devicesLock) {
                CameraCapabilities(hasCamera = deviceList.isNotEmpty(), maxConcurrentSessions = 2)
            }
            override fun listDevices(): List<CameraDeviceInfo> {
                listDeviceCalls.incrementAndGet()
                val snap = synchronized(devicesLock) { deviceList.toList() }
                if (blockNextRefresh.compareAndSet(1, 0)) {
                    enteredFirstPass.countDown()
                    assertTrue(releaseFirstPass.await(3, TimeUnit.SECONDS))
                }
                return snap
            }
            override fun listFormats(deviceId: String) = fmtById[deviceId].orEmpty()
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = threadedDiscovery,
            pipelineFactory = { _, _, _ -> StubCameraPipeline() },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        ctrl.openSession()
        assertEquals("0", ctrl.selectedDevice?.id)

        // Start refreshHardware() on Thread A and block mid-pass; meanwhile Thread B hot-plugs "2"
        // and switches the active session to "1".
        blockNextRefresh.set(1)
        val refreshErr = AtomicReference<Throwable?>(null)
        val refreshThread = Thread {
            try {
                ctrl.refreshHardware()
            } catch (t: Throwable) {
                refreshErr.set(t)
            }
        }
        refreshThread.start()
        assertTrue(enteredFirstPass.await(3, TimeUnit.SECONDS))

        // While Thread A is mid-refresh, Thread B fires multiple hot-plug events and switches device to "1".
        val hotPlugDone = CountDownLatch(1)
        val hotPlugThread = Thread {
            synchronized(devicesLock) {
                deviceList.clear()
                deviceList.addAll(listOf(ext, front, back))
            }
            host.events.emitDeviceListChanged()
            host.events.emitDeviceListChanged()
            ctrl.switchDevice()
            hotPlugDone.countDown()
        }
        hotPlugThread.start()
        assertTrue(hotPlugDone.await(3, TimeUnit.SECONDS))
        releaseFirstPass.countDown()
        refreshThread.join(3000)
        hotPlugThread.join(3000)

        assertNull(refreshErr.get())
        // Re-verification + coalesced follow-up pass must preserve active session device "1" and its formats.
        assertEquals(listOf("2", "1", "0"), ctrl.devices.map { it.id })
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals("1", host.deviceOf(ctrl.sessionId)?.id)
        assertEquals(fmtById["1"], ctrl.formats)
        ctrl.dispose()
    }

    @Test
    fun hotPlugReorderAndDisconnectPreserveOrFallbackSelectionAndSyncThrowsResetGuards() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, neutralZoom = 1.0f)
        val ext = CameraDeviceInfo(id = "2", name = "External (2)", position = CameraPosition.External, neutralZoom = 1.0f)
        val deviceList = mutableListOf(back, front)
        val fmtById = mapOf(
            "0" to listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160)),
            "1" to listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080)),
            "2" to listOf(CameraFormatInfo(formatId = 30, videoWidth = 1280, videoHeight = 720)),
        )
        val dynamicDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = deviceList.isNotEmpty(), maxConcurrentSessions = 2)
            override fun listDevices() = deviceList.toList()
            override fun listFormats(deviceId: String) = fmtById[deviceId].orEmpty()
        }

        var throwOnBind = false
        var deferOpenBind = false
        var deferredOpenDone: ((Int) -> Unit)? = null
        val pipeline = object : StubCameraPipeline() {
            override fun bind(
                sessionId: Int,
                config: CameraSessionConfig,
                device: CameraDeviceInfo,
                format: CameraFormatInfo?,
                lifecycleOwner: LifecycleOwner?,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                onDone: (Int) -> Unit,
            ) {
                if (throwOnBind) throw IllegalStateException("simulated sync bind failure")
                if (deferOpenBind) {
                    deferredOpenDone = onDone
                } else {
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = dynamicDiscovery,
            pipelineFactory = { _, _, _ -> pipeline },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        // Select "1" while idle.
        ctrl.switchDevice()
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtById["1"], ctrl.formats)

        // 1. Reorder devices -> "1" must stay selected by ID with matching formats.
        deviceList.clear()
        deviceList.addAll(listOf(ext, back, front))
        host.events.emitDeviceListChanged()
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtById["1"], ctrl.formats)

        // 2. Disconnect "1" -> falls back cleanly to index 0 ("2") with matching formats.
        deviceList.clear()
        deviceList.addAll(listOf(ext, back))
        host.events.emitDeviceListChanged()
        assertEquals("2", ctrl.selectedDevice?.id)
        assertEquals(fmtById["2"], ctrl.formats)

        // 3. switchDevice() while openSession() is in flight must be ignored.
        deferOpenBind = true
        ctrl.openSession()
        assertTrue(ctrl.isOpeningSession)
        ctrl.switchDevice()
        assertEquals("2", ctrl.selectedDevice?.id)
        assertFalse(ctrl.isSwitchingDevice)
        deferredOpenDone!!.invoke(WireCodec.ModStatus.OK.code)
        deferOpenBind = false
        assertFalse(ctrl.isOpeningSession)

        // 4. Synchronous throw from configureSession resets isSwitchingDevice before rethrowing.
        throwOnBind = true
        val switchEx = runCatching { ctrl.switchDevice() }.exceptionOrNull()
        assertTrue(switchEx is IllegalStateException)
        assertFalse(ctrl.isSwitchingDevice)

        // 5. Synchronous throw from openSession resets isOpeningSession AND cleans up leaked session/pipeline.
        assertTrue(ctrl.closeSession())
        val openEx = runCatching { ctrl.openSession() }.exceptionOrNull()
        assertTrue(openEx is IllegalStateException)
        assertFalse(ctrl.isOpeningSession)
        assertEquals(0, host.sessionCount())

        ctrl.dispose()
    }

    @Test
    fun listFormatsPauseSelectionChangedDiscardsStaleRefreshAndReRunsWithoutDeviceListEvent() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, neutralZoom = 1.0f)
        val fmtById = mapOf(
            "0" to listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160)),
            "1" to listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080)),
        )
        val enteredListFormats0 = CountDownLatch(1)
        val releaseListFormats0 = CountDownLatch(1)
        val pauseNextFormat0 = AtomicInteger(0)
        val listDeviceCalls = AtomicInteger(0)

        val discovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = true, maxConcurrentSessions = 2)
            override fun listDevices(): List<CameraDeviceInfo> {
                listDeviceCalls.incrementAndGet()
                return listOf(back, front)
            }
            override fun listFormats(deviceId: String): List<CameraFormatInfo> {
                if (deviceId == "0" && pauseNextFormat0.compareAndSet(1, 0)) {
                    enteredListFormats0.countDown()
                    assertTrue(releaseListFormats0.await(3, TimeUnit.SECONDS))
                }
                return fmtById[deviceId].orEmpty()
            }
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> StubCameraPipeline() },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtById["0"], ctrl.formats)
        val callsBefore = listDeviceCalls.get()

        // Pause inside `listFormats("0")` strictly AFTER `RefreshSelectionSnapshot` is captured.
        pauseNextFormat0.set(1)
        val refreshErr = AtomicReference<Throwable?>(null)
        val refreshThread = Thread {
            try {
                ctrl.refreshHardware()
            } catch (t: Throwable) {
                refreshErr.set(t)
            }
        }
        refreshThread.start()
        assertTrue(enteredListFormats0.await(3, TimeUnit.SECONDS))

        // Switch to "1" WITHOUT emitting `deviceListChanged`.
        ctrl.switchDevice()
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtById["1"], ctrl.formats)

        releaseListFormats0.countDown()
        refreshThread.join(3000)

        assertNull(refreshErr.get())
        // Stale "0" pass must have detected `selectionChanged`, discarded its commit, and run a follow-up pass.
        assertEquals(callsBefore + 2, listDeviceCalls.get())
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtById["1"], ctrl.formats)
        ctrl.dispose()
    }

    @Test
    fun idleSwitchDeviceDiscardsStaleCommitAndCallbackExceptionsRethrowWithoutDoubleInvoke() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, neutralZoom = 1.5f)
        val fmtById = mapOf(
            "0" to listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160)),
            "1" to listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080)),
        )
        val enteredSwitchFormats = CountDownLatch(1)
        val releaseSwitchFormats = CountDownLatch(1)
        val pauseFormat1 = AtomicInteger(0)

        val discovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = true, maxConcurrentSessions = 2)
            override fun listDevices() = listOf(back, front)
            override fun listFormats(deviceId: String): List<CameraFormatInfo> {
                if (deviceId == "1" && pauseFormat1.compareAndSet(1, 0)) {
                    enteredSwitchFormats.countDown()
                    assertTrue(releaseSwitchFormats.await(3, TimeUnit.SECONDS))
                }
                return fmtById[deviceId].orEmpty()
            }
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> StubCameraPipeline() },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtById["0"], ctrl.formats)

        // 1. Idle `switchDevice()` paused mid-`listFormats("1")` while another thread switches back to "0".
        pauseFormat1.set(1)
        val switchThread = Thread { ctrl.switchDevice() }
        switchThread.start()
        assertTrue(enteredSwitchFormats.await(3, TimeUnit.SECONDS))

        // Selection moves back to "0" before the paused idle switch commits.
        ctrl.switchDevice()
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtById["0"], ctrl.formats)

        releaseSwitchFormats.countDown()
        switchThread.join(3000)

        // Stale "1" commit MUST be discarded, preserving "0", its formats, and its zoom.
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtById["0"], ctrl.formats)
        assertEquals(1.0f, ctrl.zoom, 1e-4f)

        // 2. DirectException thrown from `onDone` inside `openSession` callback must rethrow once
        //    without calling `recordFailure` or invoking `onDone(null)` a second time.
        var openDoneCalls = 0
        val openCallbackEx = runCatching {
            ctrl.openSession {
                openDoneCalls++
                throw DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "caller onDone threw")
            }
        }.exceptionOrNull()
        assertTrue(openCallbackEx is DirectException)
        assertEquals(1, openDoneCalls)
        assertNull(ctrl.lastError)
        assertEquals(WireCodec.ModStatus.OK.code, ctrl.lastStatusCode)
        assertTrue(ctrl.sessionId > 0)

        // 3. DirectException thrown from `onChanged` inside `switchDevice` callback must rethrow cleanly
        //    without calling `recordFailure`.
        ctrl.onChanged = {
            if (ctrl.selectedDevice?.id == "1") {
                throw DirectException(WireCodec.ModStatus.INTERNAL_ERROR.code, "observer threw")
            }
        }
        val switchCallbackEx = runCatching { ctrl.switchDevice() }.exceptionOrNull()
        ctrl.onChanged = null
        assertTrue(switchCallbackEx is DirectException)
        assertNull(ctrl.lastError)
        assertEquals(WireCodec.ModStatus.OK.code, ctrl.lastStatusCode)
        assertEquals("1", ctrl.selectedDevice?.id)

        ctrl.dispose()
    }
}
