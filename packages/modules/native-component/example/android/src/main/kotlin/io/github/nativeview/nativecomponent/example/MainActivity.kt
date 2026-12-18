package io.github.nativeview.nativecomponent.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import io.github.nativeview.showcase.StageFrame
import io.github.nativeview.showcase.addChipRow
import io.github.nativeview.showcase.chipButton
import io.github.nativeview.showcase.safeDensity
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android Views showcase for `nativeview-native-component-android`
 * (`NvNativeComponentAndroidComponent` + `NvNativeComponentRegistry` + `RatingCardFactory` +
 * `LegacyUnregisteredBanner` placeholder inside `NvSceneRenderer`).
 */
class MainActivity : Activity() {
    var state: ShowcaseState = ShowcaseState()
        private set

    lateinit var stageHost: StageHost
        private set

    lateinit var stageContainer: StageFrame
        private set

    lateinit var propsText: TextView
        private set

    lateinit var telemetryText: TextView
        private set

    lateinit var lastOpText: TextView
        private set

    lateinit var interactiveButton: Button
        private set

    lateinit var variantButton: Button
        private set

    lateinit var titleButton: Button
        private set

    lateinit var cycleAccentButton: Button
        private set

    val accentButtons = LinkedHashMap<AccentPreset, Button>()

    private fun dp(value: Float): Int =
        (value * safeDensity(this)).roundToInt().coerceAtLeast(1)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.rgb(11, 17, 32))
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16f)
            setPadding(pad, pad, pad, pad)
        }
        scroll.addView(
            root,
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        root.addView(
            TextView(this).apply {
                text = "nativeview-native-component · Android Showcase"
                setTextColor(Color.rgb(248, 250, 252))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                setTypeface(null, Typeface.BOLD)
            },
        )

        propsText = TextView(this).apply {
            setTextColor(Color.rgb(56, 189, 248))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, dp(10f))
        }
        root.addView(propsText)

        root.addChipRow("Props") { row ->
            interactiveButton = chipButton("Interactive: On") { updateState(state.toggleInteractive()) }
            variantButton = chipButton("Variant: detailed") { updateState(state.cycleVariant()) }
            titleButton = chipButton("Cycle Title") { updateState(state.cycleTitle()) }
            row.addView(interactiveButton)
            row.addView(variantButton)
            row.addView(titleButton)
        }

        root.addChipRow("Accent") { row ->
            for (preset in AccentPreset.entries) {
                val btn = chipButton(preset.label) { updateState(state.selectAccent(preset)) }
                accentButtons[preset] = btn
                row.addView(btn)
            }
            cycleAccentButton = chipButton("Cycle Accent") { updateState(state.cycleAccent()) }
            row.addView(cycleAccentButton)
        }

        stageContainer = StageFrame(this, StageHost.DEFAULT_STAGE_WIDTH_DP, StageHost.DEFAULT_STAGE_HEIGHT_DP) {
            if (::stageHost.isInitialized && !stageHost.isDisposed) applyState()
        }.apply {
            setBackgroundColor(Color.rgb(11, 17, 32))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(StageHost.DEFAULT_STAGE_HEIGHT_DP),
            ).apply {
                topMargin = dp(10f)
                bottomMargin = dp(10f)
            }
        }
        root.addView(stageContainer)

        val telemetryCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12f)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(Color.rgb(30, 41, 59))
                setStroke(dp(1f), Color.rgb(51, 65, 85))
                cornerRadius = dp(10f).toFloat()
            }
        }
        telemetryText = TextView(this).apply {
            setTextColor(Color.rgb(248, 250, 252))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
        }
        lastOpText = TextView(this).apply {
            setTextColor(Color.rgb(203, 213, 225))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, 0)
        }
        telemetryCard.addView(telemetryText)
        telemetryCard.addView(lastOpText)
        root.addView(telemetryCard)

        stageHost = StageHost(
            context = this,
            stageRoot = stageContainer,
            rawDensity = safeDensity(this),
            onRate = { event -> updateState(state.onHostRate(event)) },
            onReset = { updateState(state.onHostReset()) },
        )

        setContentView(scroll)
        applyState()
    }

    fun updateState(next: ShowcaseState) {
        state = next
        applyState()
    }

    private fun applyState() {
        stageHost.apply(state, stageContainer.widthDp, stageContainer.heightDp)
        refreshChrome()
    }

    private fun refreshChrome() {
        propsText.text = state.propsSummary()
        interactiveButton.text = if (state.interactive) "Interactive: On" else "Interactive: Off"
        variantButton.text = "Variant: ${state.variant}"
        telemetryText.text = state.eventsSummary()
        lastOpText.text = "Last op: ${state.lastOp}"
    }

    override fun onDestroy() {
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }
}
