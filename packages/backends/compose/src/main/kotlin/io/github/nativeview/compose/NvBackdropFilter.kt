package io.github.nativeview.compose

import android.graphics.Shader
import android.os.Build
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.unit.IntSize
import io.github.nativeview.android.NvFilterEffects
import io.github.nativeview.android.internal.NvBoxContour
import io.github.nativeview.host.generated.NvFilterListView
import kotlin.math.ceil

/**
 * Shared backdrop capture handle recorded into a Compose [GraphicsLayer] (matching Android Views'
 * `RenderNode` backdrop recording). Nodes with a non-empty `Visual::backdrop_filter` sample this
 * layer at their window-relative offset, filter it with the stage-hash-cached `RenderEffect`
 * (`TileMode.CLAMP`), clip to their contour (`border_shape` / squircle / rounded rect), and draw
 * it right underneath their own translucent background.
 */
internal class NvBackdropCapture(
    val layer: GraphicsLayer,
    val originInWindowPx: () -> Offset,
)

internal val LocalNvBackdropCapture = staticCompositionLocalOf<NvBackdropCapture?> { null }

internal object NvBackdropFilter {
    /** Decodes `Visual::backdrop_filter` reusing [prev] when the resource id is unchanged. */
    fun decode(
        resId: Int,
        prev: NvBox?,
        reusable: (Int) -> Boolean,
        resources: NvResourceLookup,
    ): NvFilterListView? = when {
        resId == 0 -> null
        prev != null && prev.backdropFilterResId == resId && reusable(resId) -> prev.backdropFilter
        else -> resources.resource(resId)
            ?.takeIf { it.kind == NvFilterListView.KIND }
            ?.let { NvFilterListView.decode(it.bytes) }
    }

    /** True when [box] carries a live `Visual::backdrop_filter` stage chain. */
    fun isActive(box: NvBox): Boolean =
        box.backdropFilter != null && box.backdropFilter.stageCount > 0

    /** True when any node id in [ids] (or their descendants) has an active `backdrop-filter`. */
    fun anyInSubtree(scene: NvSceneState, ids: List<Int>): Boolean {
        for (id in ids) {
            val n = scene[id] ?: continue
            if (isActive(n.box)) return true
            if (n.children.isNotEmpty() && anyInSubtree(scene, n.children)) return true
        }
        return false
    }

    /** True when any open overlay carries an active `backdrop-filter` in its subtree. */
    fun anyInOverlays(scene: NvSceneState): Boolean {
        for (ov in scene.overlays) {
            val n = scene[ov.id] ?: continue
            if (isActive(n.box)) return true
            if (n.children.isNotEmpty() && anyInSubtree(scene, n.children)) return true
        }
        return false
    }
}

/** Records this subtree into [layer] and draws [layer] onto the active canvas. */
internal fun Modifier.nvBackdropSource(layer: GraphicsLayer): Modifier = drawWithContent {
    val w = ceil(size.width).toInt()
    val h = ceil(size.height).toInt()
    if (w > 0 && h > 0) {
        layer.record(size = IntSize(w, h)) { this@drawWithContent.drawContent() }
        drawLayer(layer)
    } else {
        drawContent()
    }
}

/**
 * Renders [box]'s `Visual::backdrop_filter` using a dedicated [GraphicsLayer] + stage-hash-cached
 * `RenderEffect` (`TileMode.CLAMP`), clipped to the box's contour, right underneath its own paint.
 * No-op when `backdropFilter` is empty, below API 31, or outside a [LocalNvBackdropCapture].
 */
