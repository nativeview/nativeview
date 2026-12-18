package io.github.nativeview.systemenv.showcase

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.hybrid.RawColorScheme
import io.github.nativeview.hybrid.TextDirection
import java.util.Locale

/**
 * Standalone Android showcase Activity exercising [io.github.nativeview.systemenv.AndroidSystemEnvHost]
 * directly on Android SDK Views (zero AndroidX dependencies).
 */
class ShowcaseActivity : Activity() {
    lateinit var model: ShowcaseModel
        private set

    private lateinit var rootScroll: ScrollView
    private lateinit var rootColumn: LinearLayout
    private lateinit var titleView: TextView
    private lateinit var subtitleView: TextView
    private lateinit var modeBadge: TextView
    private lateinit var themeCard: LinearLayout
    private lateinit var themeDetails: TextView
    private lateinit var accentSwatch: View
    private lateinit var localeCard: LinearLayout
    private lateinit var localeDetails: TextView
    private lateinit var directionPreview: TextView
    private lateinit var controlsCard: LinearLayout
    private lateinit var logCard: LinearLayout
    private lateinit var eventLogText: TextView
    private val cardTitles = ArrayList<TextView>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        model = ShowcaseModel(this)
        setContentView(buildUi())
        renderState()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        model.refreshFromOs(newConfig)
        renderState()
    }

    override fun onDestroy() {
        model.close()
        super.onDestroy()
    }

    private fun buildUi(): View {
        rootScroll = ScrollView(this)
        rootColumn = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        rootScroll.addView(
            rootColumn,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        val headerRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        titleView = TextView(this).apply {
            text = "NV SystemEnv Showcase"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        modeBadge = TextView(this).apply {
            contentDescription = TAG_MODE_BADGE
            textSize = 12f
            setPadding(dp(10), dp(4), dp(10), dp(4))
        }
        headerRow.addView(titleView)
        headerRow.addView(modeBadge)
        rootColumn.addView(headerRow)

        subtitleView = TextView(this).apply {
            text = "AndroidSystemEnvHost live Configuration / DisplayMetrics / Locale telemetry"
            textSize = 13f
            setPadding(0, dp(4), 0, dp(12))
        }
        rootColumn.addView(subtitleView)

        themeCard = makeCard("Theme Snapshot (RawThemeSnapshot)")
        val swatchRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(8))
        }
        accentSwatch = View(this).apply {
            contentDescription = TAG_ACCENT_SWATCH
            layoutParams = LinearLayout.LayoutParams(dp(24), dp(24)).apply {
                marginEnd = dp(8)
            }
        }
        themeDetails = TextView(this).apply {
            contentDescription = TAG_THEME_DETAILS
            textSize = 13f
            typeface = Typeface.MONOSPACE
        }
        swatchRow.addView(accentSwatch)
        swatchRow.addView(themeDetails)
        themeCard.addView(swatchRow)
        rootColumn.addView(themeCard)

        localeCard = makeCard("Locale Snapshot (LocaleSnapshot)")
        localeDetails = TextView(this).apply {
            contentDescription = TAG_LOCALE_DETAILS
            textSize = 13f
            typeface = Typeface.MONOSPACE
        }
        directionPreview = TextView(this).apply {
            contentDescription = TAG_DIRECTION_PREVIEW
            textSize = 14f
            setPadding(0, dp(6), 0, 0)
        }
        localeCard.addView(localeDetails)
        localeCard.addView(directionPreview)
        rootColumn.addView(localeCard)

        controlsCard = makeCard("Interactive Presets & Live OS Refresh")
        controlsCard.addView(
            makeButtonRow(
                listOf(
                    "OS Live" to {
                        model.refreshFromOs()
                        renderState()
                    },
                    "Light" to {
                        model.applyThemePreset(ThemePreset.LIGHT)
                        renderState()
                    },
                    "Dark" to {
                        model.applyThemePreset(ThemePreset.DARK)
                        renderState()
                    },
                    "High Contrast" to {
                        model.applyThemePreset(ThemePreset.HIGH_CONTRAST)
                        renderState()
                    },
                ),
            ),
        )
        controlsCard.addView(
            makeButtonRow(
                listOf(
                    "en-US" to {
                        model.applyLocalePreset(LocalePreset.EN_US)
                        renderState()
                    },
                    "ar-EG (RTL)" to {
                        model.applyLocalePreset(LocalePreset.AR_EG)
                        renderState()
                    },
                    "he-IL (RTL)" to {
                        model.applyLocalePreset(LocalePreset.HE_IL)
                        renderState()
                    },
                    "ja-JP" to {
                        model.applyLocalePreset(LocalePreset.JA_JP)
                        renderState()
                    },
                ),
            ),
        )
        controlsCard.addView(
            makeButtonRow(
                listOf(
                    "Font -" to {
                        model.adjustFontScale(-150)
                        renderState()
                    },
                    "Font +" to {
                        model.adjustFontScale(150)
                        renderState()
                    },
                    "DPR +" to {
                        model.adjustDensityScale(50)
                        renderState()
                    },
                    "Motion" to {
                        model.toggleReducedMotion()
                        renderState()
                    },
                ),
            ),
        )
        rootColumn.addView(controlsCard)

        logCard = makeCard("Retained Event Stream (theme_changed / locale_changed)")
        val clearButton = Button(this).apply {
            text = "Clear Log"
            setOnClickListener {
                model.clearEvents()
                renderState()
            }
        }
        logCard.addView(clearButton)
        eventLogText = TextView(this).apply {
            contentDescription = TAG_EVENT_LOG
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(6), 0, 0)
        }
        logCard.addView(eventLogText)
        rootColumn.addView(logCard)

        return rootScroll
    }

    private fun makeCard(heading: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                bottomMargin = dp(12)
            }
        }
        val title = TextView(this).apply {
            text = heading
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
            setPadding(0, 0, 0, dp(6))
        }
        cardTitles.add(title)
        card.addView(title)
        return card
    }

    private fun makeButtonRow(actions: List<Pair<String, () -> Unit>>): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, dp(4))
        }
        for ((label, handler) in actions) {
            val btn = Button(this).apply {
                text = label
                contentDescription = "btn:$label"
                textSize = 11f
                isAllCaps = false
                setPadding(dp(6), dp(4), dp(6), dp(4))
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    marginEnd = dp(4)
                }
                setOnClickListener { handler() }
            }
            row.addView(btn)
        }
        return row
    }

    fun renderState() {
        val theme = model.currentTheme
        val locale = model.currentLocale
        val isDark = theme.colorScheme == RawColorScheme.Dark
        val bg = if (isDark) Color.parseColor("#111318") else Color.parseColor("#F4F6FA")
        val cardBg = if (isDark) Color.parseColor("#1B1F2A") else Color.WHITE
        val border = if (isDark) Color.parseColor("#2E3548") else Color.parseColor("#D6DCE8")
        val fg = if (isDark) Color.parseColor("#F2F5FA") else Color.parseColor("#141923")
        val secondaryFg = if (isDark) Color.parseColor("#A5B1C6") else Color.parseColor("#4B5568")

        rootScroll.setBackgroundColor(bg)
        titleView.setTextColor(fg)
        subtitleView.setTextColor(secondaryFg)
        applyCardStyle(themeCard, cardBg, border)
        applyCardStyle(localeCard, cardBg, border)
        applyCardStyle(controlsCard, cardBg, border)
        applyCardStyle(logCard, cardBg, border)
        for (cardTitle in cardTitles) {
            cardTitle.setTextColor(fg)
        }

        val accentArgb = ShowcaseModel.rgbaToAndroidArgb(theme.accentRgba)
        accentSwatch.background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(accentArgb)
            setStroke(dp(1), border)
        }

        modeBadge.text = if (model.isUsingOverride) "Override" else "OS Live"
        modeBadge.setTextColor(Color.WHITE)
        modeBadge.background = GradientDrawable().apply {
            cornerRadius = dp(8).toFloat()
            setColor(if (model.isUsingOverride) Color.parseColor("#B45309") else Color.parseColor("#0F766E"))
        }

        themeDetails.setTextColor(fg)
        themeDetails.text = String.format(
            Locale.US,
            "scheme=%s  contrast=%s\nreducedMotion=%s  reducedTransparency=%s\nfontScale=%.2fx (%d)  dpr=%.2fx (%d)\naccent=%s",
            theme.colorScheme.name,
            theme.contrast.name,
            theme.reducedMotion,
            theme.reducedTransparency,
            theme.fontScaleX1000 / 1000.0,
            theme.fontScaleX1000,
            theme.scaleFactorX100 / 100.0,
            theme.scaleFactorX100,
            ShowcaseModel.formatRgbaHex(theme.accentRgba),
        )

        localeDetails.setTextColor(fg)
        localeDetails.text =
            "tag=${locale.tag}  lang=${locale.language}  region=${locale.region.ifEmpty { "-" }}\n" +
                "direction=${locale.textDirection.name}  clock=${if (locale.uses24hClock) "24h" else "12h"}\n" +
                "timezone=${locale.timezone}"

        val isRtl = locale.textDirection == TextDirection.Rtl
        directionPreview.layoutDirection = if (isRtl) View.LAYOUT_DIRECTION_RTL else View.LAYOUT_DIRECTION_LTR
        directionPreview.textDirection = if (isRtl) View.TEXT_DIRECTION_RTL else View.TEXT_DIRECTION_LTR
        directionPreview.setTextColor(accentArgb)
        directionPreview.text = if (isRtl) {
            "RTL preview: \u0645\u0631\u062D\u0628\u0627 (${locale.tag})"
        } else {
            "LTR preview: NativeView (${locale.tag})"
        }

        val logLines = model.events.joinToString("\n") { ev ->
            "#${ev.sequence} [${ev.kind}] (${ev.source}, ${ev.wireBytes}B): ${ev.summary}"
        }
        eventLogText.setTextColor(fg)
        eventLogText.text = logLines.ifEmpty { "(no events recorded)" }
    }

    private fun applyCardStyle(card: LinearLayout, fill: Int, stroke: Int) {
        card.background = GradientDrawable().apply {
            cornerRadius = dp(10).toFloat()
            setColor(fill)
            setStroke(dp(1), stroke)
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_MODE_BADGE = "system_env_mode_badge"
        const val TAG_THEME_DETAILS = "system_env_theme_details"
        const val TAG_LOCALE_DETAILS = "system_env_locale_details"
        const val TAG_DIRECTION_PREVIEW = "system_env_direction_preview"
        const val TAG_EVENT_LOG = "system_env_event_log"
        const val TAG_ACCENT_SWATCH = "system_env_accent_swatch"
    }
}
