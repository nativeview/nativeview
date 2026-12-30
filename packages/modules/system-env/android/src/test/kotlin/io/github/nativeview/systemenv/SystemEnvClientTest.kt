package io.github.nativeview.systemenv

import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.Looper
import android.provider.Settings
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvLocalEventHub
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
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowUIModeManager
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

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
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        when (methodId) {
            SystemEnvDirectConstants.METHOD_GET_THEME -> theme.encodeWire(w)
            SystemEnvDirectConstants.METHOD_GET_LOCALE -> locale.encodeWire(w)
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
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
        } catch (e: DirectException) {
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
    @Config(sdk = [24, 34])
    fun highContrastTextIsPartOfTheSystemTheme() {
        val context: Context = ApplicationProvider.getApplicationContext()
        val client = SystemEnvClient(AndroidSystemEnvHost(context))
        val key = "high_text_contrast_enabled"
        Settings.Secure.putInt(context.contentResolver, key, 1)
        assertEquals(RawContrastLevel.High, client.getTheme().contrast)
        Settings.Secure.putInt(context.contentResolver, key, 0)
        assertEquals(RawContrastLevel.Standard, client.getTheme().contrast)
    }

    @Implements(UiModeManager::class, minSdk = 34)
    class ColourPreference : ShadowUIModeManager() {
        var value = 0f
        @Implementation fun getContrast() = value
    }

    @Test
    @Config(sdk = [34], shadows = [ColourPreference::class])
    fun systemThemeCombinesColourAndTextContrastAtTheThreshold() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val colour = Shadow.extract<ColourPreference>(ctx.getSystemService(UiModeManager::class.java))
        val client = SystemEnvClient(AndroidSystemEnvHost(ctx))
        colour.value = 0.49f
        assertEquals(RawContrastLevel.Standard, client.getTheme().contrast)
        colour.value = 0.5f
        assertEquals(RawContrastLevel.High, client.getTheme().contrast)
        Settings.Secure.putInt(ctx.contentResolver, "high_text_contrast_enabled", 1)
        colour.value = -1f
        assertEquals(RawContrastLevel.High, client.getTheme().contrast)
    }

    @Test
    fun concurrentSinkAndHubTransitionsOwnExactlyOneContrastSubscription() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val resolver = shadowOf(ctx.contentResolver)
        val uri = Settings.Secure.getUriFor("high_text_contrast_enabled")
        fun observers() = resolver.getContentObservers(uri).size
        val before = observers()
        val host = AndroidSystemEnvHost(ctx)
        val hub = NvLocalEventHub()
        val workers = Executors.newFixedThreadPool(8)
        fun concurrently(action: (Int) -> Unit) {
            val start = CyclicBarrier(8)
            val tasks = List(8) { i ->
                workers.submit {
                    start.await()
                    action(i)
                }
            }
            tasks.forEach { it.get() }
        }
        try {
            repeat(8) {
                concurrently { if (it % 2 == 0) host.attachLocalEventHub(hub) else host.attachEventSink(1L) }
                assertEquals(before + 1, observers())
                concurrently { if (it % 2 == 0) host.attachLocalEventHub(null) else host.detachEventSink() }
                assertEquals(before, observers())
            }
        } finally {
            workers.shutdownNow()
            host.detachEventSink()
            host.attachLocalEventHub(null)
        }
    }

    @Test
    fun contrastSubscriptionEndsWithTheLastEventSinkAndDropsQueuedChanges() {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val resolver = ctx.contentResolver
        val key = "high_text_contrast_enabled"
        val uri = Settings.Secure.getUriFor(key)
        fun observers() = shadowOf(resolver).getContentObservers(uri).size
        val before = observers()
        val themes = mutableListOf<RawContrastLevel>()
        val host = AndroidSystemEnvHost(ctx, themeEmitter = { _, theme -> themes.add(theme.contrast); 0 })
        host.attachLocalEventHub(NvLocalEventHub())
        host.attachEventSink(1L)
        assertEquals(before + 1, observers())
        host.detachEventSink()
        assertEquals(before + 1, observers())
        Settings.Secure.putInt(resolver, key, 1)
        resolver.notifyChange(uri, null)
        host.attachLocalEventHub(null)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(before, observers())
        assertTrue(themes.isEmpty())
    }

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

        // Verify in-process client with optional event transport delivers both direct reads and Flow events.
        runBlocking {
            val tx = MemorySystemEnvTransport()
            val hybridClient = SystemEnvClient(host, events = tx)
            assertTrue(hybridClient.getTheme().fontScaleX1000 in 500..3500)
            val hybridEvents = mutableListOf<RawColorScheme>()
            val job = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                hybridClient.themeChanged.collect { hybridEvents.add(it.snapshot.colorScheme) }
            }
            tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Dark, fontScaleX1000 = 1100))
            assertEquals(listOf(RawColorScheme.Dark), hybridEvents)
            job.cancel()
            job.join()
        }
    }

    @Test
    fun flowSupportsMultiSubscriberRetainedReplayUnsubscribeAndMalformedResilience() = runBlocking {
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

        val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.themeChanged.collect { seenA.add(it.snapshot) }
        }
        val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.themeChanged.collect { seenB.add(it.snapshot) }
        }
        val jobLoc = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.localeChanged.collect { seenLocales.add(it.locale) }
        }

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

        // Cancelling A stops A while B keeps receiving events.
        jobA.cancel()
        jobA.join()
        assertEquals(2, tx.activeSubscribers)
        tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Unspecified, fontScaleX1000 = 1300, scaleFactorX100 = 200))
        assertEquals(2, seenA.size)
        assertEquals(3, seenB.size)

        jobB.cancel()
        jobLoc.cancel()
        jobB.join()
        jobLoc.join()
        assertEquals(0, tx.activeSubscribers)
        assertEquals(3, tx.unsubscribeCount.get())
    }

    @Test
    fun flowSupportsBoundedDropOldestBufferingAndCleanupOnCancellation() = runBlocking {
        val tx = MemorySystemEnvTransport()
        val client = SystemEnvClient(tx)

        val collected = mutableListOf<Int>()
        val gate = CompletableDeferred<Unit>()
        val job = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.themeChanged
                .buffer(capacity = 2, onBufferOverflow = BufferOverflow.DROP_OLDEST)
                .take(3)
                .collect { ev ->
                    collected.add(ev.snapshot.fontScaleX1000)
                    if (collected.size == 1) {
                        gate.await()
                    }
                }
        }

        assertEquals(1, tx.activeSubscribers)
        // Event 1 enters collector and pauses at `gate.await()`.
        tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Light, fontScaleX1000 = 1100), retainedFlag = false)
        assertEquals(listOf(1100), collected)

        // Burst 4 events while collector is suspended -> buffer(2, DROP_OLDEST) keeps newest 2 (1400, 1500).
        for (scale in listOf(1200, 1300, 1400, 1500)) {
            tx.emitTheme(RawThemeSnapshot(colorScheme = RawColorScheme.Dark, fontScaleX1000 = scale), retainedFlag = false)
        }
        gate.complete(Unit)
        job.join()

        assertEquals(listOf(1100, 1400, 1500), collected)
        // Subscription must be closed by `awaitClose { sub.close() }` when `take(3)` completes.
        assertEquals(0, tx.activeSubscribers)
        assertFalse(tx.unsubscribeCount.get() == 0)
    }
}
