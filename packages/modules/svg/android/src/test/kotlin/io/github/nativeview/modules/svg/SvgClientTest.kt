package io.github.nativeview.modules.svg

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SvgClient
import io.github.nativeview.hybrid.SvgDirectConstants
import io.github.nativeview.hybrid.SvgPictureInfo
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets

private class FakeSvgTransport(private val compiledBytes: ByteArray) : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != SvgDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            SvgDirectConstants.METHOD_PARSE_MARKUP,
            SvgDirectConstants.METHOD_PARSE_MARKUP_BYTES -> {
                val src = String(request, StandardCharsets.UTF_8)
                if (!src.contains("<svg")) {
                    throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "invalid svg markup")
                }
                compiledBytes
            }
            SvgDirectConstants.METHOD_INSPECT_PICTURE -> {
                if (NvSvgPicture.validate(request) != null) {
                    throw DirectException(WireCodec.ModStatus.CODEC.code, "invalid picture bytes")
                }
                val buf = ByteBuffer.wrap(request).order(ByteOrder.LITTLE_ENDIAN)
                val opCount = buf.getInt(0)
                val hashLo = buf.getInt(4)
                val hashHi = buf.getInt(8)
                val vbX = buf.getFloat(12)
                val vbY = buf.getFloat(16)
                val vbW = buf.getFloat(20)
                val vbH = buf.getFloat(24)
                val info = SvgPictureInfo(
                    viewBoxX = vbX,
                    viewBoxY = vbY,
                    viewBoxW = vbW,
                    viewBoxH = vbH,
                    opCount = opCount,
                    wordCount = request.size / 4,
                    hashLo = hashLo,
                    hashHi = hashHi,
                )
                val w = WireCodec.Writer()
                info.encodeWire(w)
                w.toByteArray()
            }
            SvgDirectConstants.METHOD_VALIDATE_PICTURE -> {
                val valid = NvSvgPicture.validate(request) == null
                val w = WireCodec.Writer()
                w.putBool(valid)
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

class SvgClientTest {
    @Test
    fun roundtripsParseInspectAndValidate() {
        val compiled = SvgFixture.picture
        SvgClient(FakeSvgTransport(compiled)).use { client ->
            val fromStr = client.parseMarkup("<svg viewBox=\"0 0 24 24\"></svg>")
            assertArrayEquals(compiled, fromStr)

            val fromBytes = client.parseMarkupBytes("<svg viewBox=\"0 0 24 24\"></svg>".toByteArray())
            assertArrayEquals(compiled, fromBytes)

            assertTrue(client.validatePicture(compiled))
            assertFalse(client.validatePicture(ByteArray(4)))

            val info = client.inspectPicture(compiled)
            assertTrue(info.viewBoxW > 0f && info.viewBoxH > 0f)
            assertTrue(info.opCount > 0)
            assertEquals(compiled.size / 4, info.wordCount)
            assertTrue(info.hashLo != 0 || info.hashHi != 0)
        }
    }

    @Test
    fun invalidInputsThrowDirectException() {
        val compiled = SvgFixture.picture
        SvgClient(FakeSvgTransport(compiled)).use { client ->
            val err1 = assertThrows(DirectException::class.java) {
                client.parseMarkup("<not-svg/>")
            }
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, err1.statusCode())

            val err2 = assertThrows(DirectException::class.java) {
                client.inspectPicture(ByteArray(12))
            }
            assertEquals(WireCodec.ModStatus.CODEC.code, err2.statusCode())
        }
    }
}
