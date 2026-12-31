package io.github.nativeview.compose

import android.graphics.Canvas
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asComposePath
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.node.CompositionLocalConsumerModifierNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.node.currentValueOf
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.platform.InspectorInfo
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.internal.NvBoxContour
import io.github.nativeview.android.internal.NvBoxOutline
import io.github.nativeview.android.internal.NvBoxPainter
import io.github.nativeview.android.internal.NvOutlinePainter
import io.github.nativeview.android.internal.NvShadowMaskCache
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.generated.NvTables

/** Surface-scoped LRU cache of blurred `ALPHA_8` outer shadow masks shared across Compose boxes. */
internal val LocalNvShadowMaskCache = staticCompositionLocalOf<NvShadowMaskCache?> { null }

/** The outline this box's paint, clips, and focus ring follow; [previous] when it did not change. */
internal fun NvBox.outline(density: Float, previous: NvBoxOutline? = null): NvBoxOutline =
    NvBoxOutline.of(borderShape?.bytes, radius, continuousCorners, density, previous)

/** A box outline as a clip [Shape]: painting and hit-testing end there. */
internal data class NvContourShape(val outline: NvBoxOutline) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val contour = NvBoxContour()
        if (!contour.resolve(outline, 0f, 0f, size.width, size.height, 0f)) return Outline.Generic(Path())
        val r = contour.cornerRadius()
        if (r < 0f) return Outline.Generic(contour.path().asComposePath())
        val box = contour.rect().run { Rect(left, top, right, bottom) }
        return if (r == 0f) Outline.Rectangle(box) else Outline.Rounded(RoundRect(box, CornerRadius(r, r)))
    }
}

/** What a paint component draws into its box, and where. */
internal data class NvComponentPaint(val layer: NvComposePaintLayer, val draw: DrawScope.() -> Unit)

/**
 * Paints a box around its content with the painters Android Views uses. From back to front: shadows,
 * fill, `BEFORE_BORDERS` paint, borders, content, `FOREGROUND` paint, focus ring and outline.
 */
private class NvBoxNode : Modifier.Node(), DrawModifierNode, CompositionLocalConsumerModifierNode {
    private val painter = NvBoxPainter()
    private val outlinePainter = NvOutlinePainter()
    private val borders = BoxBorders.Resolved()
    private val paddingBox = NvBoxContour()
    private var outline: NvBoxOutline? = null
    private var clipsContent = false
    private var ownsChrome = false
    private var component: NvComponentPaint? = null

    override fun onAttach() {
        painter.setShadowMaskCache(currentValueOf(LocalNvShadowMaskCache))
    }

    override fun onDetach() {
        painter.setShadowMaskCache(null)
    }

    fun set(e: NvBoxElement): NvBoxNode {
        if (isAttached) painter.setShadowMaskCache(currentValueOf(LocalNvShadowMaskCache))
        val box = e.box
        val shape = box.outline(e.density, outline)
        outline = shape
        clipsContent = box.clipsOverflow
        ownsChrome = e.ownsChrome
        component = e.component
        val followCurve = box.borderCornerJoin == NvTables.Values.BorderCornerJoin.FOLLOW_CURVE
        BoxBorders.resolve(
            box.borderWidth, box.borderColor, box.borderStyle, box.boxBorders, box.isRtl, followCurve, borders,
        )
        painter.update(shape, box.backgroundFill, box.background, borders, box.boxShadows)
        outlinePainter.update(shape, box.outlineColor, box.outlineWidth, box.outlineOffset, box.outlineStyle, borders)
        return this
    }

    override fun ContentDrawScope.draw() {
        val canvas = drawContext.canvas.nativeCanvas
        val w = size.width
        val h = size.height
        if (ownsChrome) {
            drawContent()
        } else {
            painter.paintBackground(canvas, 0f, 0f, w, h)
            drawComponent(NvComposePaintLayer.BEFORE_BORDERS, canvas)
            painter.paintBorders(canvas, 0f, 0f, w, h)
            drawChildren(canvas, w, h)
            drawComponent(NvComposePaintLayer.FOREGROUND, canvas)
        }
        outlinePainter.paint(canvas, 0f, 0f, w, h)
    }

    /** Children of a clipping box end inside its borders; a press counts up to the box's own edge. */
    private fun ContentDrawScope.drawChildren(canvas: Canvas, w: Float, h: Float) {
        // Without borders the clip after this node is the same one.
        if (!clipsContent || !painter.hasInsetPaddingBox()) return drawContent()
        if (!painter.resolvePaddingBox(paddingBox, 0f, 0f, w, h)) return
        val saved = canvas.save()
        paddingBox.clip(canvas)
        drawContent()
        canvas.restoreToCount(saved)
    }

    private fun DrawScope.drawComponent(layer: NvComposePaintLayer, canvas: Canvas) {
        val paint = component?.takeIf { it.layer == layer } ?: return
        val saved = canvas.save()
        if (clipsContent || outline?.isCurved == true) painter.clipToOutline(canvas, 0f, 0f, size.width, size.height)
        paint.draw(this)
        canvas.restoreToCount(saved)
    }
}

private data class NvBoxElement(
    val box: NvBox,
    val density: Float,
    val ownsChrome: Boolean,
    val component: NvComponentPaint?,
) : ModifierNodeElement<NvBoxNode>() {
    override fun create(): NvBoxNode = NvBoxNode().set(this)
    override fun update(node: NvBoxNode) { node.set(this).invalidateDraw() }
    override fun InspectorInfo.inspectableProperties() { name = "nvBox"; properties["box"] = box }
}

private val NvBox.hasOutline: Boolean
    get() = outlineWidth > 0f && outlineStyle != NvTables.Values.BorderStyle.NONE && (outlineColor ushr 24) != 0

private val NvBox.isPlain: Boolean
    get() = (background ushr 24) == 0 && backgroundFill == null && boxBorders == null && borderShape == null &&
        boxShadows == null && !(borderWidth > 0f) && !(radius > 0f) && !clipsOverflow && !hasOutline

/** `clip-path`, box paint, and overflow clip of a node; an unstyled box adds nothing. */
internal fun Modifier.nvBox(box: NvBox, density: Float, component: NvComponentPaint? = null): Modifier {
    var m = this
    box.clipPath?.let { m = m.clip(NvContourShape(NvBoxOutline.of(it.bytes, 0f, false, density, null))) }
    if (component == null && box.isPlain) return m
    m = m.then(NvBoxElement(box, density, ownsChrome = false, component))
    if (box.clipsOverflow) m = m.clip(NvContourShape(box.outline(density)))
    return m
}

/** Focus ring and outline of a native component that paints its own box. */
internal fun Modifier.nvOutline(box: NvBox, density: Float): Modifier =
    if (box.hasOutline || box.boxBorders?.hasRing() == true) then(NvBoxElement(box, density, ownsChrome = true, null)) else this
