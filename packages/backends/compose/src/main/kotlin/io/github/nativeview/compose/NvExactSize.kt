package io.github.nativeview.compose

import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp

/**
 * Sizes the content to exactly [widthDp] x [heightDp], whatever the parent's constraints: the
 * runtime already laid the node out, and CSS lets a box overflow its parent (`overflow: visible`),
 * so a child larger than its parent (or a child of a zero-size wrapper) keeps its own size and
 * draws past the parent's bounds, placed at the parent's top start. `Modifier.size` would clamp
 * it to the parent instead (a 0 x 0 wrapper would hide its whole subtree).
 */
internal fun Modifier.nvExactSize(widthDp: Float, heightDp: Float): Modifier = layout { measurable, constraints ->
    val w = widthDp.coerceAtLeast(0f).dp.roundToPx()
    val h = heightDp.coerceAtLeast(0f).dp.roundToPx()
    // A size past what `Constraints` can encode keeps its height (the long axis of a page).
    val placeable = measurable.measure(Constraints.fitPrioritizingHeight(w, w, h, h))
    layout(constraints.constrainWidth(w), constraints.constrainHeight(h)) { placeable.place(0, 0) }
}
