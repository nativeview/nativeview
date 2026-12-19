package io.github.nativeview.camera.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraClient
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDirectConstants
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import kotlinx.coroutines.runBlocking

/**
 * Minimal standalone wire [NvTransport] for desktop JVM execution.
 * On Android, pass `AndroidCameraHost(context)` directly to `CameraClient(host)`.
 */
private class DemoCameraTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray = when (methodId) {
        CameraDirectConstants.METHOD_CAPABILITIES -> WireCodec.Writer().also {
            CameraCapabilities(hasCamera = true, supportsPhoto = true, maxConcurrentSessions = 1).encodeWire(it)
        }.toByteArray()
        CameraDirectConstants.METHOD_LIST_DEVICES -> WireCodec.Writer().also { w ->
            w.putU32(1)
            CameraDeviceInfo(
                id = "back-wide",
                name = "Back Wide",
                position = CameraPosition.Back,
                lensKind = CameraLensKind.Wide,
                minZoom = 1f,
                maxZoom = 8f,
                neutralZoom = 1f,
            ).encodeWire(w)
        }.toByteArray()
        CameraDirectConstants.METHOD_CLOSE_SESSION -> ByteArray(0)
        else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unsupported")
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        val reply = when (methodId) {
            CameraDirectConstants.METHOD_OPEN_SESSION -> WireCodec.Writer().apply { putU32(1) }.toByteArray()
            CameraDirectConstants.METHOD_TAKE_PHOTO -> WireCodec.Writer().also {
                CapturedPhoto(filePath = "/tmp/demo.jpg", width = 1920, height = 1080).encodeWire(it)
            }.toByteArray()
            else -> invokeSync(serviceId, methodId, request)
        }
        onComplete.onComplete(0, reply)
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    NvServiceRegistry.setDefaultTransport(DemoCameraTransport())
    // #region quickstart
    val (caps, devices, photo) = runBlocking {
        CameraClient().use { camera ->
            val caps = camera.capabilities()
            val devices = camera.listDevices()

            val sid = camera.openSession(
                CameraSessionConfig(
                    deviceId = devices.first().id,
                    position = CameraPosition.Back,
                    lensKind = CameraLensKind.Wide,
                    enablePhoto = true,
                    active = true,
                ),
            )
            val photo = camera.takePhoto(sid, PhotoCaptureOptions())
            camera.closeSession(sid)
            Triple(caps, devices, photo)
        }
    }
    // #endregion quickstart

    check(caps.hasCamera && devices.isNotEmpty())
    check(photo.width == 1920)
    println("Kotlin CameraClient example passed: ${devices.first().name} ${photo.width}x${photo.height}")
}
