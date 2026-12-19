package io.github.nativeview.linking.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.AppClipOverlayPosition
import io.github.nativeview.hybrid.LinkingClient
import io.github.nativeview.hybrid.LinkingDirectConstants
import io.github.nativeview.hybrid.LinkingProvider

private class InMemoryLinkingProvider : LinkingProvider {
    val opened = mutableListOf<String>()
    val pending = ArrayDeque(listOf("nvdemo://welcome"))

    override fun openUrl(surfaceToken: Long, url: String) {
        opened.add(url)
    }
    override fun canOpenUrl(surfaceToken: Long, url: String): Boolean =
        url.startsWith("https://") || url.startsWith("nvdemo://")
    override fun takePendingUrl(surfaceToken: Long): String? = pending.removeFirstOrNull()
    override fun isAppClip(surfaceToken: Long): Boolean = false
    override fun presentAppClipOverlay(surfaceToken: Long, position: AppClipOverlayPosition) {
        throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "not iOS")
    }
    override fun dismissAppClipOverlay(surfaceToken: Long) {
        throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "not iOS")
    }
}

fun main() {
    val provider = InMemoryLinkingProvider()
    NvServiceRegistry.registerProvider(LinkingDirectConstants.SERVICE_ID, provider)

    // #region quickstart
    val linking = LinkingClient()

    val canOpen = linking.canOpenUrl("https://nativeview.dev/docs")
    linking.openUrl("https://nativeview.dev/docs")
    val pending = linking.takePendingUrl()
    // #endregion quickstart

    check(canOpen)
    check(pending == "nvdemo://welcome")
    check(provider.opened == listOf("https://nativeview.dev/docs"))
    println("Kotlin LinkingClient example passed: $pending")
}
