package io.github.nativeview.charts.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import io.github.nativeview.showcase.ShowcaseViews
import io.github.nativeview.showcase.StageFrame
import java.util.Locale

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

    private lateinit var ui: ShowcaseViews
    private lateinit var stageFrame: StageFrame
    private lateinit var chartTitleText: TextView
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val kindButtons = LinkedHashMap<ShowcaseKind, Button>()
    private val paletteButtons = LinkedHashMap<ShowcasePalette, Button>()
    private lateinit var scaleButton: Button
    private lateinit var updateDataButton: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

        savedInstanceState?.let { state ->
            config = ShowcaseConfig(
                kind = ShowcaseKind.fromOrdinal(state.getInt(KEY_KIND, 0)),
                yScale = ShowcaseScale.fromOrdinal(state.getInt(KEY_SCALE, 0)),
                palette = ShowcasePalette.fromOrdinal(state.getInt(KEY_PALETTE, 0)),
                revision = state.getInt(KEY_REVISION, 0),
            )
        }

        setContentView(buildUi())
        stageHost = StageHost(this, stageFrame, ui.density)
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
        stageHost.apply(config, stageFrame.widthDp, stageFrame.heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((kind, button) in kindButtons) {
            ui.styleToggle(button, selected = kind == config.kind, enabled = true)
        }
        for ((palette, button) in paletteButtons) {
            ui.styleToggle(button, selected = palette == config.palette, enabled = true)
        }

        val cartesian = config.kind.isCartesian
        scaleButton.isEnabled = cartesian
        scaleButton.text = if (cartesian) {
            "Y-Axis: ${config.yScale.label}"
        } else {
            "Y-Axis: N/A"
        }
        ui.styleToggle(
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
        val page = ui.page(
            TAG_ROOT,
            "NativeView Charts Showcase",
            "NvChartsAndroidComponent + NvSceneRenderer (nv.chart, ChartPainter, flat ChartSpec)",
        )
        val column = page.column

        val stageCard = ui.card("Live Chart Stage")
        chartTitleText = TextView(this).apply {
            tag = TAG_CHART_TITLE
            textSize = 13f
            setTypeface(null, Typeface.BOLD)
            setTextColor(ui.theme.primaryText)
            setPadding(0, 0, 0, ui.dp(6))
        }
        stageCard.addView(chartTitleText)

        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#09090B"))
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(220)),
        )
        statusText = ui.statusText(TAG_STATUS)
        subtitleText = ui.captionText(TAG_SUBTITLE)
        stageCard.addView(statusText)
        stageCard.addView(subtitleText)
        column.addView(stageCard)

        val kindCard = ui.card("Chart Kind (All 7)")
        val row1 = ShowcaseKind.entries.take(4).map { kind ->
            ui.toggleButton(kind.label, kind.tag) {
                updateConfig(config.copy(kind = kind))
            }.also { kindButtons[kind] = it }
        }
        val row2 = ShowcaseKind.entries.drop(4).map { kind ->
            ui.toggleButton(kind.label, kind.tag) {
                updateConfig(config.copy(kind = kind))
            }.also { kindButtons[kind] = it }
        }
        kindCard.addView(ui.buttonRow(row1))
        kindCard.addView(ui.buttonRow(row2))
        column.addView(kindCard)

        val paletteCard = ui.card("Palette")
        paletteCard.addView(
            ui.buttonRow(
                ShowcasePalette.entries.map { palette ->
                    ui.toggleButton(palette.label, palette.tag) {
                        updateConfig(config.copy(palette = palette))
                    }.also { paletteButtons[palette] = it }
                },
            ),
        )
        column.addView(paletteCard)

        val controlsCard = ui.card("Y-Axis Scale & Live Data")
        scaleButton = ui.toggleButton("Y-Axis: Linear", TAG_BTN_SCALE) {
            updateConfig(config.toggleScale())
        }
        updateDataButton = ui.toggleButton("Update Data (#0)", TAG_BTN_UPDATE_DATA) {
            updateConfig(config.nextRevision())
        }
        val resetBtn = ui.toggleButton("Reset Data", TAG_BTN_RESET_DATA) {
            updateConfig(config.resetRevision())
        }
        controlsCard.addView(ui.buttonRow(listOf(scaleButton, updateDataButton, resetBtn)))
        column.addView(controlsCard)

        return page.root
    }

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
