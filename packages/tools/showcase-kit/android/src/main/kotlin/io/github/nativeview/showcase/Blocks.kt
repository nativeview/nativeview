package io.github.nativeview.showcase

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.util.TypedValue
import android.view.ViewGroup
import android.widget.Button
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.roundToInt

// Platform-styled (unthemed) building blocks: section titles, monospace output blocks, and
// horizontally scrolling button rows.

private fun Context.px(dp: Float): Int = (dp * resources.displayMetrics.density).roundToInt()

/** A bold section heading of [sizeSp]. */
fun Context.sectionTitle(text: String, sizeSp: Float): TextView = TextView(this).apply {
    this.text = text
    textSize = sizeSp
    setTypeface(typeface, Typeface.BOLD)
    setPadding(0, px(12f), 0, px(4f))
}

/** A padded monospace output block tagged [viewTag]. */
fun Context.monospaceBlock(viewTag: String): TextView = TextView(this).apply {
    tag = viewTag
    typeface = Typeface.MONOSPACE
    textSize = 12f
    setPadding(px(8f), px(6f), px(8f), px(6f))
}

/** A horizontally scrolling row of `(label, tag)` buttons; a click passes its tag to [onClick]. */
fun Context.tagButtonRow(buttons: List<Pair<String, String>>, onClick: (String) -> Unit): HorizontalScrollView {
    val scroll = HorizontalScrollView(this).apply {
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        )
    }
    val row = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
    for ((label, viewTag) in buttons) {
        row.addView(
            Button(this).apply {
                text = label
                tag = viewTag
                setOnClickListener { onClick(viewTag) }
            },
        )
    }
    scroll.addView(row)
    return scroll
}

/** A compact 12sp chip button. */
fun Context.chipButton(text: String, onClick: () -> Unit): Button = Button(this).apply {
    this.text = text
    isAllCaps = false
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
    setOnClickListener { onClick() }
}

/** Appends a row to this column: a fixed-width [label] and a scrolling strip that [populate] fills. */
fun LinearLayout.addChipRow(label: String, populate: (LinearLayout) -> Unit) {
    val row = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        setPadding(0, context.px(2f), 0, context.px(4f))
    }
    row.addView(
        TextView(context).apply {
            text = label
            setTextColor(Color.rgb(148, 163, 184))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            layoutParams = LinearLayout.LayoutParams(context.px(64f), ViewGroup.LayoutParams.WRAP_CONTENT)
        },
    )
    val scroll = HorizontalScrollView(context).apply {
        isHorizontalScrollBarEnabled = false
        layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
    }
    val strip = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL }
    populate(strip)
    scroll.addView(strip)
    row.addView(scroll)
    addView(row)
}
