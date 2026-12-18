package io.github.nativeview.datetext.example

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
 * [io.github.nativeview.modules.datetext.NvDateTextAndroidComponent] inside
 * [io.github.nativeview.android.NvSceneRenderer] across all 6 `DateTextMode`s (primary display +
 * live 6-mode comparison strip), all 5 timestamp presets, all 3 UTC reference epochs (including
 * pre-1970 negative Unix timestamps), and `-60s` / `+60s` / `Reset` target nudging.
 */
class MainActivity : Activity() {
    var config: ShowcaseConfig = ShowcaseConfig()
        private set

    lateinit var stageHost: StageHost
        private set

    private lateinit var ui: ShowcaseViews
    private lateinit var stageFrame: StageFrame
    private lateinit var statusText: TextView
    private lateinit var metadataText: TextView
    private lateinit var compareLegendText: TextView
    private lateinit var descriptionText: TextView
    private val modeButtons = LinkedHashMap<ShowcaseMode, Button>()
    private val presetButtons = LinkedHashMap<ShowcasePreset, Button>()
    private val epochButtons = LinkedHashMap<ShowcaseEpoch, Button>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = ShowcaseViews(this)

        savedInstanceState?.let { state ->
            config = ShowcaseConfig(
                mode = ShowcaseMode.fromOrdinal(state.getInt(KEY_MODE, ShowcaseMode.BoundedCountdown.ordinal)),
                preset = ShowcasePreset.fromOrdinal(state.getInt(KEY_PRESET, ShowcasePreset.SoonFuture.ordinal)),
                epoch = ShowcaseEpoch.fromOrdinal(state.getInt(KEY_EPOCH, ShowcaseEpoch.LeapDay2024.ordinal)),
                nudgeS = state.getLong(KEY_NUDGE, 0L),
            )
        }

        setContentView(buildUi())
        stageHost = StageHost(this, stageFrame, ui.density)
        applyConfig()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt(KEY_MODE, config.mode.ordinal)
        outState.putInt(KEY_PRESET, config.preset.ordinal)
        outState.putInt(KEY_EPOCH, config.epoch.ordinal)
        outState.putLong(KEY_NUDGE, config.nudgeS)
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
        for ((mode, button) in modeButtons) {
            ui.styleToggle(button, mode == config.mode)
        }
        for ((preset, button) in presetButtons) {
            ui.styleToggle(button, preset == config.preset)
        }
        for ((epoch, button) in epochButtons) {
            ui.styleToggle(button, epoch == config.epoch)
        }

