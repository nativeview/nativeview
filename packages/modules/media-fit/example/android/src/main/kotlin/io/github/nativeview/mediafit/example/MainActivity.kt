package io.github.nativeview.mediafit.example

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.util.TypedValue
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.roundToInt

/**
 * Standalone zero-AndroidX Android Views showcase for `nativeview-media-fit-android`
 * (`NvMediaFitValues` + `MediaFitPlacement`).
 */
class MainActivity : Activity() {
    var state: ShowcaseState = ShowcaseState()
        private set

    var evaluation: FitEvaluation = state.evaluate()
        private set

    lateinit var stageView: MediaFitStageView
        private set

    lateinit var summaryText: TextView
        private set

    lateinit var telemetryText: TextView
        private set

    val fitButtons = LinkedHashMap<FitPreset, Button>()
    val samplingButtons = LinkedHashMap<SamplingPreset, Button>()
    val sourceButtons = LinkedHashMap<SourcePreset, Button>()
    val containerButtons = LinkedHashMap<ContainerPreset, Button>()
    val maxEdgeButtons = LinkedHashMap<MaxEdgePreset, Button>()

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
                text = "nativeview-media-fit · Android Showcase"
                setTextColor(Color.rgb(248, 250, 252))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
                setTypeface(null, Typeface.BOLD)
            },
        )

        summaryText = TextView(this).apply {
            setTextColor(Color.rgb(56, 189, 248))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, dp(10f))
        }
        root.addView(summaryText)

        fun addChipRow(label: String, populate: (LinearLayout) -> Unit) {
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(0, dp(2f), 0, dp(4f))
            }
            val lbl = TextView(this).apply {
                text = label
                setTextColor(Color.rgb(148, 163, 184))
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                layoutParams = LinearLayout.LayoutParams(dp(72f), ViewGroup.LayoutParams.WRAP_CONTENT)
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

        fun makeChipButton(label: String, onClick: () -> Unit): Button = Button(this).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(10f), dp(4f), dp(10f), dp(4f))
            minWidth = 0
            minimumWidth = 0
            minHeight = dp(32f)
            minimumHeight = dp(32f)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                marginEnd = dp(6f)
            }
            setOnClickListener { onClick() }
        }

        addChipRow("Fit") { row ->
            for (preset in FitPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(fit = preset)) }
                fitButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Sampling") { row ->
            for (preset in SamplingPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(sampling = preset)) }
                samplingButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Source") { row ->
            for (preset in SourcePreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(source = preset)) }
                sourceButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("Box") { row ->
            for (preset in ContainerPreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(container = preset)) }
                containerButtons[preset] = btn
                row.addView(btn)
            }
        }

        addChipRow("MaxEdge") { row ->
            for (preset in MaxEdgePreset.entries) {
                val btn = makeChipButton(preset.label) { updateState(state.copy(maxEdge = preset)) }
                maxEdgeButtons[preset] = btn
                row.addView(btn)
            }
        }

        val stageWell = FrameLayout(this).apply {
            val pad = dp(12f)
            setPadding(pad, pad, pad, pad)
            background = GradientDrawable().apply {
                setColor(Color.rgb(15, 23, 42))
                setStroke(dp(1f), Color.rgb(51, 65, 85))
                cornerRadius = dp(10f).toFloat()
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                topMargin = dp(10f)
                bottomMargin = dp(10f)
            }
        }

        stageView = MediaFitStageView(this)
        stageWell.addView(
            stageView,
            FrameLayout.LayoutParams(
                dp(state.container.width.toFloat()),
                dp(state.container.height.toFloat()),
                Gravity.CENTER,
            ),
        )
        root.addView(stageWell)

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
        telemetryCard.addView(telemetryText)
        root.addView(telemetryCard)

        setContentView(scroll)
        applyState()
    }

    fun updateState(next: ShowcaseState) {
        state = next
        applyState()
    }

    private fun applyState() {
        val eval = state.evaluate()
        evaluation = eval

        val lp = stageView.layoutParams as? FrameLayout.LayoutParams
        if (lp != null) {
            val wPx = dp(state.container.width.toFloat())
            val hPx = dp(state.container.height.toFloat())
            if (lp.width != wPx || lp.height != hPx) {
                lp.width = wPx
                lp.height = hPx
                stageView.layoutParams = lp
            }
        }
        stageView.applyEvaluation(eval)
        summaryText.text = eval.summaryLine()
        telemetryText.text = eval.telemetryText()
        refreshChipStyles()
    }

    private fun refreshChipStyles() {
        fun <T> styleGroup(buttons: Map<T, Button>, selected: T) {
            val radius = dp(6f).toFloat()
            val stroke = dp(1f)
            for ((key, btn) in buttons) {
                val active = key == selected
                btn.setTextColor(if (active) Color.rgb(15, 23, 42) else Color.rgb(226, 232, 240))
                btn.background = GradientDrawable().apply {
                    setColor(if (active) Color.rgb(56, 189, 248) else Color.rgb(30, 41, 59))
                    setStroke(stroke, if (active) Color.rgb(125, 211, 252) else Color.rgb(71, 85, 105))
                    cornerRadius = radius
                }
            }
        }
        styleGroup(fitButtons, state.fit)
        styleGroup(samplingButtons, state.sampling)
        styleGroup(sourceButtons, state.source)
        styleGroup(containerButtons, state.container)
        styleGroup(maxEdgeButtons, state.maxEdge)
    }

    override fun onDestroy() {
        if (::stageView.isInitialized) {
            stageView.dispose()
        }
        super.onDestroy()
    }
}
