package io.github.nativeview.compose

import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.Interaction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.LinearGradientShader
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextLayoutResult
import io.github.nativeview.android.internal.NvBoxContour
import io.github.nativeview.android.internal.NvBoxOutline
import io.github.nativeview.android.internal.NvMaskPainter
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.ClipGeometry
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.launch

/**
 * Press/hover/focus overlay clipped strictly to [outline] while leaving [ContentDrawScope.drawContent]
 * (including overflowing child badges) unclipped.
 */
private data class NvClippedIndication(private val outline: NvBoxOutline) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode =
        NvClippedIndicationNode(interactionSource, outline)
}

private class NvClippedIndicationNode(
    private val interactionSource: InteractionSource,
    private val outline: NvBoxOutline,
) : Modifier.Node(), DrawModifierNode {
    private val contour = NvBoxContour()
    private var isPressed = false
    private var isFocused = false

    override fun onAttach() {
        coroutineScope.launch {
            var pressCount = 0; var focusCount = 0
            interactionSource.interactions.collect { interaction ->
                when (interaction) {
                    is PressInteraction.Press -> pressCount++
                    is PressInteraction.Release, is PressInteraction.Cancel -> pressCount = maxOf(0, pressCount - 1)
                    is FocusInteraction.Focus -> focusCount++
                    is FocusInteraction.Unfocus -> focusCount = maxOf(0, focusCount - 1)
                }
                val p = pressCount > 0; val f = focusCount > 0
                if (p != isPressed || f != isFocused) {
                    isPressed = p; isFocused = f
                    invalidateDraw()
                }
            }
        }
    }

    override fun ContentDrawScope.draw() {
        drawContent()
        val alpha = when {
            isPressed -> 0.3f
            isFocused -> 0.1f
            else -> return
        }
        if (!contour.resolve(outline, 0f, 0f, size.width, size.height, 0f)) return
        val canvas = drawContext.canvas.nativeCanvas
        val saved = canvas.save()
        contour.clip(canvas)
        drawRect(color = Color.Black.copy(alpha = alpha), size = size)
        canvas.restoreToCount(saved)
    }
}

/**
 * What of [base] shows on a node: a press, and the focus unless the style of the node has a mark of its own. That may
 * change while the node has the focus. A pointer on the node is up to its styles.
 */
internal data class NvPressIndication(
    private val base: IndicationNodeFactory,
    private val marksFocus: State<Boolean>,
) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = base.create(
        object : InteractionSource {
            override val interactions: Flow<Interaction> = flow {
                var focus: FocusInteraction.Focus? = null
                var isMarked = false
                suspend fun mark(on: Boolean) {
                    val of = focus
                    if (of == null || on == isMarked) return
                    isMarked = on
                    emit(if (on) of else FocusInteraction.Unfocus(of))
                }
                merge(interactionSource.interactions, snapshotFlow { marksFocus.value }).collect { news ->
                    when (news) {
                        is PressInteraction -> emit(news)
                        is FocusInteraction.Unfocus -> { mark(false); focus = null }
                        is FocusInteraction.Focus -> { mark(false); focus = news; mark(marksFocus.value) }
                        is Boolean -> mark(news)
                    }
                }
            }
        },
    )
}

/**
 * Click handler that clips press indication to the box's rounded outline without clipping
 * overflowing children, gates native taps against active `clip-path` / `border_shape`, and
 * preserves focus, press indication, KeyDown-matched keyboard activation (Enter/Space), and
 * accessibility `onClick` semantics.
 *
 * Pure perspective `translate_z` (including enclosing stage `perspective_origin`) runs on Compose's
 * `graphicsLayer` with full transformed pointer hit-bounds; nodes inside a canvas-drawn
 * `drawWithContent` projective/shear matrix subtree (`inCanvasMatrixSubtree`) route pointer taps
 * through the surface-level [nvMatrixHitRouter] so painted regions outside layout bounds are
 * hittable while untransformed layout ghosts never fire.
 */
