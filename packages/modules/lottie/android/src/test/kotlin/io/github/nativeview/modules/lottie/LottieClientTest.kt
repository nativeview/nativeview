package io.github.nativeview.modules.lottie

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LottieAssetInfo
import io.github.nativeview.hybrid.LottieClient
import io.github.nativeview.hybrid.LottieDirectConstants
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

private class LocalLottieWireTransport : NvTransport {
    private val asset = ByteArray(64) { i -> (i and 0xFF).toByte() }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != LottieDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            LottieDirectConstants.METHOD_PARSE_JSON,
            LottieDirectConstants.METHOD_PARSE_JSON_BYTES,
            -> asset
            LottieDirectConstants.METHOD_INSPECT_ASSET -> {
                LottieAssetInfo(
                    hashLo = 0x11223344,
                    hashHi = 0x55667788,
                    width = 120f,
                    height = 120f,
                    fps = 60f,
                    inFrame = 0f,
                    outFrame = 60f,
                    durationSecs = 1f,
                    layerCount = 1,
                    shapeCount = 2,
                    compCount = 1,
                    wordCount = 16,
                ).encodeWire(w)
                w.toByteArray()
            }
            LottieDirectConstants.METHOD_VALIDATE_ASSET -> {
                w.putBool(request.size >= 64)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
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

class LottieClientTest {
    @Test
    fun lottieClientWireRoundTripOverNvTransport() {
        LottieClient(LocalLottieWireTransport()).use { client ->
            val bytes = client.parseJson("""{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":120,"h":120,"layers":[]}""")
            assertEquals(64, bytes.size)
            assertTrue(client.validateAsset(bytes))
            assertFalse(client.validateAsset(ByteArray(4)))

            val bytesFromUtf8 = client.parseJsonBytes("""{"v":"5.9.0"}""".toByteArray(Charsets.UTF_8))
            assertEquals(64, bytesFromUtf8.size)

            val info = client.inspectAsset(bytes)
            assertEquals(120f, info.width)
            assertEquals(120f, info.height)
            assertEquals(60f, info.fps)
            assertEquals(1, info.compCount)
            assertEquals(2, info.shapeCount)
        }
    }
}
