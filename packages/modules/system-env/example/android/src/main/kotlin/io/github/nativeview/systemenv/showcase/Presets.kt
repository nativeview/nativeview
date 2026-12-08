package io.github.nativeview.systemenv.showcase

import android.content.Context
import android.content.res.Configuration
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.SystemEnvLocaleChangedEvent
import io.github.nativeview.hybrid.SystemEnvThemeChangedEvent
import io.github.nativeview.hybrid.TextDirection
import io.github.nativeview.systemenv.AndroidSystemEnvHost
import java.util.Locale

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

/**
 * Stateful model wrapping [AndroidSystemEnvHost] with live OS configuration reads,
 * interactive preset overrides, generated wire round-trip verification, and a bounded event log.
 */
class ShowcaseModel(context: Context) {
    private val _events = ArrayDeque<EventRecord>()
    private var nextSeq = 1
    private var activeSource = "OS Live"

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
        themeEmitter = { _, snapshot ->
            val decoded = roundTripThemeEvent(snapshot)
            recordEvent("theme_changed", activeSource, formatThemeSummary(decoded.first), decoded.second)
            WireCodec.ModStatus.OK.code
        },
        localeEmitter = { _, locale ->
            val decoded = roundTripLocaleEvent(locale)
            recordEvent("locale_changed", activeSource, formatLocaleSummary(decoded.first), decoded.second)
            WireCodec.ModStatus.OK.code
        },
    )

    init {
        currentTheme = host.getTheme(SURFACE_TOKEN)
        currentLocale = host.getLocale(SURFACE_TOKEN)
        activeSource = "OS Startup"
        host.emitCurrentSnapshots(SURFACE_TOKEN)
    }

    fun refreshFromOs(config: Configuration? = null) {
        themeOverride = null
        localeOverride = null
        activeSource = if (config != null) "OS ConfigChange" else "OS Refresh"
        currentTheme = if (config != null) host.snapshotTheme(config) else host.getTheme(SURFACE_TOKEN)
        currentLocale = if (config != null) host.snapshotLocale(config) else host.getLocale(SURFACE_TOKEN)
        host.onConfigurationChanged(config, SURFACE_TOKEN)
    }

    fun applyThemePreset(preset: ThemePreset) {
        themeOverride = preset.snapshot
        currentTheme = preset.snapshot
        val (decoded, bytes) = roundTripThemeEvent(preset.snapshot)
        recordEvent("theme_changed", "Preset: ${preset.label}", formatThemeSummary(decoded), bytes)
    }

    fun applyLocalePreset(preset: LocalePreset) {
        localeOverride = preset.snapshot
        currentLocale = preset.snapshot
        val (decoded, bytes) = roundTripLocaleEvent(preset.snapshot)
        recordEvent("locale_changed", "Preset: ${preset.label}", formatLocaleSummary(decoded), bytes)
    }

    fun adjustFontScale(deltaX1000: Int) {
        val clamped = (currentTheme.fontScaleX1000 + deltaX1000).coerceIn(
            AndroidSystemEnvHost.MIN_FONT_SCALE_X1000,
            AndroidSystemEnvHost.MAX_FONT_SCALE_X1000,
        )
        val updated = currentTheme.copy(fontScaleX1000 = clamped)
        themeOverride = updated
        currentTheme = updated
        val (decoded, bytes) = roundTripThemeEvent(updated)
        recordEvent("theme_changed", "Font Scale", formatThemeSummary(decoded), bytes)
    }

    fun adjustDensityScale(deltaX100: Int) {
        val clamped = (currentTheme.scaleFactorX100 + deltaX100).coerceIn(
            AndroidSystemEnvHost.MIN_SCALE_FACTOR_X100,
            AndroidSystemEnvHost.MAX_SCALE_FACTOR_X100,
        )
        val updated = currentTheme.copy(scaleFactorX100 = clamped)
        themeOverride = updated
        currentTheme = updated
        val (decoded, bytes) = roundTripThemeEvent(updated)
        recordEvent("theme_changed", "Display Scale", formatThemeSummary(decoded), bytes)
    }

    fun toggleReducedMotion() {
        val updated = currentTheme.copy(reducedMotion = !currentTheme.reducedMotion)
        themeOverride = updated
        currentTheme = updated
        val (decoded, bytes) = roundTripThemeEvent(updated)
        recordEvent("theme_changed", "Reduced Motion", formatThemeSummary(decoded), bytes)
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
