package io.github.nativeview.textinput.example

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
 * Standalone zero-AndroidX Android Views showcase for `nativeview-text-input`
 * (`NvTextInputAndroidComponent` + `NvEditText` + `NvTextInputSpans` + `NvSceneRenderer`).
 */
class MainActivity : Activity() {
    var state: ShowcaseState = ShowcaseState()
        private set

    lateinit var stageHost: StageHost
        private set

    lateinit var stageContainer: StageFrame
        private set

    lateinit var modeText: TextView
        private set

    lateinit var telemetryText: TextView
        private set

    lateinit var previewText: TextView
        private set

    val presetButtons = LinkedHashMap<FieldPreset, Button>()
    lateinit var secureButton: Button
        private set
    lateinit var multilineButton: Button
        private set
    lateinit var readOnlyButton: Button
        private set
    lateinit var spansButton: Button
        private set
    lateinit var resetButton: Button
        private set
    lateinit var clearButton: Button
        private set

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
                text = "nativeview-text-input · Android Showcase"
                setTextColor(Color.rgb(248, 250, 252))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                setTypeface(null, Typeface.BOLD)
            },
        )

        modeText = TextView(this).apply {
            setTextColor(Color.rgb(56, 189, 248))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, dp(10f))
        }
        root.addView(modeText)

        root.addChipRow("Preset") { row ->
            for (preset in FieldPreset.entries) {
                val btn = chipButton(preset.label) { updateState(state.selectPreset(preset)) }
                presetButtons[preset] = btn
                row.addView(btn)
            }
        }

        root.addChipRow("Options") { row ->
            secureButton = chipButton("Secure: Off") { updateState(state.toggleSecure()) }
            multilineButton = chipButton("Multiline: Off") { updateState(state.toggleMultiline()) }
            readOnlyButton = chipButton("Read Only: Off") { updateState(state.toggleReadOnly()) }
            spansButton = chipButton("Styled Spans: Off") { updateState(state.toggleSpans()) }
            row.addView(secureButton)
            row.addView(multilineButton)
            row.addView(readOnlyButton)
            row.addView(spansButton)
        }

        root.addChipRow("Value") { row ->
            resetButton = chipButton("Reset") { updateState(state.resetToPreset()) }
            clearButton = chipButton("Clear") { updateState(state.clearValue()) }
            row.addView(resetButton)
            row.addView(clearButton)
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
        previewText = TextView(this).apply {
            setTextColor(Color.rgb(203, 213, 225))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, 0)
        }
        telemetryCard.addView(telemetryText)
        telemetryCard.addView(previewText)
        root.addView(telemetryCard)

        stageHost = StageHost(
            context = this,
            stageRoot = stageContainer,
            rawDensity = safeDensity(this),
            onChange = { nextValue ->
                state = state.onUserChange(nextValue)
                applyState()
            },
            onSubmit = { submitted ->
                state = state.onUserSubmit(submitted)
                refreshChrome()
            },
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
        modeText.text =
            "Preset: ${state.preset.label} | Mode: ${state.effectiveModeLabel} | gen=${state.valueGen}"
        secureButton.text = if (state.secure) "Secure: On" else "Secure: Off"
        multilineButton.text = if (state.multiline) "Multiline: On" else "Multiline: Off"
        readOnlyButton.text = if (state.readOnly) "Read Only: On" else "Read Only: Off"
        spansButton.text = if (state.enableSpans) "Styled Spans: On" else "Styled Spans: Off"
        telemetryText.text =
            "Changes: ${state.changeCount} | Submits: ${state.submitCount} | Chars: ${state.value.length} | Last: ${state.lastEvent}"
        previewText.text = "Value: ${state.valuePreview}"
    }

    override fun onDestroy() {
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }
}
