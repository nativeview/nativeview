package io.github.nativeview.showcase

import android.content.Context
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** The scrolling root of a showcase screen and the column its cards go into. */
class ShowcasePage(val root: ScrollView, val column: LinearLayout)

/** Themed Android Views building blocks of the module example apps: pages, cards, buttons, inputs. */
class ShowcaseViews(val context: Context, val theme: ShowcaseTheme = ShowcaseTheme.of(context)) {
    /** Display density, `1` when the platform reports a non-finite or non-positive one. */
    val density: Float = safeDensity(context)

    fun dp(value: Int): Int = (value * density).toInt().coerceAtLeast(1)

    /** A scrolling page tagged [rootTag] with a bold [title] and a secondary [subtitle] line. */
    fun page(rootTag: String, title: String, subtitle: String): ShowcasePage {
        val root = ScrollView(context).apply {
            tag = rootTag
            // Apply just the insets the window or parent hasn't consumed.
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                setOnApplyWindowInsetsListener { view, insets ->
                    val bars = insets.getInsets(
                        android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout(),
                    )
                    view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                    insets
                }
            } else {
                fitsSystemWindows = true
            }
            setBackgroundColor(theme.rootBg)
        }
        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }
        root.addView(column, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        column.addView(
            TextView(context).apply {
                text = title
                textSize = 20f
                setTextColor(theme.primaryText)
                setTypeface(null, Typeface.BOLD)
            },
        )
        column.addView(
            TextView(context).apply {
                text = subtitle
                textSize = 12f
                setTextColor(theme.secondaryText)
                setPadding(0, dp(4), 0, dp(12))
            },
        )
        return ShowcasePage(root, column)
    }

    /** A rounded, bordered vertical card headed by [title]. */
    fun card(title: String): LinearLayout {
        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(12)
            setPadding(pad, pad, pad, pad)
            background = rounded(theme.cardBg, dp(10), theme.cardBorder)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(12) }
        }
        card.addView(
            TextView(context).apply {
                text = title
                textSize = 14f
                setTypeface(null, Typeface.BOLD)
                setTextColor(theme.primaryText)
                setPadding(0, 0, 0, dp(8))
            },
        )
        return card
    }

    /** A selectable control button tagged [viewTag]; restyle it with [styleToggle]. */
    fun toggleButton(label: String, viewTag: String, onClick: () -> Unit): Button =
        Button(context).apply {
            text = label
            tag = viewTag
            isAllCaps = false
            // Flat toggles sit flush inside the row, which clips raised shadows.
            stateListAnimator = null
            elevation = 0f
            textSize = 12f
            styleToggle(this, selected = false)
            setOnClickListener { onClick() }
        }

    /** Paints [button] as selected, plain, or disabled. */
    fun styleToggle(button: Button, selected: Boolean, enabled: Boolean = true) {
        button.isSelected = selected
        button.setTextColor(
            when {
                !enabled -> theme.buttonDisabledText
                selected -> theme.buttonSelectedText
                else -> theme.buttonText
            },
        )
        val bg = when {
            !enabled -> theme.buttonDisabledBg
            selected -> theme.buttonSelectedBg
            else -> theme.buttonBg
        }
        button.background = rounded(bg, dp(8))
    }

    /** [buttons] sharing one row in equal widths. */
    fun buttonRow(buttons: List<Button>): LinearLayout {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(6) }
        }
        for ((index, button) in buttons.withIndex()) {
            row.addView(
                button,
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                    if (index > 0) marginStart = dp(6)
                },
            )
        }
        return row
    }

    /** A bordered action button described as `btn:<label>` for UI tests. */
    fun button(label: String, onClick: () -> Unit): Button =
        Button(context).apply {
            text = label
            contentDescription = "btn:$label"
            textSize = 11f
            isAllCaps = false
            setTextColor(theme.buttonText)
            val hPad = dp(8)
            val vPad = dp(6)
            setPadding(hPad, vPad, hPad, vPad)
            minHeight = dp(36)
            minimumHeight = dp(36)
            background = rounded(theme.buttonBg, dp(6), theme.cardBorder)
            setOnClickListener { onClick() }
        }

    /** One [button] per `(label, action)` pair, sharing a row in equal widths. */
    fun actionRow(actions: List<Pair<String, () -> Unit>>): LinearLayout {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, dp(4), 0, dp(4))
        }
        for ((label, action) in actions) {
            row.addView(
                button(label, action).apply {
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply {
                        marginEnd = dp(4)
                    }
                },
            )
        }
        return row
    }

    /** A single-line input described as [description], prefilled with [initialValue]. */
    fun input(description: String, initialValue: String, hint: String): EditText =
        EditText(context).apply {
            contentDescription = description
            setText(initialValue)
            this.hint = hint
            setSingleLine(true)
            setTextColor(theme.primaryText)
            setHintTextColor(theme.hintText)
            val hPad = dp(10)
            val vPad = dp(8)
            setPadding(hPad, vPad, hPad, vPad)
            background = rounded(theme.inputBg, dp(6), theme.inputBorder)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = dp(8) }
        }

    /** A monospace primary-text line tagged [viewTag] for live status output. */
    fun statusText(viewTag: String): TextView =
        TextView(context).apply {
            tag = viewTag
            textSize = 12f
            typeface = Typeface.MONOSPACE
            setTextColor(theme.primaryText)
            setPadding(0, dp(8), 0, dp(4))
        }

    /** A small secondary-text line tagged [viewTag]. */
    fun captionText(viewTag: String): TextView =
        TextView(context).apply {
            tag = viewTag
            textSize = 11f
            setTextColor(theme.secondaryText)
        }

    private fun rounded(fill: Int, radius: Int, stroke: Int? = null): GradientDrawable =
        GradientDrawable().apply {
            setColor(fill)
            if (stroke != null) setStroke(dp(1), stroke)
            cornerRadius = radius.toFloat()
        }
}

/** Display density of [context], `1` when the platform reports a non-finite or non-positive one. */
fun safeDensity(context: Context): Float =
    context.resources.displayMetrics.density.takeIf { it.isFinite() && it > 0f } ?: 1f
