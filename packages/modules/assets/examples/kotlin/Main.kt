package io.github.nativeview.assets.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.AssetPayload
import io.github.nativeview.hybrid.AssetSourceConfig
import io.github.nativeview.hybrid.AssetsClient
import io.github.nativeview.hybrid.AssetsDirectConstants
import kotlinx.coroutines.runBlocking

/**
 * Minimal wire [NvTransport] so this example compiles and runs standalone on desktop JVM.
 * In a NativeView app, load `AssetsModule` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalAssetsTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            AssetsDirectConstants.METHOD_OPEN_SOURCE -> {
                w.putU64(1L)
                w.toByteArray()
            }
            AssetsDirectConstants.METHOD_CLOSE_SOURCE -> ByteArray(0)
            AssetsDirectConstants.METHOD_LOAD -> {
                AssetPayload("nativeview".toByteArray(), "text/plain").encodeWire(w)
                w.toByteArray()
            }
            AssetsDirectConstants.METHOD_ASSET_WEB_URL -> {
                byteArrayOf(1) + "assets/icons/a%20b.png".toByteArray()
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
        val w = WireCodec.Writer()
        AssetPayload("nativeview".toByteArray(), "text/plain").encodeWire(w)
        onComplete.onComplete(0, w.toByteArray())
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() = runBlocking {
    NvServiceRegistry.setDefaultTransport(LocalAssetsTransport())
    val bundleDir = "/tmp/nv-assets-example"
    // #region quickstart
    AssetsClient().use { assets ->
        assets.openSource(AssetSourceConfig(rootDir = bundleDir)).use { source ->
            val payload = assets.load(source, "asset://icons/logo.txt", 0)
            check(payload.mimeHint == "text/plain")

            val asyncPayload = assets.loadAsync(source, "asset://icons/logo.txt", 0)
            check(asyncPayload.bytes.contentEquals(payload.bytes))

            val webUrl = assets.assetWebUrl("asset://icons/a b.png", null)
            check(webUrl == "assets/icons/a%20b.png")
            // #endregion quickstart
            println("Kotlin AssetsClient example passed: $webUrl")
        }
    }
}
