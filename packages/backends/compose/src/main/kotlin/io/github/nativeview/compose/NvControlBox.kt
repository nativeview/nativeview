package io.github.nativeview.compose

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.Rgba

/**
 * Paints a native control's `nv.visual` box around it: the background (when [fill]), the border,
 * and the corner radius clip. A box with none of them leaves the modifier unchanged.
 */
fun Modifier.nvControlBox(box: NvBox, fill: Boolean = true): Modifier {
    val paintsFill = fill && (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    if (!paintsFill && !stroke && box.radius <= 0f) return this
    val shape: Shape = if (box.radius > 0f) RoundedCornerShape(box.radius.dp) else RectangleShape
    var m = this
    if (paintsFill) m = m.background(Color(Rgba.toArgb(box.background)), shape)
    if (stroke) m = m.border(box.borderWidth.dp, Color(Rgba.toArgb(box.borderColor)), shape)
    if (box.radius > 0f) m = m.clip(shape)
    return m
}