@Composable
internal fun Modifier.nvBackdropFilter(box: NvBox, density: Float): Modifier {
    val stages = box.backdropFilter?.takeIf { it.stageCount > 0 && Build.VERSION.SDK_INT >= 31 }
        ?: return this
    val capture = LocalNvBackdropCapture.current ?: return this
    val filteredLayer = rememberGraphicsLayer()
    val nodeOriginPx = remember { mutableStateOf(Offset.Zero) }
    val contour = remember { NvBoxContour() }
    val outline = remember(box.borderShape, box.radius, box.continuousCorners, density) {
        box.outline(density)
    }
    return this
        .onGloballyPositioned { coords -> nodeOriginPx.value = coords.positionInWindow() }
        .drawWithContent {
            val w = size.width
            val h = size.height
            val iw = ceil(w).toInt()
            val ih = ceil(h).toInt()
            val effect = if (iw > 0 && ih > 0) {
                NvFilterEffects.renderEffect(stages, density, Shader.TileMode.CLAMP)?.asComposeRenderEffect()
            } else {
                null
            }
            if (effect != null && contour.resolve(outline, 0f, 0f, w, h, 0f)) {
                val rel = nodeOriginPx.value - capture.originInWindowPx()
                filteredLayer.renderEffect = effect
                filteredLayer.clip = false
                filteredLayer.record(size = IntSize(iw, ih)) {
                    translate(left = -rel.x, top = -rel.y) {
                        drawLayer(capture.layer)
                    }
                }
                val nativeCanvas = drawContext.canvas.nativeCanvas
                val saved = nativeCanvas.save()
                contour.clip(nativeCanvas)
                drawLayer(filteredLayer)
                nativeCanvas.restoreToCount(saved)
            }
            drawContent()
        }
}

/**
 * Composes [childIds] in paint order; whenever a child carries `Visual::backdrop_filter`, all
 * earlier siblings (plus any inherited ancestor backdrop) are recorded into a [GraphicsLayer] so
 * the backdrop-filtered child samples strictly what is painted behind it, matching CSS and
 * Android Views' `RenderNode` semantics. Zero overhead when no sibling uses `backdrop-filter`.
 */
@Composable
internal fun NvBackdropAwareChildren(
    scene: NvSceneState,
    childIds: List<Int>,
    renderChild: @Composable (Int) -> Unit,
) {
    val firstBackdrop = childIds.indexOfFirst { id ->
        val n = scene[id]
        n != null && NvBackdropFilter.isActive(n.box)
    }
    if (firstBackdrop < 0) {
        // Key the call site in the sibling loop. A key inside renderChild cannot keep the
        // next control mounted and focused when an earlier sibling is inserted or removed.
        for (id in childIds) key(id) { renderChild(id) }
        return
    }
    NvBackdropSegment(scene, childIds, splitAt = firstBackdrop, renderChild = renderChild)
}

@Composable
private fun NvBackdropSegment(
    scene: NvSceneState,
    childIds: List<Int>,
    splitAt: Int,
    renderChild: @Composable (Int) -> Unit,
) {
    val segmentLayer = rememberGraphicsLayer()
    val originPx = remember { mutableStateOf(Offset.Zero) }
    val parentCapture = LocalNvBackdropCapture.current
    val nextBackdrop = (splitAt + 1 until childIds.size).firstOrNull { idx ->
        val n = scene[childIds[idx]]
        n != null && NvBackdropFilter.isActive(n.box)
    }
    val renderPriorAndCurrent: @Composable () -> Unit = {
        Box(
            Modifier
                .fillMaxSize()
                .onGloballyPositioned { originPx.value = it.positionInWindow() }
                .nvBackdropSource(segmentLayer),
        ) {
            if (parentCapture != null) {
                Box(
                    Modifier
                        .fillMaxSize()
                        .drawWithContent {
                            val rel = originPx.value - parentCapture.originInWindowPx()
                            translate(left = -rel.x, top = -rel.y) { drawLayer(parentCapture.layer) }
                            drawContent()
                        },
                )
            }
            for (k in 0 until splitAt) key(childIds[k]) { renderChild(childIds[k]) }
        }
        val capture = remember(segmentLayer) { NvBackdropCapture(segmentLayer) { originPx.value } }
        CompositionLocalProvider(LocalNvBackdropCapture provides capture) {
            renderChild(childIds[splitAt])
        }
    }
    if (nextBackdrop == null) {
        renderPriorAndCurrent()
        for (k in splitAt + 1 until childIds.size) key(childIds[k]) { renderChild(childIds[k]) }
    } else {
        // Subsequent backdrop sibling sees everything up to `nextBackdrop` including `splitAt`.
        val nextLayer = rememberGraphicsLayer()
        val nextOrigin = remember { mutableStateOf(Offset.Zero) }
        Box(
            Modifier
                .fillMaxSize()
                .onGloballyPositioned { nextOrigin.value = it.positionInWindow() }
                .nvBackdropSource(nextLayer),
        ) {
            renderPriorAndCurrent()
            for (k in splitAt + 1 until nextBackdrop) key(childIds[k]) { renderChild(childIds[k]) }
        }
        val nextCapture = remember(nextLayer) { NvBackdropCapture(nextLayer) { nextOrigin.value } }
        CompositionLocalProvider(LocalNvBackdropCapture provides nextCapture) {
            NvBackdropSegment(scene, childIds.subList(nextBackdrop, childIds.size), splitAt = 0, renderChild = renderChild)
        }
    }
}