        val anchor = config.epoch.epochS
        val spec = config.primarySpec()
        val clockState = if (spec.isTimeVarying()) "live" else "static"
        statusText.text = String.format(
            Locale.US,
            "Mode: %s | ISO: %s | Clock: %s | Ref: %s",
            config.mode.label,
            spec.iso8601Label(),
            clockState,
            spec.formatAt(anchor),
        )
        metadataText.text = String.format(
            Locale.US,
            "start=%d target=%d fallback=\"%s\" nudge=%+ds",
            spec.startEpochS,
            spec.targetEpochS,
            spec.fallback,
            config.nudgeS,
        )
        val row1 = ShowcaseMode.entries.take(3).joinToString(" | ") { m ->
            "${m.label}: ${config.specFor(m).formatAt(anchor)}"
        }
        val row2 = ShowcaseMode.entries.drop(3).joinToString(" | ") { m ->
            "${m.label}: ${config.specFor(m).formatAt(anchor)}"
        }
        compareLegendText.text = "$row1\n$row2"
        descriptionText.text = config.mode.description
    }

    private fun buildUi(): View {
        val page = ui.page(
            TAG_ROOT,
            "NativeView DateText Showcase",
            "NvDateTextAndroidComponent + NvSceneRenderer (6 DateTextModes, DateTextCanvasPainter)",
        )
        val column = page.column

        val stageCard = ui.card("Primary DateText & 6-Mode Live Strip")
        stageFrame = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyConfig()
        }.apply {
            tag = TAG_STAGE
            setBackgroundColor(Color.parseColor("#0F172A"))
        }
        stageCard.addView(
            stageFrame,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ui.dp(168)),
        )
        statusText = ui.statusText(TAG_STATUS)
        metadataText = TextView(this).apply {
            tag = TAG_METADATA
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(ui.theme.secondaryText)
            setPadding(0, 0, 0, ui.dp(4))
        }
        compareLegendText = TextView(this).apply {
            tag = TAG_COMPARE_LEGEND
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(ui.theme.secondaryText)
            setPadding(0, 0, 0, ui.dp(4))
        }
        descriptionText = ui.captionText(TAG_DESCRIPTION)
        stageCard.addView(statusText)
        stageCard.addView(metadataText)
        stageCard.addView(compareLegendText)
        stageCard.addView(descriptionText)
        column.addView(stageCard)

        val modeCard = ui.card("DateText Mode (All 6)")
        modeCard.addView(
            ui.buttonRow(
                ShowcaseMode.entries.take(3).map { mode ->
                    ui.toggleButton(mode.label, mode.tag) {
                        updateConfig(config.selectMode(mode))
                    }.also { modeButtons[mode] = it }
                },
            ),
        )
        modeCard.addView(
            ui.buttonRow(
                ShowcaseMode.entries.drop(3).map { mode ->
                    ui.toggleButton(mode.label, mode.tag) {
                        updateConfig(config.selectMode(mode))
                    }.also { modeButtons[mode] = it }
                },
            ),
        )
        column.addView(modeCard)

        val presetCard = ui.card("Timestamp Preset (All 5)")
        presetCard.addView(
            ui.buttonRow(
                ShowcasePreset.entries.take(3).map { preset ->
                    ui.toggleButton(preset.label, preset.tag) {
                        updateConfig(config.selectPreset(preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        presetCard.addView(
            ui.buttonRow(
                ShowcasePreset.entries.drop(3).map { preset ->
                    ui.toggleButton(preset.label, preset.tag) {
                        updateConfig(config.selectPreset(preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        column.addView(presetCard)

        val epochAndNudgeCard = ui.card("Reference UTC Epoch & Target Nudge")
        epochAndNudgeCard.addView(
            ui.buttonRow(
                ShowcaseEpoch.entries.map { epoch ->
                    ui.toggleButton(epoch.label, epoch.tag) {
                        updateConfig(config.selectEpoch(epoch))
                    }.also { epochButtons[epoch] = it }
                },
            ),
        )
        epochAndNudgeCard.addView(
            ui.buttonRow(
                listOf(
                    ui.toggleButton("-60s", TAG_BTN_NUDGE_MINUS) {
                        updateConfig(config.nudgeBy(-NUDGE_STEP_S))
                    },
                    ui.toggleButton("+60s", TAG_BTN_NUDGE_PLUS) {
                        updateConfig(config.nudgeBy(NUDGE_STEP_S))
                    },
                    ui.toggleButton("Reset", TAG_BTN_NUDGE_RESET) {
                        updateConfig(config.resetNudge())
                    },
                ),
            ),
        )
        column.addView(epochAndNudgeCard)

        return page.root
    }

    companion object {
        const val TAG_ROOT = "datetext_showcase_root"
        const val TAG_STAGE = "datetext_stage"
        const val TAG_STATUS = "datetext_status"
        const val TAG_METADATA = "datetext_metadata"
        const val TAG_COMPARE_LEGEND = "datetext_compare_legend"
        const val TAG_DESCRIPTION = "datetext_description"
        const val TAG_BTN_NUDGE_MINUS = "btn_nudge_minus"
        const val TAG_BTN_NUDGE_PLUS = "btn_nudge_plus"
        const val TAG_BTN_NUDGE_RESET = "btn_nudge_reset"

        private const val KEY_MODE = "datetext.mode"
        private const val KEY_PRESET = "datetext.preset"
        private const val KEY_EPOCH = "datetext.epoch"
        private const val KEY_NUDGE = "datetext.nudge"
    }
}