@Composable
internal fun Modifier.nvClickable(
    node: NvNode,
    scene: NvSceneState,
    visible: Boolean,
    density: Float,
    inCanvasMatrixSubtree: Boolean = false,
    onClick: () -> Unit,
): Modifier {
    if (!visible || node.pointerEventsNone || !node.pressable) return this
    val clip = node.box.clipPath
    val borderShape = node.box.borderShape
    val cutoutMask = node.box.maskImage?.takeIf { it.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT }
    val clippedIndication = if (!node.box.clipsOverflow && (node.box.radius > 0f || borderShape != null)) {
        val outline = remember(borderShape, node.box.radius, node.box.continuousCorners, density) { node.box.outline(density) }
        remember(outline) { NvClippedIndication(outline) }
    } else null
    val look = clippedIndication ?: LocalIndication.current
    val marksFocus = rememberUpdatedState(!node.hasOwnFocusMark)
    val indication = if (look is IndicationNodeFactory) NvPressIndication(look, marksFocus) else look
    val interactionSource = remember(node.id) { MutableInteractionSource() }
    if (clip == null && borderShape == null && cutoutMask == null && !inCanvasMatrixSubtree) {
        return clickable(interactionSource = interactionSource, indication = indication, onClick = onClick)
    }
    if (inCanvasMatrixSubtree) {
        DisposableEffect(scene, node.id, interactionSource) {
            scene.matrixInteractions.put(node.id, interactionSource)
            onDispose {
                if (scene.matrixInteractions.get(node.id) === interactionSource) {
                    scene.matrixInteractions.remove(node.id)
                }
            }
        }
    }
    val base = this
        .semantics { onClick { onClick(); true } }
        .indication(interactionSource, indication)
        .nvKeyActivation(node.id, onClick)
        .focusable(interactionSource = interactionSource)
    // Canvas-matrix subtrees route pointer taps exclusively through surface-level `nvMatrixHitRouter`
    // so painted regions outside layout bounds hit and untransformed layout ghosts never fire.
    if (inCanvasMatrixSubtree) return base
    return base.pointerInput(node.id, clip, borderShape, cutoutMask, density, interactionSource) {
        fun hits(x: Float, y: Float, w: Float, h: Float): Boolean {
            if (clip != null && !BoxShapeNative.containsPointScaled(clip.bytes, x, y, w, h, density)) return false
            if (borderShape != null && !BoxShapeNative.containsPointScaled(borderShape.bytes, x, y, w, h, density)) return false
            if (cutoutMask != null && !NvMaskPainter.containsPoint(cutoutMask, x, y, w, h, density)) return false
            return true
        }
        awaitPointerEventScope {
            var activePress: PressInteraction.Press? = null
            try {
                while (true) {
                    val down = awaitPointerEvent(PointerEventPass.Main).primaryPressDown() ?: continue
                    if (!hits(down.position.x, down.position.y, size.width.toFloat(), size.height.toFloat())) continue
                    down.consume()
                    val press = PressInteraction.Press(down.position)
                    activePress = press
                    interactionSource.tryEmit(press)
                    while (true) {
                        val ev = awaitPointerEvent(PointerEventPass.Main)
                        val cur = ev.changes.firstOrNull { it.id == down.id } ?: break
                        if (cur.pressed) {
                            if (cur.isConsumed) break
                            continue
                        }
                        val inside = !cur.isConsumed &&
                            cur.position.x >= 0f && cur.position.y >= 0f &&
                            cur.position.x <= size.width && cur.position.y <= size.height &&
                            hits(cur.position.x, cur.position.y, size.width.toFloat(), size.height.toFloat())
                        if (inside) {
                            cur.consume()
                            interactionSource.tryEmit(PressInteraction.Release(press))
                            activePress = null
                            onClick()
                        }
                        break
                    }
                    activePress?.let {
                        interactionSource.tryEmit(PressInteraction.Cancel(it))
                        activePress = null
                    }
                }
            } finally {
                activePress?.let {
                    interactionSource.tryEmit(PressInteraction.Cancel(it))
                    activePress = null
                }
            }
        }
    }
}

internal fun KeyEvent.isActivationKey(): Boolean =
    key == Key.Enter || key == Key.NumPadEnter || key == Key.Spacebar || key == Key.DirectionCenter

/** Keyboard default for controls without a Compose clickable, including role-only controls. */
@Composable
internal fun Modifier.nvKeyActivation(id: Int, onClick: () -> Unit): Modifier {
    val armed = remember(id) { arrayOfNulls<Key>(1) }
    return onFocusChanged { if (!it.isFocused) armed[0] = null }.onKeyEvent { event ->
        val key = event.key
        if (!event.isActivationKey()) return@onKeyEvent false
        when (event.type) {
            KeyEventType.KeyDown -> {
                if (event.nativeKeyEvent.repeatCount == 0) armed[0] = key
                true
            }
            KeyEventType.KeyUp -> {
                val matched = armed[0] == key
                armed[0] = null
                if (matched && !event.nativeKeyEvent.isCanceled) onClick()
                matched
            }
            else -> false
        }
    }
}

