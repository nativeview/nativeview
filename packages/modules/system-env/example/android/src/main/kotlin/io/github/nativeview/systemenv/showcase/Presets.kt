package io.github.nativeview.systemenv.showcase

import android.content.Context
import android.content.res.Configuration
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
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
import io.github.nativeview.systemenv.AndroidSystemEnvHost
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import java.util.Locale
import java.util.concurrent.CopyOnWriteArrayList

data class EventRecord(
    val sequence: Int,
    val kind: String,
    val source: String,
    val summary: String,
    val wireBytes: Int,
)

enum class ThemePreset(val label: String, val snapshot: RawThemeSnapshot) {
    LIGHT(
        "Light",
        RawThemeSnapshot(
            colorScheme = RawColorScheme.Light,
            contrast = RawContrastLevel.Standard,
            reducedMotion = false,
            reducedTransparency = false,
            accentRgba = 0x0A84_FFFF,
            fontScaleX1000 = 1000,
            scaleFactorX100 = 200,
        ),
    ),
    DARK(
        "Dark",
        RawThemeSnapshot(
            colorScheme = RawColorScheme.Dark,
            contrast = RawContrastLevel.Standard,
            reducedMotion = false,
            reducedTransparency = false,
            accentRgba = 0x5E5C_E6FF,
            fontScaleX1000 = 1000,
            scaleFactorX100 = 200,
        ),
    ),
    HIGH_CONTRAST(
        "High Contrast",
        RawThemeSnapshot(
            colorScheme = RawColorScheme.Dark,
            contrast = RawContrastLevel.High,
            reducedMotion = true,
            reducedTransparency = true,
            accentRgba = 0xFFD6_0AFF.toInt(),
            fontScaleX1000 = 1250,
            scaleFactorX100 = 300,
        ),
    ),
}

enum class LocalePreset(val label: String, val snapshot: LocaleSnapshot) {
    EN_US(
        "en-US",
        LocaleSnapshot(
            tag = "en-US",
            language = "en",
            region = "US",
            textDirection = TextDirection.Ltr,
            uses24hClock = false,
            timezone = "America/New_York",
        ),
    ),
    AR_EG(
        "ar-EG (RTL)",
        LocaleSnapshot(
            tag = "ar-EG",
            language = "ar",
            region = "EG",
            textDirection = TextDirection.Rtl,
            uses24hClock = false,
            timezone = "Africa/Cairo",
        ),
    ),
    HE_IL(
        "he-IL (RTL)",
        LocaleSnapshot(
            tag = "he-IL",
            language = "he",
            region = "IL",
            textDirection = TextDirection.Rtl,
            uses24hClock = true,
            timezone = "Asia/Jerusalem",
        ),
    ),
    JA_JP(
        "ja-JP",
        LocaleSnapshot(
            tag = "ja-JP",
            language = "ja",
            region = "JP",
            textDirection = TextDirection.Ltr,
            uses24hClock = true,
            timezone = "Asia/Tokyo",
        ),
    ),
}

private class ShowcaseEventTransport : NvTransport {
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    @Volatile var lastWireBytes: Int = 0
        private set

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray =
        throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "use in-process client")

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        if (serviceId != SystemEnvDirectConstants.SERVICE_ID) return NvTransport.EventSubscription {}
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }

    fun emitTheme(snapshot: RawThemeSnapshot): Int {
        val w = WireCodec.Writer()
        SystemEnvThemeChangedEvent(snapshot).encodeWire(w)
        val bytes = w.toByteArray()
        lastWireBytes = bytes.size
        for (l in listeners) {
            l.onEvent(SystemEnvDirectConstants.EVENT_THEME_CHANGED, NvAbi.DIRECT_EVENT_FLAG_RETAINED, bytes)
        }
        return WireCodec.ModStatus.OK.code
    }

    fun emitLocale(locale: LocaleSnapshot): Int {
        val w = WireCodec.Writer()
        SystemEnvLocaleChangedEvent(locale).encodeWire(w)
        val bytes = w.toByteArray()
        lastWireBytes = bytes.size
        for (l in listeners) {
            l.onEvent(SystemEnvDirectConstants.EVENT_LOCALE_CHANGED, NvAbi.DIRECT_EVENT_FLAG_RETAINED, bytes)
        }
        return WireCodec.ModStatus.OK.code
    }
}

/**
 * Stateful model dogfooding [SystemEnvClient] over [AndroidSystemEnvHost] (zero-FFI reads) and
 * `themeChanged` / `localeChanged` `Flow` streams for live OS configuration changes.
 */
