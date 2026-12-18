package io.github.nativeview.systemenv

import android.content.Context
import android.content.res.Configuration
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.SystemEnvClient
import io.github.nativeview.hybrid.SystemEnvDirectConstants
import io.github.nativeview.hybrid.SystemEnvLocaleChangedEvent
import io.github.nativeview.hybrid.SystemEnvThemeChangedEvent
import io.github.nativeview.hybrid.TextDirection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

private class StopCollect : RuntimeException()

/** In-memory `NvTransport` mirroring `JniNvTransport` retained-event caching and multi-subscriber fan-out. */
private class MemorySystemEnvTransport : NvTransport {
    var theme: RawThemeSnapshot = RawThemeSnapshot(
        colorScheme = RawColorScheme.Dark,
        contrast = RawContrastLevel.High,
        reducedMotion = true,
        reducedTransparency = false,
        accentRgba = 0x007AFFFF,
        fontScaleX1000 = 1250,
        scaleFactorX100 = 200,
    )
    var locale: LocaleSnapshot = LocaleSnapshot(
        tag = "fr-FR",
        language = "fr",
        region = "FR",
        textDirection = TextDirection.Ltr,
        uses24hClock = true,
        timezone = "Europe/Paris",
    )

    private data class Sub(val serviceId: Int, val listener: NvTransport.EventListener)
    private data class Retained(val eventId: Int, val flags: Int, val payload: ByteArray)

    private val subs = CopyOnWriteArrayList<Sub>()
    private val retained = mutableMapOf<Int, Retained>()
    val unsubscribeCount = AtomicInteger(0)

