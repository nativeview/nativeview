package io.github.nativeview.gauge.example

import android.app.Activity
import android.graphics.Color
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

    private lateinit var ui: ShowcaseViews
    private lateinit var stageFrame: StageFrame
    private lateinit var statusText: TextView
    private lateinit var subtitleText: TextView
    private val stepButtons = LinkedHashMap<ShowcaseStep, Button>()
    private val tintButtons = LinkedHashMap<ShowcaseTint, Button>()
    private lateinit var rangeButton: Button
    private lateinit var styleButton: Button

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

        savedInstanceState?.let { state ->
            config = ShowcaseConfig(
                step = ShowcaseStep.fromOrdinal(state.getInt(KEY_STEP, ShowcaseStep.P50.ordinal)),
                range = ShowcaseRange.fromOrdinal(state.getInt(KEY_RANGE, 0)),
                tint = ShowcaseTint.fromOrdinal(state.getInt(KEY_TINT, 0)),
                capacityStyle = state.getBoolean(KEY_CAPACITY, false),
            )
        }

        setContentView(buildUi())
        stageHost = StageHost(this, stageFrame, ui.density)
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
        for ((step, button) in stepButtons) {
            ui.styleToggle(button, step == config.step)
        }
        for ((tint, button) in tintButtons) {
            ui.styleToggle(button, tint == config.tint)
        }

        rangeButton.text = "Range: ${config.range.label}"
        ui.styleToggle(rangeButton, config.range == ShowcaseRange.Thermal)

        styleButton.text = if (config.capacityStyle) {
            "Style: Capacity"
        } else {
            "Style: Standard"
        }
        ui.styleToggle(styleButton, config.capacityStyle)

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
        val page = ui.page(
            TAG_ROOT,
            "NativeView Gauge Showcase",
            "NvGaugeAndroidComponent + NvSceneRenderer (circular & linear nv.gauge, GaugeCanvasPainter)",
        )
        val column = page.column

        val stageCard = ui.card("Live Circular & Linear Gauges")
        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0F172A"))
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(160)),
        )
        statusText = ui.statusText(TAG_STATUS)
        subtitleText = ui.captionText(TAG_SUBTITLE)
        stageCard.addView(statusText)
        stageCard.addView(subtitleText)
        column.addView(stageCard)

        val stepCard = ui.card("Fill Step (0%–100%)")
        stepCard.addView(
            ui.buttonRow(
                ShowcaseStep.entries.map { step ->
                    ui.toggleButton(step.label, step.tag) {
                        updateConfig(config.copy(step = step))
                    }.also { stepButtons[step] = it }
                },
            ),
        )
        column.addView(stepCard)

        val modeCard = ui.card("Range & Gauge Style")
        rangeButton = ui.toggleButton("Range: 0..100%", TAG_BTN_RANGE) {
            updateConfig(config.toggleRange())
        }
        styleButton = ui.toggleButton("Style: Standard", TAG_BTN_STYLE) {
            updateConfig(config.toggleCapacityStyle())
        }
        modeCard.addView(ui.buttonRow(listOf(rangeButton, styleButton)))
        column.addView(modeCard)

        val tintCard = ui.card("Tint (Explicit vs Inherited Typography Color)")
        tintCard.addView(
            ui.buttonRow(
                ShowcaseTint.entries.map { tint ->
                    ui.toggleButton(tint.label, tint.tag) {
                        updateConfig(config.copy(tint = tint))
                    }.also { tintButtons[tint] = it }
                },
            ),
        )
        column.addView(tintCard)

        return page.root
    }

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
