package io.github.nativeview.compose

import android.graphics.Paint
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.platform.InspectorInfo
import io.github.nativeview.android.internal.NvBlendModes
import io.github.nativeview.android.internal.NvMaskPainter
import io.github.nativeview.host.generated.NvMaskImageView
import io.github.nativeview.host.generated.NvRuntimeAbi

private class NvMixBlendModeNode : Modifier.Node(), DrawModifierNode {
    private val paint = Paint()
    private var blends = false

    fun set(mode: Int): NvMixBlendModeNode = apply { blends = NvBlendModes.apply(paint, mode) }

    override fun ContentDrawScope.draw() {
        if (!blends) return drawContent() // This Android version has no such mode.
        val canvas = drawContext.canvas.nativeCanvas
        val saved = canvas.saveLayer(null, paint)
        try {
            drawContent()
        } finally {
            canvas.restoreToCount(saved)
        }
    }
}

private data class NvMixBlendModeElement(val mode: Int) : ModifierNodeElement<NvMixBlendModeNode>() {
    override fun create(): NvMixBlendModeNode = NvMixBlendModeNode().set(mode)
    override fun update(node: NvMixBlendModeNode) { node.set(mode).invalidateDraw() }
    override fun InspectorInfo.inspectableProperties() { name = "nvMixBlendMode"; properties["mode"] = mode }
}

private class NvMaskImageNode(mask: NvMaskImageView) : Modifier.Node(), DrawModifierNode {
    private val painter = NvMaskPainter().apply { update(mask) }

    fun set(mask: NvMaskImageView) { if (painter.update(mask)) invalidateDraw() }

    override fun ContentDrawScope.draw() {
        val canvas = drawContext.canvas.nativeCanvas
        if (painter.isCutout()) {
            val saved = canvas.save()
            try {
                painter.clipOut(canvas, 0f, 0f, size.width, size.height, density)
                drawContent()
            } finally {
                canvas.restoreToCount(saved)
            }
            return
        }
        drawContent()
        painter.paint(canvas, 0f, 0f, size.width, size.height)
    }
}

private data class NvMaskImageElement(val mask: NvMaskImageView) : ModifierNodeElement<NvMaskImageNode>() {
    override fun create(): NvMaskImageNode = NvMaskImageNode(mask)
    override fun update(node: NvMaskImageNode) { node.set(mask) }
    override fun InspectorInfo.inspectableProperties() { name = "nvMaskImage" }
}

/** Blends a node and its subtree with what is behind it (`Visual::mix_blend_mode`, not `NORMAL`). */
internal fun Modifier.nvMixBlendMode(mode: Int): Modifier = then(NvMixBlendModeElement(mode))

/** Applies `Visual::mask_image` (zero offscreen layer for `MASK_IMAGE_TAG_CUTOUT` subtractive masks). */
internal fun Modifier.nvMaskImage(mask: NvMaskImageView): Modifier =
    if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT) {
        then(NvMaskImageElement(mask))
    } else {
        graphicsLayer {
            compositingStrategy = CompositingStrategy.Offscreen
            clip = true
        }.then(NvMaskImageElement(mask))
    }