/** Offscreen-composited `BlendMode.DstIn` fading-edge mask on an overflowing scroll viewport. */
internal fun Modifier.nvFadingEdges(node: NvNode, across: ScrollState, down: ScrollState, density: Float): Modifier {
    val canScrollY = node.scrollsVertically && node.scrollContentHeight > node.height + 0.5f
    val canScrollX = node.scrollsHorizontally && node.scrollContentWidth > node.width + 0.5f
    if (node.fadingEdgeLength <= 0f || (!canScrollX && !canScrollY)) return this
    val pos = FloatArray(4)
    val alp = FloatArray(4)
    val colors = ArrayList<Color>(4).apply { repeat(4) { add(Color.Black) } }
    val stops = ArrayList<Float>(4).apply { repeat(4) { add(0f) } }
    val paint = Paint().apply { blendMode = BlendMode.DstIn }
    var yW = -1f; var yH = -1f; var yScroll = Float.NaN; var yContent = -1f; var yLen = -1f
    var yShader: Shader? = null
    var xW = -1f; var xH = -1f; var xScroll = Float.NaN; var xContent = -1f; var xLen = -1f
    var xShader: Shader? = null
    fun buildShader(horiz: Boolean, scrollPx: Float, contentPx: Float, vpPx: Float, lenPx: Float): Shader? {
        if (!ClipGeometry.FadingEdge.resolveAxisStops(scrollPx, contentPx, vpPx, lenPx, pos, alp)) return null
        for (k in 0 until 4) {
            stops[k] = pos[k]
            colors[k] = if (alp[k] > 0.5f) Color.Black else Color.Transparent
        }
        return LinearGradientShader(
            from = Offset.Zero,
            to = if (horiz) Offset(vpPx, 0f) else Offset(0f, vpPx),
            colors = colors,
            colorStops = stops,
            tileMode = TileMode.Clamp,
        )
    }
    return graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen).drawWithContent {
        drawContent()
        val lenPx = node.fadingEdgeLength * density
        val canvas = drawContext.canvas
        if (canScrollY) {
            val sy = down.value.toFloat()
            val ch = node.scrollContentHeight * density
            if (yW != size.width || yH != size.height || yScroll != sy || yContent != ch || yLen != lenPx) {
                yW = size.width; yH = size.height; yScroll = sy; yContent = ch; yLen = lenPx
                yShader = buildShader(false, sy, ch, size.height, lenPx)
            }
            yShader?.let { sh -> paint.shader = sh; canvas.drawRect(0f, 0f, size.width, size.height, paint) }
        }
        if (canScrollX) {
            val sx = across.value.toFloat()
            val cw = node.scrollContentWidth * density
            if (xW != size.width || xH != size.height || xScroll != sx || xContent != cw || xLen != lenPx) {
                xW = size.width; xH = size.height; xScroll = sx; xContent = cw; xLen = lenPx
                xShader = buildShader(true, sx, cw, size.width, lenPx)
            }
            xShader?.let { sh -> paint.shader = sh; canvas.drawRect(0f, 0f, size.width, size.height, paint) }
        }
        paint.shader = null
    }
}

internal class NvDecoStrokeCache {
    val wavePath: Path = Path()
    private val dotted = HashMap<Int, PathEffect>(4)
    private val dashed = HashMap<Int, PathEffect>(4)

    fun dotted(thick: Float): PathEffect {
        val key = thick.toRawBits()
        dotted[key]?.let { return it }
        if (dotted.size >= 16) dotted.clear()
        return PathEffect.dashPathEffect(floatArrayOf(thick, thick * 1.6f), 0f).also { dotted[key] = it }
    }

    fun dashed(thick: Float): PathEffect {
        val key = thick.toRawBits()
        dashed[key]?.let { return it }
        if (dashed.size >= 16) dashed.clear()
        return PathEffect.dashPathEffect(floatArrayOf(thick * 4f, thick * 2f), 0f).also { dashed[key] = it }
    }
}

private fun DrawScope.strokeStyledRule(
    x0: Float, x1: Float, y: Float, style: Int, color: Color, thick: Float, cache: NvDecoStrokeCache,
) {
    if (x1 <= x0) return
    when (style) {
        NvTables.Values.TextDecorationStyle.DOUBLE -> {
            val off = maxOf(1.5f, thick * 1.4f) * 0.5f
            drawLine(color, Offset(x0, y - off), Offset(x1, y - off), strokeWidth = thick)
            drawLine(color, Offset(x0, y + off), Offset(x1, y + off), strokeWidth = thick)
        }
        NvTables.Values.TextDecorationStyle.DOTTED -> drawLine(
            color, Offset(x0, y), Offset(x1, y), strokeWidth = thick, pathEffect = cache.dotted(thick),
        )
        NvTables.Values.TextDecorationStyle.DASHED -> drawLine(
            color, Offset(x0, y), Offset(x1, y), strokeWidth = thick, pathEffect = cache.dashed(thick),
        )
        NvTables.Values.TextDecorationStyle.WAVY -> {
            val path = cache.wavePath
            path.reset()
            val amp = maxOf(1.5f, thick * 1.25f)
            val half = maxOf(3f, thick * 2.5f)
            path.moveTo(x0, y)
            var x = x0
            var sign = 1f
            while (x < x1) {
                val next = minOf(x + half, x1)
                path.quadraticTo((x + next) * 0.5f, y + sign * amp, next, y)
                x = next
                sign = -sign
            }
            drawPath(path, color = color, style = Stroke(width = thick))
        }
        else -> drawLine(color, Offset(x0, y), Offset(x1, y), strokeWidth = thick)
    }
}

