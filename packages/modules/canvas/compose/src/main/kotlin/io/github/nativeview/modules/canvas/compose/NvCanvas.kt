package io.github.nativeview.modules.canvas.compose

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import java.nio.ByteBuffer

/**
 * Standalone Jetpack Compose 2D vector canvas rendering flat `nv.res.draw_list` bytes directly
 * via [NvDrawListPainter] with zero NativeView scene or controller dependency.
 */
@Composable
fun NvCanvas(
    drawList: ByteArray?,
    modifier: Modifier = Modifier,
) {
    val painter = remember { NvDrawListPainter() }
    Canvas(modifier = modifier) {
        if (drawList != null && drawList.isNotEmpty()) {
            painter.draw(this, drawList)
        }
    }
}

/** Standalone Jetpack Compose canvas overload accepting a [ByteBuffer]. */
@Composable
fun NvCanvas(
    drawList: ByteBuffer?,
    modifier: Modifier = Modifier,
) {
    val painter = remember { NvDrawListPainter() }
    Canvas(modifier = modifier) {
        if (drawList != null && drawList.hasRemaining()) {
            painter.draw(this, drawList.duplicate())
        }
    }
}
