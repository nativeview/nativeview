package io.github.nativeview.mediafit

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.Framing
import io.github.nativeview.hybrid.ImageFit
import io.github.nativeview.hybrid.ImagePlacement
import io.github.nativeview.hybrid.ImageSampling
import io.github.nativeview.hybrid.MatrixSamplingFlags
import io.github.nativeview.hybrid.MediaFitClient
import io.github.nativeview.hybrid.MediaFitDirectConstants
import io.github.nativeview.hybrid.ObjectPosition
import io.github.nativeview.hybrid.ResolvedSampling
import io.github.nativeview.hybrid.ScaledDimensions
import io.github.nativeview.hybrid.ViewBox
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private fun plainFraming(fit: ImageFit): Framing = Framing(
    fit = fit,
    position = ObjectPosition(0.5f, 0.5f),
    viewBox = ViewBox(0.0f, 0.0f, 1.0f, 1.0f),
)

/**
 * Wire-level [NvTransport] delegating to [MediaFitPlacement] so generated [MediaFitClient]
 * serialization is exercised even on CI runners without `NV_ANDROID_SHELL_LIB`.
 */
private class LocalMediaFitWireTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != MediaFitDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            MediaFitDirectConstants.METHOD_COMPUTE_SCALED_DIMENSIONS -> {
                val r = WireCodec.Reader(request)
                val natW = r.readU32()
                val natH = r.readU32()
                val maxEdge = r.readU32()
                r.requireEnd()
                val dims = MediaFitPlacement.computeScaledDimensions(natW, natH, maxEdge)
                WireCodec.Writer().apply {
                    ScaledDimensions(dims.width, dims.height).encodeWire(this)
                }.toByteArray()
            }
            MediaFitDirectConstants.METHOD_RESOLVE_SAMPLING_MODE -> {
                val r = WireCodec.Reader(request)
                val sampling = r.readU32()
                val isExact = r.readBool()
                val isMinifying = r.readBool()
                r.requireEnd()
                val resolved = MediaFitPlacement.resolveSamplingMode(sampling, isExact, isMinifying)
                WireCodec.Writer().apply { putU32(resolved.ordinal) }.toByteArray()
            }
            MediaFitDirectConstants.METHOD_PARSE_IMAGE_FIT -> {
                val raw = String(request, Charsets.UTF_8).trim().lowercase()
                val fit = when (raw) {
                    "cover" -> ImageFit.Cover
                    "contain" -> ImageFit.Contain
                    "fill", "stretch" -> ImageFit.Fill
                    "none", "center" -> ImageFit.None
                    "scale-down", "scaledown" -> ImageFit.ScaleDown
                    else -> null
                }
                WireCodec.Writer().apply {
                    if (fit == null) putBool(false) else { putBool(true); putU32(fit.rawValue) }
                }.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class MediaFitClientTest {
    @Test
    fun mediaFitClientWireCodecRoundTrips() {
        MediaFitClient(LocalMediaFitWireTransport()).use { client ->
            assertEquals(ScaledDimensions(512, 256), client.computeScaledDimensions(4000, 2000, 512))
            assertEquals(
                ResolvedSampling.Trilinear,
                client.resolveSamplingMode(ImageSampling.Auto, isExact = false, isMinifying = true),
            )
            assertEquals(ImageFit.ScaleDown, client.parseImageFit("  SCALE-DOWN "))
            assertNull(client.parseImageFit("bogus"))
        }
    }

    @Test
    fun mediaFitClientOverLiveJniNvTransportCallsRustDirectMediaFitEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_MEDIA_FIT_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_media_fit")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build media-fit` to run live JniNvTransport test",
        )

        MediaFitModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                MediaFitClient(tx).use { client ->
                    val cover: ImagePlacement? = client.computePlacement(
                        0f, 0f, 100f, 100f, 200f, 100f, plainFraming(ImageFit.Cover),
                    )
                    assertNotNull(cover)
                    assertEquals(50f, cover!!.srcX)
                    assertEquals(100f, cover.srcW)
                    assertEquals(100f, cover.dstW)

                    val crop = Framing(
                        fit = ImageFit.Contain,
                        position = ObjectPosition(0.5f, 0.0f),
                        viewBox = ViewBox(0.0f, 0.0f, 0.5f, 0.5f),
                    )
                    val cropped = client.computePlacement(0f, 0f, 100f, 100f, 200f, 100f, crop)
                    assertNotNull(cropped)
                    assertEquals(100f, cropped!!.srcW)
                    assertEquals(50f, cropped.srcH)
                    assertEquals(0f, cropped.dstY)
                    assertEquals(50f, cropped.dstH)

                    assertNull(client.computePlacement(0f, 0f, 0f, 100f, 200f, 100f, plainFraming(ImageFit.Cover)))

                    val scaled = client.computePlacementScaled(
                        0f, 0f, 100f, 100f, 400, 200, 200, 100, plainFraming(ImageFit.Cover),
                    )
                    assertNotNull(scaled)
                    assertEquals(50f, scaled!!.srcX)
                    assertEquals(100f, scaled.srcW)

                    assertEquals(ScaledDimensions(512, 256), client.computeScaledDimensions(4000, 2000, 512))
                    assertEquals(
                        ResolvedSampling.Trilinear,
                        client.resolveSamplingMode(ImageSampling.Auto, isExact = false, isMinifying = true),
                    )
                    val flags: MatrixSamplingFlags = client.computeMatrixSamplingFlags(
                        1f, 0f, 0f, 1f, 0f, 0f, 1f, 64f, 64f, 64f, 64f, true,
                    )
                    assertTrue(flags.isExact)
                    assertFalse(flags.isMinifying)

                    assertEquals(ImageFit.ScaleDown, client.parseImageFit("  SCALE-DOWN "))
                    assertNull(client.parseImageFit("unknown"))
                    assertEquals(ImageSampling.Nearest, client.parseImageSampling("pixelated"))
                    assertNull(client.parseImageSampling("bogus"))

                    assertThrows(Exception::class.java) {
                        tx.invokeSync(
                            MediaFitDirectConstants.SERVICE_ID,
                            MediaFitDirectConstants.METHOD_COMPUTE_PLACEMENT,
                            byteArrayOf(1, 2, 3),
                        )
                    }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
