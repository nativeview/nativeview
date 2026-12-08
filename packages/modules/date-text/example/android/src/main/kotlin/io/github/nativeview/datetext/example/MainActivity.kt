package io.github.nativeview.datetext.example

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

    private lateinit var theme: UiTheme
    private lateinit var stageFrame: FrameLayout
    private lateinit var statusText: TextView
    private lateinit var metadataText: TextView
    private lateinit var compareLegendText: TextView
    private lateinit var descriptionText: TextView
    private val modeButtons = LinkedHashMap<ShowcaseMode, Button>()
    private val presetButtons = LinkedHashMap<ShowcasePreset, Button>()
    private val epochButtons = LinkedHashMap<ShowcaseEpoch, Button>()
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
                mode = ShowcaseMode.fromOrdinal(state.getInt(KEY_MODE, ShowcaseMode.BoundedCountdown.ordinal)),
                preset = ShowcasePreset.fromOrdinal(state.getInt(KEY_PRESET, ShowcasePreset.SoonFuture.ordinal)),
                epoch = ShowcaseEpoch.fromOrdinal(state.getInt(KEY_EPOCH, ShowcaseEpoch.LeapDay2024.ordinal)),
                nudgeS = state.getLong(KEY_NUDGE, 0L),
            )
        }

        setContentView(buildUi())
        stageHost = StageHost(this, stageFrame, safeDensity())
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
        val density = safeDensity()
        val widthDp = if (stageFrame.width > 0) stageFrame.width / density else StageHost.DEFAULT_STAGE_WIDTH_DP
        val heightDp = if (stageFrame.height > 0) stageFrame.height / density else StageHost.DEFAULT_STAGE_HEIGHT_DP
        stageHost.apply(config, widthDp, heightDp)
        refreshUi()
    }

    private fun refreshUi() {
        for ((mode, button) in modeButtons) {
            styleButton(button, mode == config.mode)
        }
        for ((preset, button) in presetButtons) {
            styleButton(button, preset == config.preset)
        }
        for ((epoch, button) in epochButtons) {
            styleButton(button, epoch == config.epoch)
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
                text = "NativeView DateText Showcase"
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(this).apply {
                text = "NvDateTextAndroidComponent + NvSceneRenderer (6 DateTextModes, DateTextCanvasPainter)"
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )

        val stageCard = makeCard("Primary DateText & 6-Mode Live Strip")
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
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(168)),
        )
        statusText = TextView(this).apply {
            tag = TAG_STATUS
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.primaryText)
            setPadding(0, dp(8), 0, dp(4))
        }
        metadataText = TextView(this).apply {
            tag = TAG_METADATA
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.secondaryText)
            setPadding(0, 0, 0, dp(4))
        }
        compareLegendText = TextView(this).apply {
            tag = TAG_COMPARE_LEGEND
            textSize = 11f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.secondaryText)
            setPadding(0, 0, 0, dp(4))
        }
        descriptionText = TextView(this).apply {
            tag = TAG_DESCRIPTION
            textSize = 11f
            setTextColor(theme.secondaryText)
        }
        stageCard.addView(statusText)
        stageCard.addView(metadataText)
        stageCard.addView(compareLegendText)
        stageCard.addView(descriptionText)
        column.addView(stageCard)

        val modeCard = makeCard("DateText Mode (All 6)")
        modeCard.addView(
            makeButtonRow(
                ShowcaseMode.entries.take(3).map { mode ->
                    makeControlButton(mode.label, mode.tag) {
                        updateConfig(config.selectMode(mode))
                    }.also { modeButtons[mode] = it }
                },
            ),
        )
        modeCard.addView(
            makeButtonRow(
                ShowcaseMode.entries.drop(3).map { mode ->
                    makeControlButton(mode.label, mode.tag) {
                        updateConfig(config.selectMode(mode))
                    }.also { modeButtons[mode] = it }
                },
            ),
        )
        column.addView(modeCard)

        val presetCard = makeCard("Timestamp Preset (All 5)")
        presetCard.addView(
            makeButtonRow(
                ShowcasePreset.entries.take(3).map { preset ->
                    makeControlButton(preset.label, preset.tag) {
                        updateConfig(config.selectPreset(preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        presetCard.addView(
            makeButtonRow(
                ShowcasePreset.entries.drop(3).map { preset ->
                    makeControlButton(preset.label, preset.tag) {
                        updateConfig(config.selectPreset(preset))
                    }.also { presetButtons[preset] = it }
                },
            ),
        )
        column.addView(presetCard)

        val epochAndNudgeCard = makeCard("Reference UTC Epoch & Target Nudge")
        epochAndNudgeCard.addView(
            makeButtonRow(
                ShowcaseEpoch.entries.map { epoch ->
                    makeControlButton(epoch.label, epoch.tag) {
                        updateConfig(config.selectEpoch(epoch))
                    }.also { epochButtons[epoch] = it }
                },
            ),
        )
        epochAndNudgeCard.addView(
            makeButtonRow(
                listOf(
                    makeControlButton("-60s", TAG_BTN_NUDGE_MINUS) {
                        updateConfig(config.nudgeBy(-NUDGE_STEP_S))
                    },
                    makeControlButton("+60s", TAG_BTN_NUDGE_PLUS) {
                        updateConfig(config.nudgeBy(NUDGE_STEP_S))
                    },
                    makeControlButton("Reset", TAG_BTN_NUDGE_RESET) {
                        updateConfig(config.resetNudge())
                    },
                ),
            ),
        )
        column.addView(epochAndNudgeCard)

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

    private fun safeDensity(): Float =
        resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f

    private fun dp(value: Int): Int = (value * safeDensity()).toInt().coerceAtLeast(1)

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
