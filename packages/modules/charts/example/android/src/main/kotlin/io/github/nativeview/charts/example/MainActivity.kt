package io.github.nativeview.charts.example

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
    val buttonDisabledBg: Int,
    val buttonText: Int,
    val buttonSelectedText: Int,
    val buttonDisabledText: Int,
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
            buttonDisabledBg = Color.parseColor("#F1F5F9"),
            buttonText = Color.parseColor("#0F172A"),
            buttonSelectedText = Color.parseColor("#FFFFFF"),
            buttonDisabledText = Color.parseColor("#94A3B8"),
        )
        val Dark = UiTheme(
            rootBg = Color.parseColor("#0F172A"),
            cardBg = Color.parseColor("#1E293B"),
            cardBorder = Color.parseColor("#334155"),
            primaryText = Color.parseColor("#F8FAFC"),
            secondaryText = Color.parseColor("#CBD5E1"),
            buttonBg = Color.parseColor("#334155"),
            buttonSelectedBg = Color.parseColor("#38BDF8"),
            buttonDisabledBg = Color.parseColor("#1E293B"),
            buttonText = Color.parseColor("#F8FAFC"),
            buttonSelectedText = Color.parseColor("#0F172A"),
            buttonDisabledText = Color.parseColor("#64748B"),
        )
    }
}

/**
 * Standalone zero-AndroidX Android Views showcase exercising
 * [io.github.nativeview.modules.charts.NvChartsAndroidComponent] inside
 * [io.github.nativeview.android.NvSceneRenderer] across all 7 chart kinds, `Linear`/`Log10`
 * Y-axis scaling, `Dark`/`Light`/`Ocean` palettes, and deterministic live dataset updates.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var theme: UiTheme
    private lateinit var stageFrame: FrameLayout
    private lateinit var chartTitleText: TextView
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val kindButtons = LinkedHashMap<ShowcaseKind, Button>()
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private lateinit var scaleButton: Button
    private lateinit var updateDataButton: Button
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
                kind = ShowcaseKind.fromOrdinal(state.getInt(KEY_KIND, 0)),
                yScale = ShowcaseScale.fromOrdinal(state.getInt(KEY_SCALE, 0)),
                palette = ShowcasePalette.fromOrdinal(state.getInt(KEY_PALETTE, 0)),
                revision = state.getInt(KEY_REVISION, 0),
            )
        }

        setContentView(buildUi())
        val density = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        stageHost = StageHost(this, stageFrame, density)
        applyConfig()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_KIND, config.kind.ordinal)
        outState.putInt(KEY_SCALE, config.yScale.ordinal)
        outState.putInt(KEY_PALETTE, config.palette.ordinal)
        outState.putInt(KEY_REVISION, config.revision)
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
        for ((kind, button) in kindButtons) {
            styleButton(button, selected = kind == config.kind, enabled = true)
        }
        for ((palette, button) in paletteButtons) {
            styleButton(button, selected = palette == config.palette, enabled = true)
        }

        val cartesian = config.kind.isCartesian
        scaleButton.isEnabled = cartesian
        scaleButton.text = if (cartesian) {
            "Y-Axis: ${config.yScale.label}"
        } else {
            "Y-Axis: N/A"
        }
        styleButton(
            scaleButton,
            selected = cartesian && config.yScale == ShowcaseScale.Log10,
            enabled = cartesian,
        )

        updateDataButton.text = String.format(Locale.US, "Update Data (#%d)", config.revision)

        val m = stageHost.lastMetrics
        chartTitleText.text = config.kind.title
        statusText.text = String.format(
            Locale.US,
            "Kind: %s | Scale: %s | Palette: %s | Rev: %d | Datums: %d | Spec: %dB",
            config.kind.label,
            config.effectiveScaleLabel,
            config.palette.label,
            config.revision,
            m.datumCount,
            m.byteCount,
        )
        subtitleText.text = config.kind.subtitle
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
                text = "NativeView Charts Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvChartsAndroidComponent + NvSceneRenderer (nv.chart, ChartPainter, flat ChartSpec)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val stageCard = makeCard("Live Chart Stage")
        chartTitleText = TextView(this).apply {
            tag = TAG_CHART_TITLE
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(theme.primaryText)
            setPadding(0, 0, 0, dp(6))
        }
        stageCard.addView(chartTitleText)

        stageFrame = FrameLayout(this).apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#09090B"))
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
                    stageFrame.removeCallbacks(pendingResizeRunnable)
                    stageFrame.post(pendingResizeRunnable)
                }
            }
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(220)),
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

        val kindCard = makeCard("Chart Kind (All 7)")
        val row1 = ShowcaseKind.entries.take(4).map { kind ->
            makeControlButton(kind.label, kind.tag) {
                updateConfig(config.copy(kind = kind))
            }.also { kindButtons[kind] = it }
        }
        val row2 = ShowcaseKind.entries.drop(4).map { kind ->
            makeControlButton(kind.label, kind.tag) {
                updateConfig(config.copy(kind = kind))
            }.also { kindButtons[kind] = it }
        }
        kindCard.addView(makeButtonRow(row1))
        kindCard.addView(makeButtonRow(row2))
        column.addView(kindCard)

        val paletteCard = makeCard("Palette")
        paletteCard.addView(
            makeButtonRow(
                ShowcasePalette.entries.map { palette ->
                    makeControlButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        column.addView(paletteCard)

        val controlsCard = makeCard("Y-Axis Scale & Live Data")
        scaleButton = makeControlButton("Y-Axis: Linear", TAG_BTN_SCALE) {
            updateConfig(config.toggleScale())
        }
        updateDataButton = makeControlButton("Update Data (#0)", TAG_BTN_UPDATE_DATA) {
            updateConfig(config.nextRevision())
        }
        val resetBtn = makeControlButton("Reset Data", TAG_BTN_RESET_DATA) {
            updateConfig(config.resetRevision())
        }
        controlsCard.addView(makeButtonRow(listOf(scaleButton, updateDataButton, resetBtn)))
        column.addView(controlsCard)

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
            styleButton(this, selected = false, enabled = true)
            setOnClickListener { onClick() }
        }

    private fun styleButton(button: Button, selected: Boolean, enabled: Boolean) {
        val textColor = when {
            !enabled -> theme.buttonDisabledText
            selected -> theme.buttonSelectedText
            else -> theme.buttonText
        }
        val bgColor = when {
            !enabled -> theme.buttonDisabledBg
            selected -> theme.buttonSelectedBg
            else -> theme.buttonBg
        }
        button.setTextColor(textColor)
        button.background = GradientDrawable().apply {
            setColor(bgColor)
            cornerRadius = dp(8).toFloat()
        }
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt().coerceAtLeast(1)

    companion object {
        const val TAG_ROOT = "charts_showcase_root"
        const val TAG_STAGE = "charts_stage"
        const val TAG_CHART_TITLE = "charts_title"
        const val TAG_STATUS = "charts_status"
        const val TAG_SUBTITLE = "charts_subtitle"
        const val TAG_BTN_SCALE = "btn_toggle_scale"
        const val TAG_BTN_UPDATE_DATA = "btn_update_data"
        const val TAG_BTN_RESET_DATA = "btn_reset_data"

        private const val KEY_KIND = "charts.kind"
        private const val KEY_SCALE = "charts.scale"
        private const val KEY_PALETTE = "charts.palette"
        private const val KEY_REVISION = "charts.revision"
    }
}
