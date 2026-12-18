package io.github.nativeview.systemenv.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.SystemEnvClient
import io.github.nativeview.hybrid.SystemEnvDirectConstants
import io.github.nativeview.hybrid.SystemEnvThemeChangedEvent
import io.github.nativeview.hybrid.TextDirection
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

/**
 * Minimal standalone `NvTransport` so this example runs on desktop JVM without Android resources.
 * On Android, pass `AndroidSystemEnvHost(context)` or `JniNvTransport(runtimeHandle)`.
 */
private class ExampleSystemEnvTransport : NvTransport {
    var theme = RawThemeSnapshot(
        colorScheme = RawColorScheme.Dark,
        contrast = RawContrastLevel.Standard,
        accentRgba = 0x007AFFFF,
        fontScaleX1000 = 1000,
        scaleFactorX100 = 200,
    )
    var locale = LocaleSnapshot(
        tag = "en-US",
        language = "en",
        region = "US",
        textDirection = TextDirection.Ltr,
        uses24hClock = false,
        timezone = "UTC",
    )
    private var listener: NvTransport.EventListener? = null

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        when (methodId) {
            SystemEnvDirectConstants.METHOD_GET_THEME -> theme.encodeWire(w)
            SystemEnvDirectConstants.METHOD_GET_LOCALE -> locale.encodeWire(w)
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown")
        }
        return w.toByteArray()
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
    ): NvTransport.EventSubscription {
        this.listener = listener
        return NvTransport.EventSubscription { this.listener = null }
    }

    fun pushTheme(next: RawThemeSnapshot) {
        theme = next
        val w = WireCodec.Writer()
        SystemEnvThemeChangedEvent(next).encodeWire(w)
        listener?.onEvent(
            SystemEnvDirectConstants.EVENT_THEME_CHANGED,
            NvAbi.DIRECT_EVENT_FLAG_RETAINED,
            w.toByteArray(),
        )
    }
}

fun main() = runBlocking {
    val transport = ExampleSystemEnvTransport()
    NvServiceRegistry.setDefaultTransport(transport)

    // #region quickstart
    val sys = SystemEnvClient()

    val theme = sys.getTheme()
    val locale = sys.getLocale()

    val seen = mutableListOf<RawColorScheme>()
    val job = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
        sys.themeChanged.collect { event ->
            seen.add(event.snapshot.colorScheme)
        }
    }
    // #endregion quickstart

    check(theme.colorScheme == RawColorScheme.Dark)
    check(locale.tag == "en-US")
    transport.pushTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Light, fontScaleX1000 = 1250, scaleFactorX100 = 200))
    job.cancel()
    job.join()

    // Unsubscribed on coroutine cancellation (`awaitClose { sub.close() }`).
    transport.pushTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Dark))

    check(seen == listOf(RawColorScheme.Light))
    println("Kotlin SystemEnvClient example passed: locale=${locale.tag}")
}
