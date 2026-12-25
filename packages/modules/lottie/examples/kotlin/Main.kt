package io.github.nativeview.examples.lottie

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LottieAssetInfo
import io.github.nativeview.hybrid.LottieClient
import io.github.nativeview.hybrid.LottieDirectConstants
import java.nio.ByteBuffer
import java.nio.ByteOrder

private class LocalLottieTransport : NvTransport {
    private val sampleAsset: ByteArray = run {
        val totalWords = 20 + 2 + 18
        val buf = ByteBuffer.allocate(totalWords * 4).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(0, 0x4E564C54) // NVLT magic
        buf.putInt(4, 2) // NVLT v2
        buf.putInt(8, 0x12345678) // hash_lo
        buf.putInt(12, 0) // hash_hi
        buf.putFloat(16, 120f) // width
        buf.putFloat(20, 120f) // height
        buf.putFloat(24, 60f) // fps
        buf.putFloat(28, 0f) // in_frame
        buf.putFloat(32, 60f) // out_frame
        buf.putInt(36, 1) // layer_count
        buf.putInt(56, 1) // comp_count
        buf.putInt(80, 0) // comp 0 layer_start
        buf.putInt(84, 1) // comp 0 layer_count
        val lb = 22 * 4
        buf.putInt(lb, 1) // SOLID
        buf.putInt(lb + 4, -1) // parent = NONE
        buf.putFloat(lb + 8, 0f)
        buf.putFloat(lb + 12, 60f)
        for (k in 5..9) buf.putInt(lb + k * 4, -1)
        buf.putInt(lb + 44, 0xFF22C55E.toInt())
        buf.putFloat(lb + 48, 120f)
        buf.putFloat(lb + 52, 120f)
        buf.putFloat(lb + 56, 1f)
        buf.putInt(lb + 68, -1) // matte_source = NONE
        buf.array()
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != LottieDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            LottieDirectConstants.METHOD_PARSE_JSON,
            LottieDirectConstants.METHOD_PARSE_JSON_BYTES,
            -> {
                if (request.isEmpty()) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty JSON")
                }
                sampleAsset
            }
            LottieDirectConstants.METHOD_INSPECT_ASSET -> {
                val info = LottieAssetInfo(
                    hashLo = 0x12345678,
                    hashHi = 0,
                    width = 120f,
                    height = 120f,
                    fps = 60f,
                    inFrame = 0f,
                    outFrame = 60f,
                    durationSecs = 1f,
                    layerCount = 1,
                    shapeCount = 0,
                    compCount = 1,
                    wordCount = sampleAsset.size / 4,
                )
                info.encodeWire(w)
                w.toByteArray()
            }
            LottieDirectConstants.METHOD_VALIDATE_ASSET -> {
                w.putBool(request.size >= 80)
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

fun main() {
    NvServiceRegistry.setDefaultTransport(LocalLottieTransport())

    // #region quickstart
    val json = """
        {
          "v": "5.9.0", "fr": 60, "ip": 0, "op": 60, "w": 120, "h": 120,
          "layers": [{ "ty": 1, "ind": 1, "ip": 0, "op": 60, "sw": 120, "sh": 120, "sc": "#22c55e" }]
        }
    """.trimIndent()

    val lottie = LottieClient()
    val assetBytes = lottie.parseJson(json)
    check(lottie.validateAsset(assetBytes))

    val info = lottie.inspectAsset(assetBytes)
    check(info.width == 120f && info.height == 120f && info.fps == 60f)
    // #endregion quickstart

    println("Kotlin LottieClient example passed (${assetBytes.size} B, ${info.durationSecs}s)")
}
