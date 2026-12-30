package io.github.nativeview.systemenv

import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.provider.Settings
import android.text.TextUtils
import android.text.format.DateFormat
import android.util.TypedValue
import android.view.View
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.SystemEnvDirectConstants
import io.github.nativeview.hybrid.SystemEnvProvider
import io.github.nativeview.hybrid.LocaleSnapshot
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.RawContrastLevel
import io.github.nativeview.hybrid.RawThemeSnapshot
import io.github.nativeview.hybrid.SystemEnvHostBridge
import io.github.nativeview.hybrid.TextDirection
import java.util.Locale
import java.util.TimeZone
import kotlin.math.roundToInt

/**
 * Native Android Direct-FFI system-environment leaf (`Configuration`, `DisplayMetrics`,
 * `UiModeManager`, `DateFormat`, retained `theme_changed` / `locale_changed` push).
 */
class AndroidSystemEnvHost(
    private val context: Context,
    private val themeEmitter: ((Long, RawThemeSnapshot) -> Int)? = null,
    private val localeEmitter: ((Long, LocaleSnapshot) -> Int)? = null,
) : SystemEnvProvider {
    @Volatile private var eventSinkFnPtr: Long = 0L
    @Volatile private var localEventHub: NvLocalEventHub? = null

    private val contrast = Contrast(context.applicationContext)
    private var stopContrast: Runnable? = null
    @Volatile private var publishedContrast: RawContrastLevel? = null

    // Mutate both destinations and the observer lifetime under one monitor. A callback can
    // invoke an external sink, so it must not hold that monitor across delivery.
    private fun updateContrastSubscription() {
        if (eventSinkFnPtr == 0L && localEventHub == null) {
            stopContrast?.run()
            stopContrast = null
            publishedContrast = null
        } else if (stopContrast == null) {
            stopContrast = contrast.observe {
                val snapshot = getTheme(0L)
                if (snapshot.contrast != publishedContrast) emitTheme(0L, snapshot)
            }
        }
    }

    @Synchronized
    fun attachEventSink(sinkFnPtr: Long) {
        eventSinkFnPtr = sinkFnPtr
        updateContrastSubscription()
    }

    @Synchronized
    fun detachEventSink() {
        eventSinkFnPtr = 0L
        updateContrastSubscription()
    }

    @Synchronized
    fun attachLocalEventHub(hub: NvLocalEventHub?) {
        localEventHub = hub
        updateContrastSubscription()
    }

    override fun getTheme(surfaceToken: Long): RawThemeSnapshot =
        snapshotTheme(context.resources.configuration)

    override fun getLocale(surfaceToken: Long): LocaleSnapshot =
        snapshotLocale(context.resources.configuration)

    fun snapshotTheme(config: Configuration): RawThemeSnapshot {
        val scheme = when (config.uiMode and Configuration.UI_MODE_NIGHT_MASK) {
            Configuration.UI_MODE_NIGHT_YES -> RawColorScheme.Dark
            Configuration.UI_MODE_NIGHT_NO -> RawColorScheme.Light
            else -> RawColorScheme.Unspecified
        }
        val animScale = try {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1.0f)
        } catch (_: Throwable) {
            1.0f
        }
        val reducedMotion = animScale == 0.0f
        val accentRgba = resolveAccentRgba()
        val fontScale = if (config.fontScale.isFinite() && config.fontScale > 0f) config.fontScale else 1.0f
        val density = context.resources.displayMetrics.density.let { if (it.isFinite() && it > 0f) it else 1.0f }
        return RawThemeSnapshot(
            colorScheme = scheme,
            contrast = if (contrast.isHigh) RawContrastLevel.High else RawContrastLevel.Standard,
            reducedMotion = reducedMotion,
            reducedTransparency = false,
            accentRgba = accentRgba,
            fontScaleX1000 = (fontScale * 1000f).roundToInt().coerceIn(MIN_FONT_SCALE_X1000, MAX_FONT_SCALE_X1000),
            scaleFactorX100 = (density * 100f).roundToInt().coerceIn(MIN_SCALE_FACTOR_X100, MAX_SCALE_FACTOR_X100),
        )
    }

    fun snapshotLocale(config: Configuration): LocaleSnapshot {
        val locales = config.locales
        val locale = if (!locales.isEmpty) locales[0] else Locale.getDefault()
        val tag = locale.toLanguageTag().ifEmpty { "en-US" }
        val lang = locale.language.ifEmpty { "en" }
        val region = locale.country
        val dir = if (TextUtils.getLayoutDirectionFromLocale(locale) == View.LAYOUT_DIRECTION_RTL) {
            TextDirection.Rtl
        } else {
            TextDirection.Ltr
        }
        val is24h = try {
            DateFormat.is24HourFormat(context)
        } catch (_: Throwable) {
            false
        }
        val tz = TimeZone.getDefault().id.ifEmpty { "UTC" }
        return LocaleSnapshot(
            tag = tag,
            language = lang,
            region = region,
            textDirection = dir,
            uses24hClock = is24h,
            timezone = tz,
        )
    }

    fun emitCurrentSnapshots(targetToken: Long = 0L): Int =
        onConfigurationChanged(context.resources.configuration, targetToken)

    fun onConfigurationChanged(newConfig: Configuration? = null, targetToken: Long = 0L): Int {
        val cfg = newConfig ?: context.resources.configuration
        val theme = snapshotTheme(cfg)
        val locale = snapshotLocale(cfg)
        val stTheme = emitTheme(targetToken, theme)
        val stLocale = emitLocale(targetToken, locale)
        return if (stTheme < 0) stTheme else stLocale
    }

    private fun emitTheme(targetToken: Long, snapshot: RawThemeSnapshot): Int {
        if (targetToken == 0L) publishedContrast = snapshot.contrast
        themeEmitter?.let { return it(targetToken, snapshot) }
        val fn = eventSinkFnPtr
        if (fn != 0L) {
            return SystemEnvHostBridge.emitThemeChanged(fn, 0L, targetToken, snapshot)
        }
        val hub = localEventHub ?: return WireCodec.ModStatus.OK.code
        val w = WireCodec.Writer()
        snapshot.encodeWire(w)
        hub.emit(
            SystemEnvDirectConstants.SERVICE_ID,
            SystemEnvDirectConstants.EVENT_THEME_CHANGED,
            RETAINED_EVENT_FLAG,
            w.toByteArray(),
        )
        return WireCodec.ModStatus.OK.code
    }

    private fun emitLocale(targetToken: Long, locale: LocaleSnapshot): Int {
        localeEmitter?.let { return it(targetToken, locale) }
        val fn = eventSinkFnPtr
        if (fn != 0L) {
            return SystemEnvHostBridge.emitLocaleChanged(fn, 0L, targetToken, locale)
        }
        val hub = localEventHub ?: return WireCodec.ModStatus.OK.code
        val w = WireCodec.Writer()
        locale.encodeWire(w)
        hub.emit(
            SystemEnvDirectConstants.SERVICE_ID,
            SystemEnvDirectConstants.EVENT_LOCALE_CHANGED,
            RETAINED_EVENT_FLAG,
            w.toByteArray(),
        )
        return WireCodec.ModStatus.OK.code
    }

    private fun resolveAccentRgba(): Int {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            try {
                val argb = context.getColor(android.R.color.system_accent1_500)
                return argbToRgba(argb)
            } catch (_: Throwable) {
                // Fall through to theme attribute.
            }
        }
        val tv = TypedValue()
        if (context.theme?.resolveAttribute(android.R.attr.colorAccent, tv, true) == true &&
            tv.type in TypedValue.TYPE_FIRST_COLOR_INT..TypedValue.TYPE_LAST_COLOR_INT
        ) {
            return argbToRgba(tv.data)
        }
        return DEFAULT_ACCENT_RGBA
    }

    companion object {
        const val MIN_FONT_SCALE_X1000: Int = 500
        const val MAX_FONT_SCALE_X1000: Int = 3500
        const val MIN_SCALE_FACTOR_X100: Int = 50
        const val MAX_SCALE_FACTOR_X100: Int = 1000

        private const val DEFAULT_ACCENT_RGBA = 0x007A_FFFF
        private const val RETAINED_EVENT_FLAG = 1

        internal fun argbToRgba(argb: Int): Int =
            ((argb and 0x00FF_FFFF) shl 8) or ((argb ushr 24) and 0xFF)
    }
}