private fun DrawScope.drawLineDeco(
    layout: TextLayoutResult, line: Int, x0: Float, x1: Float, deco: Int, style: Int, color: Color, thick: Float,
    cache: NvDecoStrokeCache,
) {
    val top = layout.getLineTop(line)
    val bot = layout.getLineBottom(line)
    val base = layout.getLineBaseline(line)
    val solid = style == NvTables.Values.TextDecorationStyle.SOLID
    if (!solid && (deco and NvTables.Values.TextDecoration.UNDERLINE) != 0) {
        strokeStyledRule(x0, x1, minOf(bot - thick, base + thick * 1.6f), style, color, thick, cache)
    }
    if ((deco and NvTables.Values.TextDecoration.OVERLINE) != 0) {
        strokeStyledRule(x0, x1, top + thick * 0.8f, style, color, thick, cache)
    }
    if (!solid && (deco and NvTables.Values.TextDecoration.LINE_THROUGH) != 0) {
        strokeStyledRule(x0, x1, (top + base) * 0.55f, style, color, thick, cache)
    }
}

private fun needsStyledDeco(deco: Int, style: Int): Boolean =
    deco != 0 && (style != NvTables.Values.TextDecorationStyle.SOLID || (deco and NvTables.Values.TextDecoration.OVERLINE) != 0)

internal fun Modifier.nvStyledTextDecorations(
    node: NvNode,
    layoutState: TextLayoutResult?,
    scalePx: Float,
    cache: NvDecoStrokeCache,
): Modifier {
    val hasCustom = if (node.runs.isNotEmpty()) {
        node.runs.any { needsStyledDeco(it.decoration, it.decorationStyle) }
    } else {
        needsStyledDeco(node.textStyle.decoration, node.textStyle.decorationStyle)
    }
    if (!hasCustom) return this
    return drawWithContent {
        drawContent()
        val layout = layoutState ?: return@drawWithContent
        if (node.runs.isEmpty()) {
            val thick = maxOf(1f, (node.textStyle.fontSize * scalePx) / 14f)
            val col = argb(node.textStyle.color)
            for (line in 0 until layout.lineCount) {
                drawLineDeco(
                    layout, line, layout.getLineLeft(line), layout.getLineRight(line),
                    node.textStyle.decoration, node.textStyle.decorationStyle, col, thick, cache,
                )
            }
            return@drawWithContent
        }
        val textLen = layout.layoutInput.text.length
        if (textLen <= 0) return@drawWithContent
        var off = 0
        for (run in node.runs) {
            val len = run.text.length
            val end = off + len
            if (len > 0 && !run.hidden && needsStyledDeco(run.decoration, run.decorationStyle)) {
                val s = off.coerceIn(0, textLen)
                val e = end.coerceIn(s, textLen)
                if (e > s) {
                    val firstLine = layout.getLineForOffset(s)
                    val lastLine = layout.getLineForOffset(e - 1)
                    val col = argb(run.color)
                    val runSize = if (run.fontSize.isFinite() && run.fontSize > 0f) run.fontSize else node.textStyle.fontSize
                    val runThick = maxOf(1f, (runSize * scalePx) / 14f)
                    for (line in firstLine..lastLine) {
                        // Letter boxes, not cursor positions: at the end of a line of the other
                        // direction a cursor stands on the paragraph's side, not on the letter's.
                        val start = maxOf(s, layout.getLineStart(line))
                        val last = minOf(e, layout.getLineEnd(line, visibleEnd = true)) - 1
                        if (last < start) continue // A blank line.
                        val from = layout.getBoundingBox(start)
                        val to = layout.getBoundingBox(last)
                        val x0 = minOf(from.left, to.left)
                        val x1 = maxOf(from.right, to.right)
                        drawLineDeco(layout, line, x0, x1, run.decoration, run.decorationStyle, col, runThick, cache)
                    }
                }
            }
            off = end
        }
    }
}