    val activeSubscribers: Int get() = subs.size

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != SystemEnvDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        when (methodId) {
            SystemEnvDirectConstants.METHOD_GET_THEME -> theme.encodeWire(w)
            SystemEnvDirectConstants.METHOD_GET_LOCALE -> locale.encodeWire(w)
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
        return w.toByteArray()
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), null)
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        val entry = Sub(serviceId, listener)
        subs.add(entry)
        if (serviceId == SystemEnvDirectConstants.SERVICE_ID) {
            for (ev in retained.values.toList()) {
                listener.onEvent(ev.eventId, ev.flags, ev.payload)
            }
        }
        return NvTransport.EventSubscription {
            if (subs.remove(entry)) {
                unsubscribeCount.incrementAndGet()
            }
        }
    }

    fun emitRaw(eventId: Int, flags: Int, payload: ByteArray) {
        if ((flags and NvAbi.DIRECT_EVENT_FLAG_RETAINED) != 0) {
            retained[eventId] = Retained(eventId, flags, payload.copyOf())
        }
        for (s in subs) {
            if (s.serviceId == SystemEnvDirectConstants.SERVICE_ID) {
                s.listener.onEvent(eventId, flags, payload)
            }
        }
    }

    fun emitTheme(snap: RawThemeSnapshot, retainedFlag: Boolean = true) {
        val w = WireCodec.Writer()
        SystemEnvThemeChangedEvent(snap).encodeWire(w)
        emitRaw(
            SystemEnvDirectConstants.EVENT_THEME_CHANGED,
            if (retainedFlag) NvAbi.DIRECT_EVENT_FLAG_RETAINED else 0,
            w.toByteArray(),
        )
    }

    fun emitLocale(loc: LocaleSnapshot, retainedFlag: Boolean = true) {
        val w = WireCodec.Writer()
        SystemEnvLocaleChangedEvent(loc).encodeWire(w)
        emitRaw(
            SystemEnvDirectConstants.EVENT_LOCALE_CHANGED,
            if (retainedFlag) NvAbi.DIRECT_EVENT_FLAG_RETAINED else 0,
            w.toByteArray(),
        )
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class SystemEnvClientTest {
    @Test
    fun inProcessClientReadsAndroidConfigurationDirectly() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidSystemEnvHost(ctx)
        val client = SystemEnvClient(host)

        val theme = client.getTheme()
        assertTrue(theme.fontScaleX1000 in 500..3500)
        assertTrue(theme.scaleFactorX100 in 50..800)

        val locale = client.getLocale()
        assertTrue(locale.language.isNotEmpty())
        assertTrue(locale.timezone.isNotEmpty())

        // Verify Result wrapper succeeds cleanly.
        assertTrue(client.getThemeResult().isSuccess)
        assertTrue(client.getLocaleResult().isSuccess)

        // Verify AndroidSystemEnvHost emits updated theme snapshots on Configuration night toggle.
        val emitted = mutableListOf<RawThemeSnapshot>()
        val observingHost = AndroidSystemEnvHost(
            context = ctx,
            themeEmitter = { _, snap -> emitted.add(snap); 0 },
        )
        val darkCfg = Configuration(ctx.resources.configuration).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        }
        assertEquals(0, observingHost.onConfigurationChanged(darkCfg))
        assertEquals(RawColorScheme.Dark, emitted.last().colorScheme)

        // Verify in-process client with optional event transport delivers both direct reads and events.
        val tx = MemorySystemEnvTransport()
        val hybridClient = SystemEnvClient(host, events = tx)
        assertTrue(hybridClient.getTheme().fontScaleX1000 in 500..3500)
        val hybridEvents = mutableListOf<RawColorScheme>()
        val sub = hybridClient.themeChangedEvents().subscribe { hybridEvents.add(it.snapshot.colorScheme) }
        tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Dark, fontScaleX1000 = 1100))
        assertEquals(listOf(RawColorScheme.Dark), hybridEvents)
        sub.close()
    }

    @Test
    fun eventFlowSupportsMultiSubscriberRetainedReplayUnsubscribeAndMalformedResilience() {
        val tx = MemorySystemEnvTransport()
        val client = SystemEnvClient(tx)

        assertEquals(RawColorScheme.Dark, client.getTheme().colorScheme)
        assertEquals("fr-FR", client.getLocale().tag)

        // Seed retained snapshot before subscribing.
        val seeded = RawThemeSnapshot(colorScheme = RawColorScheme.Dark, fontScaleX1000 = 1100, scaleFactorX100 = 200)
        tx.emitTheme(seeded)

        val seenA = mutableListOf<RawThemeSnapshot>()
        val seenB = mutableListOf<RawThemeSnapshot>()
        val seenLocales = mutableListOf<LocaleSnapshot>()

        val subA = client.themeChangedEvents().subscribe { seenA.add(it.snapshot) }
        val subB = client.themeChangedEvents().subscribe { seenB.add(it.snapshot) }
        val subLoc = client.localeChangedEvents().subscribe { seenLocales.add(it.locale) }

        // Both subscribers receive the retained snapshot immediately.
        assertEquals(1, seenA.size)
        assertEquals(1, seenB.size)
        assertEquals(1100, seenA[0].fontScaleX1000)
        assertEquals(3, tx.activeSubscribers)

        // Malformed payload is ignored without throwing or affecting sibling subscribers.
        tx.emitRaw(SystemEnvDirectConstants.EVENT_THEME_CHANGED, 0, byteArrayOf(99, 0))

        val light = RawThemeSnapshot(colorScheme = RawColorScheme.Light, fontScaleX1000 = 1200, scaleFactorX100 = 200)
        val ar = LocaleSnapshot(tag = "ar-EG", language = "ar", region = "EG", textDirection = TextDirection.Rtl, uses24hClock = true, timezone = "Africa/Cairo")
        tx.emitTheme(light)
        tx.emitLocale(ar)

        assertEquals(listOf(RawColorScheme.Dark, RawColorScheme.Light), seenA.map { it.colorScheme })
        assertEquals(listOf(RawColorScheme.Dark, RawColorScheme.Light), seenB.map { it.colorScheme })
        assertEquals(listOf("ar-EG"), seenLocales.map { it.tag })

        // Unsubscribing A stops A while B keeps receiving events.
        subA.close()
        assertEquals(2, tx.activeSubscribers)
        tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Unspecified, fontScaleX1000 = 1300, scaleFactorX100 = 200))
        assertEquals(2, seenA.size)
        assertEquals(3, seenB.size)

        subB.close()
        subLoc.close()
        assertEquals(0, tx.activeSubscribers)
        assertEquals(3, tx.unsubscribeCount.get())
    }

    @Test
    fun eventFlowCollectSupportsBoundedDropOldestBufferingAndCleanupOnExit() {
        val tx = MemorySystemEnvTransport()
        val client = SystemEnvClient(tx)

        // Start collecting a bounded(2) flow; the coroutine suspends waiting for the first item.
        val collected = mutableListOf<Int>()
        var collectFinished: Result<Unit>? = null
        val flow = client.themeChangedEvents().buffered(2)

        // Gate the collector on item #1 so we can burst 4 more events while collector is paused.
        var resumeCollector: Continuation<Unit>? = null
        val block: suspend () -> Unit = {
            try {
                flow.collect { ev ->
                    collected.add(ev.snapshot.fontScaleX1000)
                    if (collected.size == 1) {
                        kotlin.coroutines.suspendCoroutine<Unit> { c -> resumeCollector = c }
                    } else if (collected.size == 3) {
                        throw StopCollect()
                    }
                }
            } catch (_: StopCollect) {
                // Clean exit from collect must run `finally { sub.close() }`.
            }
        }
        block.startCoroutine(object : Continuation<Unit> {
            override val context = EmptyCoroutineContext
            override fun resumeWith(result: Result<Unit>) {
                collectFinished = result
            }
        })

        assertEquals(1, tx.activeSubscribers)
        // Event 1 enters collector and pauses at `resumeCollector`.
        tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Light, fontScaleX1000 = 1100), retainedFlag = false)
        assertEquals(listOf(1100), collected)

        // Burst 4 events while collector is suspended -> bounded(2) keeps only the newest 2 (1400, 1500).
        for (scale in listOf(1200, 1300, 1400, 1500)) {
            tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Dark, fontScaleX1000 = scale), retainedFlag = false)
        }
        requireNotNull(resumeCollector).resumeWith(Result.success(Unit))

        assertTrue(collectFinished?.isSuccess == true)
        assertEquals(listOf(1100, 1400, 1500), collected)
        // Subscription must be closed by `finally` when `collect` exits.
        assertEquals(0, tx.activeSubscribers)
        assertFalse(tx.unsubscribeCount.get() == 0)
    }
}