class ShowcaseModel(context: Context) {
    private val _events = ArrayDeque<EventRecord>()
    private var nextSeq = 1
    private var activeSource = "OS Live"
    private val eventTransport = ShowcaseEventTransport()
    private val eventScope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)

    var themeOverride: RawThemeSnapshot? = null
        private set
    var localeOverride: LocaleSnapshot? = null
        private set
    var currentTheme: RawThemeSnapshot
        private set
    var currentLocale: LocaleSnapshot
        private set

    val events: List<EventRecord>
        get() = _events.toList()

    val isUsingOverride: Boolean
        get() = themeOverride != null || localeOverride != null

    val host: AndroidSystemEnvHost = AndroidSystemEnvHost(
        context = context,
        themeEmitter = { _, snapshot -> eventTransport.emitTheme(snapshot) },
        localeEmitter = { _, locale -> eventTransport.emitLocale(locale) },
    )

    val client: SystemEnvClient = SystemEnvClient(host, SURFACE_TOKEN, eventTransport)

    init {
        eventScope.launch(start = CoroutineStart.UNDISPATCHED) {
            client.themeChanged.collect { ev ->
                recordEvent("theme_changed", activeSource, formatThemeSummary(ev.snapshot), eventTransport.lastWireBytes)
            }
        }
        eventScope.launch(start = CoroutineStart.UNDISPATCHED) {
            client.localeChanged.collect { ev ->
                recordEvent("locale_changed", activeSource, formatLocaleSummary(ev.locale), eventTransport.lastWireBytes)
            }
        }
        currentTheme = client.getTheme()
        currentLocale = client.getLocale()
        activeSource = "OS Startup"
        host.emitCurrentSnapshots(SURFACE_TOKEN)
    }

    fun close() {
        eventScope.cancel()
    }

    fun refreshFromOs(config: Configuration? = null) {
        themeOverride = null
        localeOverride = null
        activeSource = if (config != null) "OS ConfigChange" else "OS Refresh"
        currentTheme = if (config != null) host.snapshotTheme(config) else client.getTheme()
        currentLocale = if (config != null) host.snapshotLocale(config) else client.getLocale()
        host.onConfigurationChanged(config, SURFACE_TOKEN)
    }

    fun applyThemePreset(preset: ThemePreset) {
        themeOverride = preset.snapshot
        currentTheme = preset.snapshot
        activeSource = "Preset: ${preset.label}"
        eventTransport.emitTheme(preset.snapshot)
    }

    fun applyLocalePreset(preset: LocalePreset) {
        localeOverride = preset.snapshot
        currentLocale = preset.snapshot
        activeSource = "Preset: ${preset.label}"
        eventTransport.emitLocale(preset.snapshot)
    }

    fun adjustFontScale(deltaX1000: Int) {
        val clamped = (currentTheme.fontScaleX1000 + deltaX1000).coerceIn(
            AndroidSystemEnvHost.MIN_FONT_SCALE_X1000,
            AndroidSystemEnvHost.MAX_FONT_SCALE_X1000,
        )
        val updated = currentTheme.copy(fontScaleX1000 = clamped)
        themeOverride = updated
        currentTheme = updated
        activeSource = "Font Scale"
        eventTransport.emitTheme(updated)
    }

    fun adjustDensityScale(deltaX100: Int) {
        val clamped = (currentTheme.scaleFactorX100 + deltaX100).coerceIn(
            AndroidSystemEnvHost.MIN_SCALE_FACTOR_X100,
            AndroidSystemEnvHost.MAX_SCALE_FACTOR_X100,
        )
        val updated = currentTheme.copy(scaleFactorX100 = clamped)
        themeOverride = updated
        currentTheme = updated
        activeSource = "Display Scale"
        eventTransport.emitTheme(updated)
    }

    fun toggleReducedMotion() {
        val updated = currentTheme.copy(reducedMotion = !currentTheme.reducedMotion)
        themeOverride = updated
        currentTheme = updated
        activeSource = "Reduced Motion"
        eventTransport.emitTheme(updated)
    }

    fun clearEvents() {
        _events.clear()
    }

    private fun recordEvent(kind: String, source: String, summary: String, wireBytes: Int) {
        if (_events.size >= MAX_EVENT_LOG) {
            _events.removeLast()
        }
        _events.addFirst(EventRecord(nextSeq++, kind, source, summary, wireBytes))
    }

    companion object {
        private const val SURFACE_TOKEN = 1L
        private const val MAX_EVENT_LOG = 32

        fun roundTripThemeEvent(snapshot: RawThemeSnapshot): Pair<RawThemeSnapshot, Int> {
            val writer = WireCodec.Writer()
            SystemEnvThemeChangedEvent(snapshot).encodeWire(writer)
            val bytes = writer.toByteArray()
            val reader = WireCodec.Reader(bytes)
            val decoded = SystemEnvThemeChangedEvent.decodeWire(reader)
            reader.requireEnd()
            return decoded.snapshot to bytes.size
        }

        fun roundTripLocaleEvent(locale: LocaleSnapshot): Pair<LocaleSnapshot, Int> {
            val writer = WireCodec.Writer()
            SystemEnvLocaleChangedEvent(locale).encodeWire(writer)
            val bytes = writer.toByteArray()
            val reader = WireCodec.Reader(bytes)
            val decoded = SystemEnvLocaleChangedEvent.decodeWire(reader)
            reader.requireEnd()
            return decoded.locale to bytes.size
        }

        fun rgbaToAndroidArgb(rgba: Int): Int {
            val r = (rgba ushr 24) and 0xFF
            val g = (rgba ushr 16) and 0xFF
            val b = (rgba ushr 8) and 0xFF
            val a = rgba and 0xFF
            return (a shl 24) or (r shl 16) or (g shl 8) or b
        }

        fun formatRgbaHex(rgba: Int): String = String.format(Locale.US, "#%08X", rgba)

        fun formatThemeSummary(t: RawThemeSnapshot): String = String.format(
            Locale.US,
            "%s · %s · motion=%s · font=%.2fx · dpr=%.2fx · %s",
            t.colorScheme.name,
            t.contrast.name,
            if (t.reducedMotion) "reduced" else "normal",
            t.fontScaleX1000 / 1000.0,
            t.scaleFactorX100 / 100.0,
            formatRgbaHex(t.accentRgba),
        )

        fun formatLocaleSummary(l: LocaleSnapshot): String =
            "${l.tag} (${l.textDirection.name}, ${if (l.uses24hClock) "24h" else "12h"}, ${l.timezone})"
    }
}
