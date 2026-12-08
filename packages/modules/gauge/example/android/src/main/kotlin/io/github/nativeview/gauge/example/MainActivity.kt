package io.github.nativeview.gauge.example

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.util.Locale

private data class UiTheme(
    val rootBg: Int,
    val cardBg: Int,
    val cardBorder: Int,
    val primaryText: Int,
    val secondaryText: Int,
    val buttonBg: Int,
    val buttonSelectedBg: Int,
    val buttonText: Int,
    val buttonSelectedText: Int,
) {
    companion object {
        val Light = UiTheme(
            rootBg = Color.parseColor("#F5F7FB"),
            cardBg = Color.parseColor("#FFFFFF"),
            cardBorder = Color.parseColor("#D6DCE8"),
            primaryText = Color.parseColor("#111827"),
            secondaryText = Color.parseColor("#4B5563"),
            buttonBg = Color.parseColor("#E2E8F0"),
            buttonSelectedBg = Color.parseColor("#0284C7"),
            buttonText = Color.parseColor("#0F172A"),
            buttonSelectedText = Color.parseColor("#FFFFFF"),
        )
        val Dark = UiTheme(
            rootBg = Color.parseColor("#0F172A"),
            cardBg = Color.parseColor("#1E293B"),
            cardBorder = Color.parseColor("#334155"),
            primaryText = Color.parseColor("#F8FAFC"),
            secondaryText = Color.parseColor("#CBD5E1"),
            buttonBg = Color.parseColor("#334155"),
            buttonSelectedBg = Color.parseColor("#38BDF8"),
            buttonText = Color.parseColor("#F8FAFC"),
            buttonSelectedText = Color.parseColor("#0F172A"),
        )
    }
}

