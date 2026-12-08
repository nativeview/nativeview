package io.github.nativeview.nativecomponent.example

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import io.github.nativeview.modules.nativecomponent.NvNativeComponentFactory
import io.github.nativeview.modules.nativecomponent.NvNativeComponentSupport
import java.util.Locale
import kotlin.math.roundToInt

/**
 * Interactive Android `View` for `RatingCard` (`specs/RatingCardNativeComponent.ts`).
 *
 * Updates all child views and card styling in place when [applyProps] is called so
 * `NvNativeComponentAndroidComponent` preserves view identity across prop updates.
 */
class RatingCardView(
    context: Context,
    initialProps: RatingCardProps,
    emitter: NvNativeComponentFactory.Emitter,
) : LinearLayout(context) {
    private var activeEmitter: NvNativeComponentFactory.Emitter? = emitter

    var currentProps: RatingCardProps = initialProps
        private set

    var updateCount: Int = 0
        private set

    var accentArgb: Int = resolveAccentArgb(initialProps)
        private set

    var isReleased: Boolean = false
        private set

    val hasActiveEmitter: Boolean
        get() = activeEmitter != null

    val titleView: TextView
    val variantBadge: TextView
    val modeBadge: TextView
    val detailView: TextView
    val scoreView: TextView
    val resetButton: Button

    private val starsContainer: LinearLayout
    private val mutableStarButtons = ArrayList<Button>()
    val starButtons: List<Button>
        get() = mutableStarButtons

    private val cardBackground = GradientDrawable()
    private val resetButtonBackground = GradientDrawable()

    init {
        orientation = VERTICAL
        val padH = dp(12f)
        val padV = dp(10f)
        setPadding(padH, padV, padH, padV)
        cardBackground.cornerRadius = dp(10f).toFloat()
        background = cardBackground

        val headerRow = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        titleView = TextView(context).apply {
            setTextColor(Color.rgb(248, 250, 252))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            setTypeface(null, Typeface.BOLD)
            layoutParams = LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        variantBadge = makeBadge()
        modeBadge = makeBadge().apply {
            (layoutParams as MarginLayoutParams).marginStart = dp(6f)
        }
        headerRow.addView(titleView)
        headerRow.addView(variantBadge)
        headerRow.addView(modeBadge)
        addView(headerRow)

        detailView = TextView(context).apply {
            setTextColor(Color.rgb(148, 163, 184))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.MONOSPACE
            setPadding(0, dp(4f), 0, dp(4f))
        }
        addView(detailView)

        val actionRow = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(6f)
            }
        }
        starsContainer = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            layoutParams = LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        }
        scoreView = TextView(context).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setTypeface(Typeface.MONOSPACE, Typeface.BOLD)
            setPadding(dp(8f), 0, dp(8f), 0)
        }
        val spacer = View(context).apply {
            layoutParams = LayoutParams(0, 1, 1f)
        }
        resetButtonBackground.cornerRadius = dp(6f).toFloat()
        resetButtonBackground.setColor(Color.rgb(30, 41, 59))
        resetButton = Button(context).apply {
            text = "Reset"
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            minWidth = 0
            minimumWidth = 0
            minHeight = 0
            minimumHeight = 0
            val hp = dp(10f)
            val vp = dp(6f)
            setPadding(hp, vp, hp, vp)
            background = resetButtonBackground
            setOnClickListener { emitReset() }
        }
        actionRow.addView(starsContainer)
        actionRow.addView(scoreView)
        actionRow.addView(spacer)
        actionRow.addView(resetButton)
        addView(actionRow)

        render(initialProps)
    }

    fun applyProps(next: RatingCardProps) {
        if (isReleased) return
        currentProps = next
        updateCount += 1
        render(next)
    }

    internal fun releaseState() {
        isReleased = true
        activeEmitter = null
        resetButton.setOnClickListener(null)
        for (btn in mutableStarButtons) {
            btn.setOnClickListener(null)
        }
    }

    private fun emitStar(star: Int) {
        val props = currentProps
        val emit = activeEmitter
        if (isReleased || !props.interactive || emit == null) return
        emit.emit(
            EVENT_ON_RATE,
            ShowcaseCodec.encodeRateEvent(
                rating = star,
                previousRating = props.rating,
                source = EVENT_SOURCE_ANDROID_VIEWS,
            ),
        )
    }

    private fun emitReset() {
        val props = currentProps
        val emit = activeEmitter
        if (isReleased || !props.interactive || emit == null) return
        emit.emit(EVENT_ON_RESET, null)
    }

    private fun render(props: RatingCardProps) {
        val accent = resolveAccentArgb(props)
        accentArgb = accent

        val cardFill = if (props.isCompact) Color.rgb(22, 30, 46) else Color.rgb(17, 24, 39)
        cardBackground.setColor(cardFill)
        cardBackground.setStroke(dp(2f), accent)

        val padH = dp(12f)
        val padV = if (props.isCompact) dp(8f) else dp(10f)
        setPadding(padH, padV, padH, padV)

        titleView.text = props.title

        variantBadge.text = props.variant
        (variantBadge.background as GradientDrawable).setColor(Color.rgb(51, 65, 85))

        modeBadge.text = if (props.interactive) "interactive" else "readonly"
        (modeBadge.background as GradientDrawable).setColor(
            if (props.interactive) Color.rgb(20, 83, 45) else Color.rgb(71, 85, 105),
        )

        detailView.visibility = if (props.isCompact) View.GONE else View.VISIBLE
        detailView.text = String.format(
            Locale.US,
            "Score %d/%d | opacity %.2f | updates %d",
            props.rating,
            props.maxRating,
            props.highlightOpacity,
            updateCount,
        )

        ensureStarButtons(props.maxRating)
        for (i in mutableStarButtons.indices) {
            val star = i + 1
            val btn = mutableStarButtons[i]
            val filled = star <= props.rating
            btn.text = if (filled) "★" else "☆"
            btn.isEnabled = props.interactive
            btn.setTextColor(
                when {
                    !props.interactive -> Color.rgb(100, 116, 139)
                    filled -> accent
                    else -> Color.rgb(148, 163, 184)
                },
            )
            val starBg = btn.background as GradientDrawable
            starBg.setColor(if (filled) Color.rgb(30, 41, 59) else Color.rgb(15, 23, 42))
            starBg.setStroke(dp(1f), if (filled && props.interactive) accent else Color.rgb(51, 65, 85))
        }

        scoreView.text = "${props.rating}/${props.maxRating}"
        scoreView.setTextColor(accent)

        resetButton.isEnabled = props.interactive
        resetButton.setTextColor(if (props.interactive) Color.rgb(248, 250, 252) else Color.rgb(100, 116, 139))
        resetButtonBackground.setStroke(dp(1f), if (props.interactive) accent else Color.rgb(71, 85, 105))
    }

    private fun ensureStarButtons(count: Int) {
        if (mutableStarButtons.size == count) return
        starsContainer.removeAllViews()
        mutableStarButtons.clear()
        for (star in 1..count) {
            val btn = Button(context).apply {
                isAllCaps = false
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
                minWidth = 0
                minimumWidth = 0
                minHeight = 0
                minimumHeight = 0
                val hp = dp(8f)
                val vp = dp(4f)
                setPadding(hp, vp, hp, vp)
                background = GradientDrawable().apply {
                    cornerRadius = dp(6f).toFloat()
                }
                layoutParams = LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply {
                    if (star > 1) marginStart = dp(4f)
                }
                contentDescription = "Rate $star"
                setOnClickListener { emitStar(star) }
            }
            mutableStarButtons.add(btn)
            starsContainer.addView(btn)
        }
    }

    private fun makeBadge(): TextView = TextView(context).apply {
        setTextColor(Color.rgb(248, 250, 252))
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
        val hp = dp(8f)
        val vp = dp(2f)
        setPadding(hp, vp, hp, vp)
        background = GradientDrawable().apply {
            cornerRadius = dp(12f).toFloat()
        }
        layoutParams = LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    }

    private fun dp(value: Float): Int {
        val d = resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
        return (value * d).roundToInt().coerceAtLeast(1)
    }

    companion object {
        fun resolveAccentArgb(props: RatingCardProps): Int {
            val base = NvNativeComponentSupport.argb(props.accentColor)
            val alpha = (Color.alpha(base) * props.highlightOpacity).roundToInt().coerceIn(38, 255)
            return Color.argb(alpha, Color.red(base), Color.green(base), Color.blue(base))
        }
    }
}

/**
 * [NvNativeComponentFactory] registered under `"RatingCard"` in `NvNativeComponentRegistry`.
 *
 * Tracks creation and release counts so lifecycle tests can assert zero view recreation on prop
 * updates and zero leaked views after teardown.
 */
class RatingCardFactory : NvNativeComponentFactory {
    var createdCount: Int = 0
        private set

    var releasedCount: Int = 0
        private set

    val liveCount: Int
        get() = createdCount - releasedCount

    override fun create(
        context: Context,
        props: ByteArray,
        emit: NvNativeComponentFactory.Emitter,
    ): View {
        createdCount += 1
        return RatingCardView(context, ShowcaseCodec.decodeRatingCardProps(props), emit)
    }

    override fun update(view: View, props: ByteArray) {
        val card = view as? RatingCardView ?: return
        card.applyProps(ShowcaseCodec.decodeRatingCardProps(props))
    }

    override fun release(view: View) {
        val card = view as? RatingCardView ?: return
        if (!card.isReleased) {
            releasedCount += 1
            card.releaseState()
        }
    }
}