/**
 * Renders stacked [NvSceneState.overlays] while chaining backdrop [GraphicsLayer] captures so
 * overlay `n` samples the root scene plus all earlier overlays `0..n-1` (and their scrims).
 */
@Composable
internal fun NvBackdropOverlayStack(
    scene: NvSceneState,
    baseCapture: NvBackdropCapture?,
    renderOverlay: @Composable (index: Int, overlay: NvOverlay) -> Unit,
) {
    if (baseCapture == null) {
        Box(Modifier.fillMaxSize()) {
            scene.overlays.forEachIndexed { i, ov -> key(ov.id) { renderOverlay(i, ov) } }
        }
        return
    }
    NvBackdropOverlayNode(scene, index = 0, currentCapture = baseCapture, renderOverlay = renderOverlay)
}

@Composable
private fun NvBackdropOverlayNode(
    scene: NvSceneState,
    index: Int,
    currentCapture: NvBackdropCapture,
    renderOverlay: @Composable (index: Int, overlay: NvOverlay) -> Unit,
) {
    if (index >= scene.overlays.size) return
    val ov = scene.overlays[index]
    val laterNeedsBackdrop = (index + 1 until scene.overlays.size).any { j ->
        val n = scene[scene.overlays[j].id]
        n != null && (NvBackdropFilter.isActive(n.box) || (n.children.isNotEmpty() && NvBackdropFilter.anyInSubtree(scene, n.children)))
    }
    if (!laterNeedsBackdrop) {
        CompositionLocalProvider(LocalNvBackdropCapture provides currentCapture) {
            Box(Modifier.fillMaxSize()) {
                for (k in index until scene.overlays.size) key(scene.overlays[k].id) { renderOverlay(k, scene.overlays[k]) }
            }
        }
        return
    }
    val nextLayer = rememberGraphicsLayer()
    val nextOrigin = remember { mutableStateOf(Offset.Zero) }
    Box(Modifier.fillMaxSize()) {
        Box(
            Modifier
                .fillMaxSize()
                .onGloballyPositioned { nextOrigin.value = it.positionInWindow() }
                .nvBackdropSource(nextLayer),
        ) {
            Box(
                Modifier
                    .fillMaxSize()
                    .drawWithContent {
                        val rel = nextOrigin.value - currentCapture.originInWindowPx()
                        translate(left = -rel.x, top = -rel.y) { drawLayer(currentCapture.layer) }
                        drawContent()
                    },
            )
            CompositionLocalProvider(LocalNvBackdropCapture provides currentCapture) {
                renderOverlay(index, ov)
            }
        }
        val nextCapture = remember(nextLayer) { NvBackdropCapture(nextLayer) { nextOrigin.value } }
        NvBackdropOverlayNode(scene, index + 1, nextCapture, renderOverlay)
    }
}