/**
 * Standalone zero-AndroidX Android Views showcase exercising
 * [io.github.nativeview.modules.gauge.NvGaugeAndroidComponent] inside
 * [io.github.nativeview.android.NvSceneRenderer] across Circular / CircularCapacity and
 * Linear / LinearCapacity styles, `0%`–`100%` stepping, `0..100%` vs `-20..120°C` bounds,
 * and explicit vs inherited `Typography.COLOR` tint.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var theme: UiTheme
    private lateinit var stageFrame: FrameLayout
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val stepButtons = LinkedHashMap<ShowcaseStep, Button>()
    private val tintButtons = LinkedHashMap<ShowcaseTint, Button>()
    private lateinit var rangeButton: Button
    private lateinit var styleButton: Button
    private val pendingResizeRunnable = Runnable {
        if (!isDestroyed && !isFinishing && ::stageHost.isInitialized && !stageHost.isDisposed) {
            applyConfig()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val isDark = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES
        theme = if (isDark) UiTheme.Dark else UiTheme.Light

        savedInstanceState?.let { state ->
            config = ShowcaseConfig(
                step = ShowcaseStep.fromOrdinal(state.getInt(KEY_STEP, ShowcaseStep.P50.ordinal)),
                range = ShowcaseRange.fromOrdinal(state.getInt(KEY_RANGE, 0)),
                tint = ShowcaseTint.fromOrdinal(state.getInt(KEY_TINT, 0)),
                capacityStyle = state.getBoolean(KEY_CAPACITY, false),
            )
        }

        setContentView(buildUi())
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        stageHost = StageHost(this, stageFrame, density)
        applyConfig()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_STEP, config.step.ordinal)
        outState.putInt(KEY_RANGE, config.range.ordinal)
        outState.putInt(KEY_TINT, config.tint.ordinal)
        outState.putBoolean(KEY_CAPACITY, config.capacityStyle)
    }

    override fun onDestroy() {
        if (::stageFrame.isInitialized) {
            stageFrame.removeCallbacks(pendingResizeRunnable)
        }
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }

    private fun updateConfig(next: ShowcaseConfig) {
        config = next
        applyConfig()
    }

    private fun applyConfig() {
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        val widthDp = if (stageFrame.width > 0) stageFrame.width / density else StageHost.DEFAULT_STAGE_WIDTH_DP
        val heightDp = if (stageFrame.height > 0) stageFrame.height / density else StageHost.DEFAULT_STAGE_HEIGHT_DP
        stageHost.apply(config, widthDp, heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((step, button) in stepButtons) {
            styleButton(button, step == config.step)
        }
        for ((tint, button) in tintButtons) {
            styleButton(button, tint == config.tint)
        }

        rangeButton.text = "Range: ${config.range.label}"
        styleButton(rangeButton, config.range == ShowcaseRange.Thermal)

        styleButton.text = if (config.capacityStyle) {
            "Style: Capacity"
        } else {
            "Style: Standard"
        }
        styleButton(styleButton, config.capacityStyle)

        statusText.text = String.format(
            Locale.US,
            "Value: %s (%.0f%%) | Range: %s | Style: %s + %s | Tint: %s",
            config.formattedValue,
            config.normalizedFraction * 100f,
            config.range.label,
            config.circularStyle.name,
            config.linearStyle.name,
            config.tint.label,
        )
        subtitleText.text = if (config.tint == ShowcaseTint.Inherited) {
            "${config.range.metricLabel}: omitting Gauge.TINT so fill and track inherit ancestor Typography.COLOR (#FACC15)."
        } else {
            "${config.range.metricLabel}: explicit ${config.tint.label} tint on both circular and linear gauges."
        }
    }

    private fun buildUi(): View {
        val scroll = ScrollView(this).apply {
            tag = TAG_ROOT
            setBackgroundColor(theme.rootBg)
        }
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(
            column,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        column.addView(
            TextView(this).apply {
                text = "NativeView Gauge Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvGaugeAndroidComponent + NvSceneRenderer (circular & linear nv.gauge, GaugeCanvasPainter)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val stageCard = makeCard("Live Circular & Linear Gauges")
        stageFrame = FrameLayout(this).apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0F172A"))
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
                    stageFrame.removeCallbacks(pendingResizeRunnable)
                    stageFrame.post(pendingResizeRunnable)
                }
            }
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(160)),
        )
        statusText = TextView(this).apply {
            tag = TAG_STATUS
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.primaryText)
            setPadding(0, dp(8), 0, dp(4))
        }
        subtitleText = TextView(this).apply {
            tag = TAG_SUBTITLE
            textSize = 11f
            setTextColor(theme.secondaryText)
        }
        stageCard.addView(statusText)
        stageCard.addView(subtitleText)
        column.addView(stageCard)

        val stepCard = makeCard("Fill Step (0%–100%)")
        stepCard.addView(
            makeButtonRow(
                ShowcaseStep.entries.map { step ->
                    makeControlButton(step.label, step.tag) {
                        updateConfig(config.copy(step = step))
                    }.also { stepButtons[step] = it }
                },
            ),
        )
        column.addView(stepCard)

        val modeCard = makeCard("Range & Gauge Style")
        rangeButton = makeControlButton("Range: 0..100%", TAG_BTN_RANGE) {
            updateConfig(config.toggleRange())
        }
        styleButton = makeControlButton("Style: Standard", TAG_BTN_STYLE) {
            updateConfig(config.toggleCapacityStyle())
        }
        modeCard.addView(makeButtonRow(listOf(rangeButton, styleButton)))
        column.addView(modeCard)

        val tintCard = makeCard("Tint (Explicit vs Inherited Typography Color)")
        tintCard.addView(
            makeButtonRow(
                ShowcaseTint.entries.map { tint ->
                    makeControlButton(tint.label, tint.tag) {
                        updateConfig(config.copy(tint = tint))
                    }.also { tintButtons[tint] = it }
                },
            ),
        )
        column.addView(tintCard)

        return scroll
    }

    private fun makeCard(title: String): LinearLayout {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(theme.cardBg)
                setStroke(dp(1), theme.cardBorder)
                cornerRadius = dp(10).toFloat()
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(12) }
        }
        card.addView(
            TextView(this).apply {
                text = title
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(theme.primaryText)
                setPadding(0, 0, 0, dp(8))
            },
        )
        return card
    }

    private fun makeButtonRow(buttons: List<Button>): LinearLayout {
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(6) }
        }
        for ((index, btn) in buttons.withIndex()) {
            row.addView(
                btn,
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    if (index > 0) marginStart = dp(6)
                },
            )
        }
        return row
    }

    private fun makeControlButton(label: String, viewTag: String, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
            tag = viewTag
            isAllCaps = false
            textSize = 12f
            styleButton(this, selected = false)
            setOnClickListener { onClick() }
        }

    private fun styleButton(button: Button, selected: Boolean) {
        button.setTextColor(if (selected) theme.buttonSelectedText else theme.buttonText)
        button.background = GradientDrawable().apply {
            setColor(if (selected) theme.buttonSelectedBg else theme.buttonBg)
            cornerRadius = dp(8).toFloat()
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_ROOT = "gauge_showcase_root"
        const val TAG_STAGE = "gauge_stage"
        const val TAG_STATUS = "gauge_status"
        const val TAG_SUBTITLE = "gauge_subtitle"
        const val TAG_BTN_RANGE = "btn_toggle_range"
        const val TAG_BTN_STYLE = "btn_toggle_style"

        private const val KEY_STEP = "gauge.step"
        private const val KEY_RANGE = "gauge.range"
        private const val KEY_TINT = "gauge.tint"
        private const val KEY_CAPACITY = "gauge.capacity"
    }
}
