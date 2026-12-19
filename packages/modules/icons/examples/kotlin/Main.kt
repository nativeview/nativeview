package io.github.nativeview.icons.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.IconPackBuildInput
import io.github.nativeview.hybrid.IconPackInfo
import io.github.nativeview.hybrid.IconSourceEntry
import io.github.nativeview.hybrid.IconsClient
import io.github.nativeview.hybrid.IconsDirectConstants
import io.github.nativeview.hybrid.ResolvedIconData

/**
 * Minimal wire [NvTransport] so this example runs standalone on desktop JVM.
 * In a NativeView app, load `IconsModule` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalIconsTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            IconsDirectConstants.METHOD_CREATE_REGISTRY -> {
                w.putU64(1L)
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_DESTROY_REGISTRY -> ByteArray(0)
            IconsDirectConstants.METHOD_BUILD_PACK -> byteArrayOf('N'.code.toByte(), 'V'.code.toByte(), 'I'.code.toByte(), 'P'.code.toByte())
            IconsDirectConstants.METHOD_MOUNT_PACK -> {
                IconPackInfo("lucide", "ISC", "Lucide", "0.460.0", 2, true).encodeWire(w)
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_RESOLVE -> {
                w.putBool(true)
                ResolvedIconData(
                    fullId = "lucide:arrow-right",
                    width = 24f,
                    height = 24f,
                    flags = 1,
                    mirrorRtl = true,
                    multicolor = false,
                    svgWords = listOf(1, 2),
                    inlineSvg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"></svg>""",
                ).encodeWire(w)
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_SUGGEST -> {
                w.putU32(1)
                w.putStr("search")
                w.toByteArray()
            }
            IconsDirectConstants.METHOD_IS_DIRECTIONAL_NAME -> {
                val name = String(request, Charsets.UTF_8)
                w.putBool(name.endsWith("-right") || name.endsWith("-left"))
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
    NvServiceRegistry.setDefaultTransport(LocalIconsTransport())
    // #region quickstart
    IconsClient().use { icons ->
        val pack = icons.buildPack(
            IconPackBuildInput(
                prefix = "lucide",
                licenseSpdx = "ISC",
                includeNames = true,
                icons = listOf(
                    IconSourceEntry(
                        name = "arrow-right",
                        svgMarkup = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M5 12h14"/></svg>""",
                        flags = 1,
                    ),
                ),
            ),
        )

        icons.createRegistry().use { registry ->
            val mounted = icons.mountPack(registry, pack)
            check(mounted.prefix == "lucide")

            val resolved = icons.resolve(registry, "lucide:arrow-right", 24f, 24f, 0x38BDF8FF.toInt())
            check(resolved != null && resolved.mirrorRtl)

            val suggestions = icons.suggest(registry, "lucide", "serch", 3)
            check(suggestions.isNotEmpty())
            check(icons.isDirectionalName("arrow-right"))
            // #endregion quickstart
            println("Kotlin IconsClient example passed: ${resolved.fullId}")
        }
    }
}
