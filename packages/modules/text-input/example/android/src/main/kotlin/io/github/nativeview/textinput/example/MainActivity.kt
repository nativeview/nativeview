package io.github.nativeview.textinput.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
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

    lateinit var stageContainer: FrameLayout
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

    private val pendingResizeRunnable = Runnable {
        if (!isDestroyed && !isFinishing && ::stageHost.isInitialized && !stageHost.isDisposed) {
            applyState()
        }
    }

    private fun safeDensity(): Float =
        resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f

    private fun dp(value: Float): Int =
        (value * safeDensity()).roundToInt().coerceAtLeast(1)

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

        fun addChipRow(label: String, populate: (LinearLayout) -> Unit) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                setPadding(0, dp(2f), 0, dp(4f))
            }
            val lbl = TextView(this).apply {
                text = label
                setTextColor(Color.rgb(148, 163, 184))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                layoutParams = LinearLayout.LayoutParams(dp(64f), ViewGroup.LayoutParams.WRAP_CONTENT)
            }
            row.addView(lbl)
            val hs = HorizontalScrollView(this).apply {
                isHorizontalScrollBarEnabled = false
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            }
            val inner = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            populate(inner)
            hs.addView(inner)
            row.addView(hs)
            root.addView(row)
        }

        fun makeButton(text: String, onClick: () -> Unit): Button = Button(this).apply {
            this.text = text
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setOnClickListener { onClick() }
        }

        addChipRow("Preset") { row ->
            for (preset in FieldPreset.entries) {
                val btn = makeButton(preset.label) { updateState(state.selectPreset(preset)) }
                presetButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Options") { row ->
            secureButton = makeButton("Secure: Off") { updateState(state.toggleSecure()) }
            multilineButton = makeButton("Multiline: Off") { updateState(state.toggleMultiline()) }
            readOnlyButton = makeButton("Read Only: Off") { updateState(state.toggleReadOnly()) }
            spansButton = makeButton("Styled Spans: Off") { updateState(state.toggleSpans()) }
            row.addView(secureButton)
            row.addView(multilineButton)
            row.addView(readOnlyButton)
            row.addView(spansButton)
        }

        addChipRow("Value") { row ->
            resetButton = makeButton("Reset") { updateState(state.resetToPreset()) }
            clearButton = makeButton("Clear") { updateState(state.clearValue()) }
            row.addView(resetButton)
            row.addView(clearButton)
        }

        stageContainer = FrameLayout(this).apply {
            setBackgroundColor(Color.rgb(11, 17, 32))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                dp(StageHost.DEFAULT_STAGE_HEIGHT_DP),
            ).apply {
                topMargin = dp(10f)
                bottomMargin = dp(10f)
            }
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if (::stageHost.isInitialized && !stageHost.isDisposed && (r - l != or - ol || b - t != ob - ot)) {
                    removeCallbacks(pendingResizeRunnable)
                    post(pendingResizeRunnable)
                }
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
            rawDensity = safeDensity(),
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
        val density = safeDensity()
        val wDp = if (stageContainer.width > 0) stageContainer.width / density else StageHost.DEFAULT_STAGE_WIDTH_DP
        val hDp = if (stageContainer.height > 0) stageContainer.height / density else StageHost.DEFAULT_STAGE_HEIGHT_DP
        stageHost.apply(state, wDp, hDp)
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
        if (::stageContainer.isInitialized) {
            stageContainer.removeCallbacks(pendingResizeRunnable)
        }
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }
}
