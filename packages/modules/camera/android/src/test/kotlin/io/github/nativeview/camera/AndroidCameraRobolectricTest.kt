package io.github.nativeview.camera

import android.Manifest
import android.graphics.Bitmap
import android.os.Build
import androidx.exifinterface.media.ExifInterface
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.camera.CameraFixtures.FakePipeline
import io.github.nativeview.camera.CameraFixtures.assertNoPendingRamp
import io.github.nativeview.camera.CameraFixtures.createHost
import io.github.nativeview.camera.CameraFixtures.withRampScheduler
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraErrorCode
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.NvCameraPolicy
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordingOptions
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicLong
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

/** Integration tests for [AndroidCameraHost] with Robolectric services and a controllable capture pipeline. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraRobolectricTest {

    @Test
    fun allL4ControlsClampingAndUnsupportedPaths() {
        val pipes = ArrayList<FakePipeline>()
        createHost(pipelinesOut = pipes).use { host ->
            var sid = -1
            host.openSession(101L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1.0f, active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                sid = id!!
            }
            assertTrue(sid > 0)
            val pipe = pipes.single()

            // Zoom clamping + manual exposure + white balance + 3A lock + torch + focus + EV
            host.setZoom(101L, sid, 99.0f)
            assertEquals(10.0f, pipe.zoomHistory.last(), 1e-4f)
            host.setTorch(101L, sid, CameraTorchMode.On)
            assertEquals(CameraTorchMode.On, pipe.lastTorch)
            host.focusPoint(101L, sid, 0.25f, 0.75f)
            assertEquals(0.25f to 0.75f, pipe.lastFocus)
            host.setExposureBias(101L, sid, 12.0f)
            assertEquals(4.0f, pipe.lastEv, 1e-4f)

            host.setManualExposure(101L, sid, 99999f, 5_000_000_000L)
            assertEquals(3200f to 1_000_000_000L, pipe.lastManualExp)

            host.setWhiteBalance(101L, sid, CameraWhiteBalanceMode.Manual, 15000f, 300f)
            assertEquals(
                Triple(CameraWhiteBalanceMode.Manual, NvCameraPolicy.CAMERA_MAX_WB_TEMPERATURE_K.toFloat(), NvCameraPolicy.CAMERA_MAX_WB_TINT_ABS.toFloat()),
                pipe.lastWb,
            )
            host.set3aLock(101L, sid, lockAf = true, lockAe = true, lockAwb = false)
            assertEquals(Triple(true, true, false), pipe.last3aLock)

            // Front device lacks manual 3A / WB / torch -> honest UNSUPPORTED
            var frontSid = -1
            host.openSession(101L, 2L, CameraSessionConfig(deviceId = "1", active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                frontSid = id!!
            }
            val ex3a = runCatching { host.setManualExposure(101L, frontSid, 200f, 1_000_000L) }.exceptionOrNull()
            assertTrue(ex3a is DirectException && ex3a.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)
            val exWb = runCatching { host.setWhiteBalance(101L, frontSid, CameraWhiteBalanceMode.Manual, 5000f, 0f) }.exceptionOrNull()
            assertTrue(exWb is DirectException && exWb.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)
            val exTorch = runCatching { host.setTorch(101L, frontSid, CameraTorchMode.On) }.exceptionOrNull()
            assertTrue(exTorch is DirectException && exTorch.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)

            // quality = 101 rejected with INVALID_ARG; zero maxPhotoDimensions in configureSession rejected too.
            var badPhotoSt = 0
            host.takePhoto(101L, 10L, frontSid, PhotoCaptureOptions(quality = 101)) { st, _ -> badPhotoSt = st }
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badPhotoSt)

            var badReconfSt = 0
            host.configureSession(
                101L,
                11L,
                frontSid,
                CameraSessionConfig(deviceId = "1", maxPhotoDimensions = CameraDimensions(0, 1080)),
            ) { st -> badReconfSt = st }
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badReconfSt)

            // Discovery filters sub-VGA thumbnails and caps still tiers <= 12 preserving min/max.
            val discovery = Camera2DiscoveryBackend(RuntimeEnvironment.getApplication())
            val rawSizes = listOf(
                android.util.Size(176, 144),
                android.util.Size(320, 240),
                android.util.Size(640, 480),
                android.util.Size(800, 600),
                android.util.Size(1024, 768),
                android.util.Size(1280, 720),
                android.util.Size(1280, 960),
                android.util.Size(1600, 1200),
                android.util.Size(1920, 1080),
                android.util.Size(2048, 1536),
                android.util.Size(2560, 1440),
                android.util.Size(3024, 2268),
                android.util.Size(3264, 2448),
                android.util.Size(3840, 2160),
                android.util.Size(4032, 3024),
            )
            val tiers = discovery.buildDiscretePhotoDimensions(rawSizes, android.util.Size(4032, 3024))
            assertTrue(tiers.size <= 12)
            assertTrue(tiers.all { it.width.toLong() * it.height.toLong() >= 640L * 480L })
            assertEquals(CameraDimensions(640, 480), tiers.first())
            assertEquals(CameraDimensions(4032, 3024), tiers.last())
        }
    }

    @Test
    fun diskFullPreflightAndRuntimeAutoStopEmitErrorCode1001() {
        val freeBytes = AtomicLong(NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES - 1L)
        val pipes = ArrayList<FakePipeline>()
        val errors = CopyOnWriteArrayList<Pair<Int, Int>>()
        createHost(freeBytes = freeBytes, pipelinesOut = pipes).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {
                    errors.add(sessionId to code)
                }
            }
            var sid = -1
            host.openSession(9L, 1L, CameraSessionConfig(deviceId = "0", enableVideo = true, active = true)) { _, id ->
                sid = id!!
            }
            var startStatus = 0
            host.startRecording(9L, 2L, sid, RecordingOptions(outputPath = "/tmp/rec_fail.mp4")) { st ->
                startStatus = st
            }
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, startStatus)
            assertEquals(1, errors.size)
            assertEquals(CameraErrorCode.DiskFull.rawValue, errors[0].second)

            // Now give plenty of free space -> start succeeds, pause/resume work, then simulate runtime low-disk auto-stop
            freeBytes.set(NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES * 4)
            host.startRecording(9L, 3L, sid, RecordingOptions(outputPath = "/tmp/rec_ok.mp4")) { st ->
                startStatus = st
            }
            assertEquals(WireCodec.ModStatus.OK.code, startStatus)
            host.pauseRecording(9L, sid)
            assertTrue(pipes.single().paused)
            host.resumeRecording(9L, sid)
            assertFalse(pipes.single().paused)

            pipes.single().simulateRuntimeDiskFull()
            assertEquals(2, errors.size)
            assertEquals(1001, errors[1].second)
        }
    }

    @Test
    fun exifExtractionAndOrientationPreservingStrip() {
        val ctx = RuntimeEnvironment.getApplication()
        val jpg = File(ctx.cacheDir, "exif_strip_test.jpg")
        val bmp = Bitmap.createBitmap(16, 12, Bitmap.Config.ARGB_8888)
        ByteArrayOutputStream().use { bos ->
            bmp.compress(Bitmap.CompressFormat.JPEG, 90, bos)
            jpg.writeBytes(bos.toByteArray())
        }
        bmp.recycle()

        val exif = ExifInterface(jpg.absolutePath)
        exif.setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
        exif.setAttribute(ExifInterface.TAG_MAKE, "TestMake")
        exif.setAttribute(ExifInterface.TAG_MODEL, "TestModel")
        exif.setAttribute(ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY, "800")
        exif.setAttribute(ExifInterface.TAG_EXPOSURE_TIME, "0.01")
        exif.setAttribute(ExifInterface.TAG_F_NUMBER, "1.8")
        exif.setAttribute(ExifInterface.TAG_FOCAL_LENGTH, "26/1")
        exif.saveAttributes()

        val meta = CameraPolicySupport.extractPhotoExif(jpg)
        assertEquals(90, meta.orientationDeg)
        assertFalse(meta.isMirrored)
        assertEquals(800f, meta.iso, 0.1f)
        assertEquals(10_000_000L, meta.exposureDurationNs)
        assertEquals(1.8f, meta.apertureFNumber, 0.05f)
        assertEquals(26f, meta.focalLengthMm, 0.05f)

        assertTrue(CameraPolicySupport.stripExifPreservingOrientation(jpg))
        val stripped = ExifInterface(jpg.absolutePath)
        assertEquals(
            ExifInterface.ORIENTATION_ROTATE_90,
            stripped.getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_UNDEFINED),
        )
        assertNull(stripped.getAttribute(ExifInterface.TAG_MAKE))
        assertNull(stripped.getAttribute(ExifInterface.TAG_MODEL))
        assertNull(stripped.getAttribute(ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY))
        jpg.delete()
    }

    @Test
    fun surfaceScopedTeardownClosesOnlyOwnedSessionsAndSwappableDelegateCancels() {
        val pipes = ArrayList<FakePipeline>()
        val closedEvents = CopyOnWriteArrayList<Pair<Long, Int>>()
        createHost(granted = false, pipelinesOut = pipes).use { host ->
            // Swappable delegate test: requestPermission with delegate1, swap to delegate2 -> cancels first request
            var firstStatus = 0
            val delegate1 = object : CameraActivityDelegate {
                override val lifecycleOwner: LifecycleOwner? = null
                override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
                    // Hold pending until swapped.
                }
            }
            val delegate2 = object : CameraActivityDelegate {
                override val lifecycleOwner: LifecycleOwner? = null
                override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
                    onResult(mapOf(Manifest.permission.CAMERA to true))
                }
            }
            host.attachActivityDelegate(delegate1)
            host.requestPermission(1L, 10L, false) { st, _ -> firstStatus = st }
            host.attachActivityDelegate(delegate2)
            assertEquals(WireCodec.ModStatus.CANCELLED.code, firstStatus)

            var secondState: CameraPermissionState? = null
            host.requestPermission(1L, 11L, false) { st, perm ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                secondState = perm
            }
            assertEquals(CameraPermissionState.Granted, secondState)
        }

        // Surface-scoped teardown isolates surface 42 from surface 99
        pipes.clear()
        createHost(granted = true, pipelinesOut = pipes).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    if (state == CameraSessionState.Closed) closedEvents.add(targetToken to sessionId)
                }
            }
            var s1 = -1
            var s2 = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { _, id -> s1 = id!! }
            host.openSession(99L, 2L, CameraSessionConfig(deviceId = "1", active = true)) { _, id -> s2 = id!! }
            assertEquals(2, host.sessionCount())

            // Bind and unbind preview view
            val preview = NvCameraPreviewView(RuntimeEnvironment.getApplication())
            preview.bind(host, CameraPreviewSpec(sessionId = s1))
            assertEquals(1, pipes[0].surfaceProviderCount)
            preview.unbind()
            assertEquals(0, pipes[0].surfaceProviderCount)

            // Thermal + interruption events
            var lastThermal: CameraThermalState? = null
            var lastInterruption: CameraInterruptionReason? = null
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    if (state == CameraSessionState.Closed) closedEvents.add(targetToken to sessionId)
                }
                override fun onThermalStateChanged(state: CameraThermalState) { lastThermal = state }
                override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
                    lastInterruption = reason
                }
            }
            host.notifyThermalState(CameraThermalState.Serious)
            host.notifyInterruption(s1, CameraInterruptionReason.InUseByAnotherClient)
            assertEquals(CameraThermalState.Serious, lastThermal)
            assertEquals(CameraInterruptionReason.InUseByAnotherClient, lastInterruption)

            host.onSurfaceTeardown(42L)
            assertTrue(pipes[0].released)
            assertFalse(pipes[1].released)
            assertEquals(1, host.sessionCount())
            assertEquals(listOf(42L to s1), closedEvents.toList())
            assertNotNull(host.currentZoomOf(s2))
            assertNull(host.currentZoomOf(s1))
        }
    }

    @Test
    fun crossSurfaceIsolationStatFsBareFileEventSinkRampToctouAndSchedulerOwnership() {
        // 1. StatFsDiskSpaceProvider handles bare & nested non-existent relative filenames AND existing dirs.
        assertNotNull(StatFsDiskSpaceProvider.resolveExistingDir(File("clip.mp4")))
        val nestedResolved = StatFsDiskSpaceProvider.resolveExistingDir(File("nonexistent_a/nonexistent_b/clip.mp4"))
        assertNotNull(nestedResolved)
        assertTrue(nestedResolved!!.exists() && nestedResolved.isDirectory)
        val dirBytes = StatFsDiskSpaceProvider.availableBytes(RuntimeEnvironment.getApplication().cacheDir)
        assertNotNull(dirBytes)
        assertTrue(dirBytes!! >= 0L)

        // 2. CameraEventDispatcher atomic snapshot holder.
        val disp = CameraEventDispatcher()
        assertNull(disp.currentSink())
        disp.attachSink(1234L, 5678L)
        assertEquals(CameraEventDispatcher.SinkSnapshot(1234L, 5678L), disp.currentSink())
        disp.detachSink()
        assertNull(disp.currentSink())

        // 3. Cross-surface ownership, frame callbacks, recording finalization and scheduler ownership.
        val pipes = ArrayList<FakePipeline>()
        withRampScheduler { customScheduler ->
            createHost(pipelinesOut = pipes, rampScheduler = customScheduler).use { h ->
                var sid = -1
                h.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1.0f, active = true)) { _, id ->
                    sid = id!!
                }
                // Foreign surface 99L MUST receive NOT_FOUND across controls and recording.
                val foreignZoom = runCatching { h.setZoom(99L, sid, 2.0f) }.exceptionOrNull()
                assertTrue(foreignZoom is DirectException && foreignZoom.statusCode() == WireCodec.ModStatus.NOT_FOUND.code)
                val foreignClose = runCatching { h.closeSession(99L, sid) }.exceptionOrNull()
                assertTrue(foreignClose is DirectException && foreignClose.statusCode() == WireCodec.ModStatus.NOT_FOUND.code)
                var foreignRecStatus = 0
                h.startRecording(99L, 2L, sid, RecordingOptions(outputPath = "/tmp/foreign.mp4")) { st ->
                    foreignRecStatus = st
                }
                assertEquals(WireCodec.ModStatus.NOT_FOUND.code, foreignRecStatus)

                // Live setFrameCallback forwards to active pipeline after openSession.
                h.setFrameCallback(sid, CameraFrameCallback { _, _ -> })
                assertEquals(1, pipes.single().frameCallbackUpdates)

                // Autonomous finalize clears recordingActive so next startRecording is not wedged.
                var recSt = -1
                h.startRecording(42L, 3L, sid, RecordingOptions(outputPath = "/tmp/auto_fin1.mp4")) { recSt = it }
                assertEquals(WireCodec.ModStatus.OK.code, recSt)
                pipes.single().simulateAutonomousFinalize()
                recSt = -1
                h.startRecording(42L, 4L, sid, RecordingOptions(outputPath = "/tmp/auto_fin2.mp4")) { recSt = it }
                assertEquals(WireCodec.ModStatus.OK.code, recSt)

                // Immediate override, including cancellation before the first tick.
                h.rampZoom(42L, sid, 8f, 1f)
                h.setZoom(42L, sid, 2.5f)
                customScheduler.assertNoPendingRamp()
                assertEquals(2.5f, h.currentZoomOf(sid))
                assertEquals(2.5f, pipes.single().zoomHistory.last(), 0f)
            }
            // Caller-injected rampScheduler MUST NOT be shut down by host.close().
            assertFalse(customScheduler.isShutdown)
        }
    }
}
