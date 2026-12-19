package io.github.nativeview.math.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.MathClient
import io.github.nativeview.hybrid.MathDirectConstants
import io.github.nativeview.hybrid.MathDisplayMode
import io.github.nativeview.hybrid.MathSvgConfig
import io.github.nativeview.hybrid.RenderedMathSvg

/**
 * Minimal wire [NvTransport] for standalone desktop JVM execution.
 * In an Android app, load `MathModule.load()` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalMathTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != MathDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            MathDirectConstants.METHOD_TEX_TO_SVG -> {
                val r = WireCodec.Reader(request)
                r.readStr()
                val cfg = MathSvgConfig.decodeWire(r)
                r.requireEnd()
                val out = RenderedMathSvg(
                    svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>quadratic</title></svg>",
                    width = cfg.fontSize * 6f + cfg.padding * 2f,
                    height = cfg.fontSize * 2f + cfg.padding * 2f,
                    baseline = cfg.fontSize * 1.2f + cfg.padding,
                    spoken = "x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a",
                    diagnostics = emptyList(),
                )
                WireCodec.Writer().apply { out.encodeWire(this) }.toByteArray()
            }
            MathDirectConstants.METHOD_TEX_TO_SPOKEN_TEXT -> {
                "x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a"
                    .toByteArray(Charsets.UTF_8)
            }
            MathDirectConstants.METHOD_VALIDATE_TEX -> {
                WireCodec.Writer().apply { putU32(0) }.toByteArray()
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
    NvServiceRegistry.setDefaultTransport(LocalMathTransport())

    // #region quickstart
    MathClient().use { math ->
        val tex = """x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"""
        val diagnostics = math.validateTex(tex)
        check(diagnostics.isEmpty())

        val config = MathSvgConfig(
            display = MathDisplayMode.Display,
            fontSize = 20.0f,
            color = "#1e293b",
            padding = 4.0f,
        )
        val rendered = math.texToSvg(tex, config)
        check(rendered.svg.startsWith("<svg "))
        check(rendered.width > 0f && rendered.height > 0f)

        val spoken = math.texToSpokenText(tex)
        check(spoken.contains("square root of"))
        println("Kotlin MathClient example passed: ${rendered.width}x${rendered.height}")
    }
    // #endregion quickstart
}
