package io.github.nativeview.nativecomponent.example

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
 * Standalone zero-AndroidX Android Views showcase for `nativeview-native-component-android`
 * (`NvNativeComponentAndroidComponent` + `NvNativeComponentRegistry` + `RatingCardFactory` +
 * `LegacyUnregisteredBanner` placeholder inside `NvSceneRenderer`).
 */
class MainActivity : Activity() {
    var state: ShowcaseState = ShowcaseState()
        private set

    lateinit var stageHost: StageHost
        private set

    lateinit var stageContainer: FrameLayout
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

        addChipRow("Props") { row ->
            interactiveButton = makeButton("Interactive: On") { updateState(state.toggleInteractive()) }
            variantButton = makeButton("Variant: detailed") { updateState(state.cycleVariant()) }
            titleButton = makeButton("Cycle Title") { updateState(state.cycleTitle()) }
            row.addView(interactiveButton)
            row.addView(variantButton)
            row.addView(titleButton)
        }

        addChipRow("Accent") { row ->
            for (preset in AccentPreset.entries) {
                val btn = makeButton(preset.label) { updateState(state.selectAccent(preset)) }
                accentButtons[preset] = btn
                row.addView(btn)
            }
            cycleAccentButton = makeButton("Cycle Accent") { updateState(state.cycleAccent()) }
            row.addView(cycleAccentButton)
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
            rawDensity = safeDensity(),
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
        val density = safeDensity()
        val wDp = if (stageContainer.width > 0) stageContainer.width / density else StageHost.DEFAULT_STAGE_WIDTH_DP
        val hDp = if (stageContainer.height > 0) stageContainer.height / density else StageHost.DEFAULT_STAGE_HEIGHT_DP
        stageHost.apply(state, wDp, hDp)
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
        if (::stageContainer.isInitialized) {
            stageContainer.removeCallbacks(pendingResizeRunnable)
        }
        if (::stageHost.isInitialized) {
            stageHost.dispose()
        }
        super.onDestroy()
    }
}
