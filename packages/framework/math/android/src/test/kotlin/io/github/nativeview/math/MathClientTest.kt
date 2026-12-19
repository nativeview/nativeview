package io.github.nativeview.math

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.MathClient
import io.github.nativeview.hybrid.MathDiagnostic
import io.github.nativeview.hybrid.MathDiagnosticSeverity
import io.github.nativeview.hybrid.MathDirectConstants
import io.github.nativeview.hybrid.MathDisplayMode
import io.github.nativeview.hybrid.MathSvgConfig
import io.github.nativeview.hybrid.RenderedMathSvg
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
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

/**
 * Wire-level [NvTransport] exercising [MathClient]'s generated binary wire encoding/decoding
 * even on CI runners without `NV_ANDROID_SHELL_LIB`.
 */
private class LoopbackMathWireTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != MathDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            MathDirectConstants.METHOD_TEX_TO_SVG -> {
                val r = WireCodec.Reader(request)
                val tex = r.readStr()
                val cfg = MathSvgConfig.decodeWire(r)
                r.requireEnd()
                val svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>$tex</title></svg>"
                val out = RenderedMathSvg(
                    svg = svg,
                    width = cfg.fontSize * 4f + cfg.padding * 2f,
                    height = cfg.fontSize * 1.5f + cfg.padding * 2f,
                    baseline = cfg.fontSize + cfg.padding,
                    spoken = "equation $tex",
                    diagnostics = emptyList(),
                )
                WireCodec.Writer().apply { out.encodeWire(this) }.toByteArray()
            }
            MathDirectConstants.METHOD_TEX_TO_SPOKEN_TEXT -> {
                val tex = String(request, Charsets.UTF_8)
                "spoken: $tex".toByteArray(Charsets.UTF_8)
            }
            MathDirectConstants.METHOD_VALIDATE_TEX -> {
                val tex = String(request, Charsets.UTF_8)
                val diags = if (tex.count { it == '{' } != tex.count { it == '}' }) {
                    listOf(MathDiagnostic(MathDiagnosticSeverity.Error, tex.length, "unbalanced brace"))
                } else {
                    emptyList()
                }
                WireCodec.Writer().apply {
                    putU32(diags.size)
                    for (d in diags) d.encodeWire(this)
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

class MathClientTest {
    @Test
    fun mathClientWireCodecRoundTrips() {
        MathClient(LoopbackMathWireTransport()).use { client ->
            val cfg = MathSvgConfig(MathDisplayMode.Display, 20f, "#1e293b", 4f)
            val rendered = client.texToSvg("x^2 + 1", cfg)
            assertTrue(rendered.svg.startsWith("<svg "))
            assertEquals(88f, rendered.width)
            assertTrue(rendered.diagnostics.isEmpty())

            assertEquals("spoken: x + y", client.texToSpokenText("x + y"))
            assertTrue(client.validateTex("x^2").isEmpty())
            val bad = client.validateTex("\\frac{1")
            assertEquals(1, bad.size)
            assertEquals(MathDiagnosticSeverity.Error, bad[0].severity)
        }
    }

    @Test
    fun mathClientOverLiveJniNvTransportCallsRustDirectMathEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_MATH_LIB")
            ?: System.getenv("NV_MATH_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_math")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build math` to run live JniNvTransport test",
        )

        MathModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                MathClient(tx).use { client ->
                    val cfg = MathSvgConfig(MathDisplayMode.Display, 20f, "#1e293b", 4f)
                    val rendered = client.texToSvg("""x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}""", cfg)
                    assertTrue(rendered.svg.startsWith("<svg "))
                    assertTrue(rendered.svg.endsWith("</svg>"))
                    assertTrue(rendered.width > 0f && rendered.height > 0f && rendered.baseline > 0f)
                    assertTrue(rendered.spoken.contains("square root of"))
                    assertTrue(rendered.diagnostics.isEmpty())

                    val spoken = client.texToSpokenText("""e^{i\pi} + 1 = 0""")
                    assertTrue(spoken.contains("pi"))

                    assertTrue(client.validateTex("""\sum_{i=1}^{n} i^2""").isEmpty())
                    assertFalse(client.validateTex("""\frac{1""").isEmpty())

                    assertThrows(Exception::class.java) {
                        tx.invokeSync(
                            MathDirectConstants.SERVICE_ID,
                            MathDirectConstants.METHOD_TEX_TO_SVG,
                            byteArrayOf(-1, -1),
                        )
                    }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
