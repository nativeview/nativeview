package io.github.nativeview.compose

import android.graphics.Matrix
import android.view.View
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.IntRect
import io.github.nativeview.android.internal.NvKeyboardReveal
import io.github.nativeview.android.internal.NvTransformMatrix
import io.github.nativeview.android.internal.NvWindowInsetsBridge
import io.github.nativeview.host.Transform2D
import io.github.nativeview.host.WindowEvents
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

/** Provided as `true` by Compose hosts that apply `Modifier.imePadding()` for `KeyboardMode::Resize`. */
val LocalNvComposeResizesForIme = staticCompositionLocalOf { false }

private data class WindowInsetsSample(val topDp: Float, val rightDp: Float, val bottomDp: Float, val leftDp: Float, val imeBottomDp: Float)

private data class CutoutSample(val top: Int, val right: Int, val bottom: Int, val left: Int, val surface: IntRect?, val layoutRevision: Int)

/** Reusable zero-allocation scratch buffers and conflated signal for the single reveal worker. */
internal class ComposeRevealScratch {
    val path = ArrayList<NvNode>(16)
    val matrices = ArrayList<Matrix>(16)
    val currentContent = Matrix()
    val evalMatrix = Matrix()
    val tf = Transform2D()
    val resolver = NvTransformMatrix()
    val stickyPt = FloatArray(2)
    val corners = FloatArray(8)
    val matValues = FloatArray(9)
    val states = ArrayList<NvLiveScrollState>(4)
    var targets = IntArray(4)
    var savedScrollsV = BooleanArray(4)
    var savedFallbackY = FloatArray(4)
    val hasStickyFlag = BooleanArray(1)
    var stepCount = 0
    var generation = 0
    val signal = Channel<Unit>(Channel.CONFLATED)

    fun matrixAt(index: Int): Matrix {
        while (matrices.size <= index) matrices.add(Matrix())
        return matrices[index]
    }

    fun addStep(state: NvLiveScrollState, targetPx: Int, prevScrollsV: Boolean = state.scrollsV, prevFallbackY: Float = state.fallbackYPx) {
        states.add(state)
        if (stepCount >= targets.size) {
            val next = targets.size * 2
            targets = targets.copyOf(next)
            savedScrollsV = savedScrollsV.copyOf(next)
            savedFallbackY = savedFallbackY.copyOf(next)
        }
        targets[stepCount] = targetPx
        savedScrollsV[stepCount] = prevScrollsV
        savedFallbackY[stepCount] = prevFallbackY
        stepCount++
    }

    fun clearSteps() {
        states.clear()
        stepCount = 0
    }

    fun invalidatePlan() {
        generation++
        clearSteps()
    }

    fun publishPlan() {
        generation++
        signal.trySend(Unit)
    }
}

/**
 * Long-lived conflated reveal worker: catches per-`scrollTo` [CancellationException] thrown by an
 * active user drag (`MutatorMutex`), rethrows real scope cancellation via [ensureActive], and keeps
 * the worker alive for subsequent focus transfers and IME updates.
 */
internal suspend fun runComposeRevealWorker(scratch: ComposeRevealScratch) {
    for (ignored in scratch.signal) {
        val gen = scratch.generation
        var i = 0
        while (i < scratch.stepCount && scratch.generation == gen) {
            val s = scratch.states[i].down
            val targetPx = scratch.targets[i].coerceIn(0, s.maxValue)
            try {
                s.scrollTo(targetPx)
            } catch (ce: CancellationException) {
                currentCoroutineContext().ensureActive()
                break
            }
            i++
        }
        if (scratch.generation == gen) scratch.clearSteps()
    }
}

/**
 * Isolated zero-recomposition observer that tracks Compose `WindowInsets.ime` and
 * `WindowInsets.systemBars.union(WindowInsets.displayCutout)` strictly inside `snapshotFlow`
 * (never reading inset state during composition) and forwards deduplicated 8B/16B payloads into
 * [NvSurfaceController.pushHostEvent], revealing focused Compose nodes (in root OR hoisted
 * overlays/dialogs/sheets, with full transform & sticky geometry) above overlaying keyboards.
 */
@Composable
internal fun NvWindowInsetsObserver(
    controller: NvSurfaceController,
    surfaceInWindowPx: State<IntRect>? = null,
) {
    val view = LocalView.current
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current
    val ime = WindowInsets.ime
    val safeArea = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    val composeResizes = LocalNvComposeResizesForIme.current
    val osAdjustsResize = remember(view, composeResizes) {
        composeResizes || NvWindowInsetsBridge.detectEffectiveOsAdjustsResize(view)
    }
    val publisher = remember(controller) {
        WindowEvents.InsetsPublisher { service, event, payload -> controller.pushHostEvent(service, event, payload) }
    }
    val cutoutReader = remember { NvWindowInsetsBridge.CutoutReader() }
    val layoutRevision = remember(view) { mutableIntStateOf(0) }
    val pxScale = if (density.density > 0f) density.density else 1f
    val loc = remember { IntArray(2) }
    val revealRootLoc = remember { IntArray(2) }
    val revealAncLoc = remember { IntArray(2) }
    val revealScratch = remember { ComposeRevealScratch() }
    val lastImeDp = remember { FloatArray(1) }
    val cachedSafeAreaDp = remember { FloatArray(5) }

    // Single long-lived reveal worker consuming conflated signals (zero per-frame coroutine launches).
    LaunchedEffect(revealScratch) {
        runComposeRevealWorker(revealScratch)
    }

    DisposableEffect(revealScratch) {
        onDispose {
            revealScratch.invalidatePlan()
            revealScratch.signal.close()
        }
    }

    fun revealFocusedInCompose(imeDp: Float) {
        if (osAdjustsResize || imeDp <= 0.5f) {
            revealScratch.invalidatePlan()
            return
        }
        val surfaceHeightPx = surfaceInWindowPx?.value?.height?.takeIf { it > 0 } ?: view.height
        if (surfaceHeightPx <= 0) return
        val focusedId = controller.focusedNodeId
        if (focusedId != 0) {
            val count = computeComposeKeyboardReveal(
                scene = controller.scene,
                focusedId = focusedId,
                surfaceHeightDp = surfaceHeightPx / pxScale,
                keyboardHeightDp = imeDp,
                density = pxScale,
                sticky = controller.sticky,
                scratch = revealScratch,
            )
            if (count > 0) {
                revealScratch.publishPlan()
                return
            }
            revealScratch.invalidatePlan()
        }
        NvKeyboardReveal.revealFocusedField(view, imeDp, true, false, pxScale, revealRootLoc, revealAncLoc)
    }

    fun onImeHeightChanged(imeDp: Float) {
        val visible = imeDp > 0.5f
        val grew = visible && imeDp > lastImeDp[0] + 0.5f
        lastImeDp[0] = if (visible) imeDp else 0f
        if (!visible) revealScratch.invalidatePlan()
        else if (grew) revealFocusedInCompose(imeDp)
    }

    // Re-evaluate reveal when observable focus moves while an overlaying keyboard is already open.
    LaunchedEffect(controller.focusedNodeId, osAdjustsResize) {
        revealScratch.invalidatePlan()
        if (controller.focusedNodeId != 0 && lastImeDp[0] > 0.5f) {
            revealFocusedInCompose(lastImeDp[0])
        }
    }

    // The window-bottom IME inset (px) as the dp it occludes (or full IME height when resized).
    fun reportedImeDp(rawImePx: Int): Float {
        if (rawImePx <= 0) return 0f
        if (osAdjustsResize) return rawImePx / pxScale
        val surfaceBottom = surfaceInWindowPx?.value?.bottom ?: 0
        val rootHeight = view.rootView?.height ?: 0
        val px = when {
            rootHeight > 0 && surfaceBottom > 0 ->
                NvWindowInsetsBridge.clampLocalBottomOcclusionPx(surfaceBottom, rootHeight, rawImePx)
            rootHeight > 0 && view.height > 0 -> {
                view.getLocationInWindow(loc)
                NvWindowInsetsBridge.clampLocalBottomOcclusionPx(loc[1] + view.height, rootHeight, rawImePx)
            }
            else -> rawImePx.toFloat()
        }
        return px / pxScale
    }

    LaunchedEffect(controller, view, density, layoutDirection, ime, safeArea, osAdjustsResize, surfaceInWindowPx) {
        snapshotFlow {
            WindowInsetsSample(
                topDp = safeArea.getTop(density) / pxScale,
                rightDp = safeArea.getRight(density, layoutDirection) / pxScale,
                bottomDp = safeArea.getBottom(density) / pxScale,
                leftDp = safeArea.getLeft(density, layoutDirection) / pxScale,
                imeBottomDp = reportedImeDp(ime.getBottom(density)),
            )
        }.collect { sample ->
            if (sample.topDp > 0f || sample.rightDp > 0f || sample.bottomDp > 0f || sample.leftDp > 0f) {
                cachedSafeAreaDp[0] = sample.topDp
                cachedSafeAreaDp[1] = sample.rightDp
                cachedSafeAreaDp[2] = sample.bottomDp
                cachedSafeAreaDp[3] = sample.leftDp
                cachedSafeAreaDp[4] = 1f
            }
            publisher.safeArea(sample.topDp, sample.rightDp, sample.bottomDp, sample.leftDp)
            publisher.keyboard(sample.imeBottomDp, sample.imeBottomDp > 0.5f, 0, osAdjustsResize)
            onImeHeightChanged(sample.imeBottomDp)
        }
    }

    NvSafeAreaRepropagator(controller, view, pxScale, publisher, cachedSafeAreaDp)

    // Track view + rootView layout and attach transitions without clobbering any existing
    // `OnApplyWindowInsetsListener`, so initial 0x0 -> non-zero layout and Split Screen / Freeform
    // / Foldable window-bound or RoundedCorner transitions always re-trigger `publishInsets`.
    DisposableEffect(view) {
        var observedRoot: View? = null
        val onLayout = View.OnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> layoutRevision.intValue++ }
        fun syncRootListener() {
            val nextRoot = view.rootView?.takeIf { it !== view }
            if (nextRoot !== observedRoot) {
                observedRoot?.removeOnLayoutChangeListener(onLayout)
                observedRoot = nextRoot
                observedRoot?.addOnLayoutChangeListener(onLayout)
            }
        }
        val onAttach = object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) { syncRootListener(); layoutRevision.intValue++ }
            override fun onViewDetachedFromWindow(v: View) { syncRootListener() }
        }
        view.addOnLayoutChangeListener(onLayout)
        view.addOnAttachStateChangeListener(onAttach)
        syncRootListener()
        onDispose {
            view.removeOnLayoutChangeListener(onLayout)
            view.removeOnAttachStateChangeListener(onAttach)
            observedRoot?.removeOnLayoutChangeListener(onLayout)
            cutoutReader.forget()
        }
    }

    LaunchedEffect(controller, view, density, layoutDirection, safeArea, surfaceInWindowPx) {
        snapshotFlow {
            CutoutSample(
                safeArea.getTop(density), safeArea.getRight(density, layoutDirection),
                safeArea.getBottom(density), safeArea.getLeft(density, layoutDirection),
                surfaceInWindowPx?.value, layoutRevision.intValue,
            )
        }.collect { sample ->
            val insets = view.rootWindowInsets ?: return@collect
            val surface = sample.surface
            if (surface == null) cutoutReader.publishInsets(view, insets, pxScale, publisher)
            else cutoutReader.publishInsets(
                view, surface.left, surface.top, surface.width, surface.height, insets, pxScale, publisher,
            )
        }
    }
}

private fun mapBoxVerticalBoundsPx(m: Matrix, wPx: Float, hPx: Float, pts: FloatArray) {
    pts[0] = 0f; pts[1] = 0f; pts[2] = wPx; pts[3] = 0f; pts[4] = wPx; pts[5] = hPx; pts[6] = 0f; pts[7] = hPx
    m.mapPoints(pts)
    var minY = pts[1]; var maxY = pts[1]
    if (pts[3] < minY) minY = pts[3]; if (pts[3] > maxY) maxY = pts[3]
    if (pts[5] < minY) minY = pts[5]; if (pts[5] > maxY) maxY = pts[5]
    if (pts[7] < minY) minY = pts[7]; if (pts[7] > maxY) maxY = pts[7]
    pts[0] = minY; pts[1] = maxY
}

private fun surfaceYPerLocalScrollPx(m: Matrix, values: FloatArray, cxPx: Float, cyPx: Float, pts: FloatArray): Float {
    m.getValues(values)
    if (values[Matrix.MPERSP_0] == 0f && values[Matrix.MPERSP_1] == 0f && values[Matrix.MPERSP_2] == 1f) {
        return values[Matrix.MSCALE_Y]
    }
    pts[0] = cxPx; pts[1] = cyPx; pts[2] = cxPx; pts[3] = cyPx + 1f
    m.mapPoints(pts, 0, pts, 0, 2)
    return pts[3] - pts[1]
}

private fun applyNodeBoxTransform(
    matrix: Matrix, scene: NvSceneState, n: NvNode, ov: NvOverlay?,
    density: Float, sticky: NvStickyState?, scratch: ComposeRevealScratch, outHasSticky: BooleanArray?,
) {
    var sdx = 0f; var sdy = 0f
    if (ov == null && sticky != null && sticky.isStickyUntracked(n.id)) {
        if (outHasSticky != null) outHasSticky[0] = true
        sticky.computeOffsetUntrackedDp(n.id, scratch.stickyPt, scene.liveScrollStates, density)
        sdx = scratch.stickyPt[0]; sdy = scratch.stickyPt[1]
    }
    matrix.preTranslate(((ov?.x ?: n.x) + sdx) * density, ((ov?.y ?: n.y) + sdy) * density)
    val tr = n.transform ?: return
    val tf = tr.toTransform2D(scratch.tf)
    if (tf.hasTransformOps()) {
        matrix.preConcat(scratch.resolver.resolve(
            tf, tr.stagePerspective, tr.hasStagePerspective, tr.stageOriginX, tr.stageOriginY,
            (ov?.width ?: n.width) * density, (ov?.height ?: n.height) * density, density,
        ))
    }
}

private fun applyNodeScrollOffset(matrix: Matrix, scene: NvSceneState, n: NvNode, density: Float) {
    if (n.kind != NvNodeKind.SCROLL) return
    val live = scene.liveScrollStates.get(n.id)
    matrix.preTranslate(-(live?.xPx() ?: (n.scrollOffset.x * density)), -(live?.yPx() ?: (n.scrollOffset.y * density)))
}

/** Re-evaluates painted surface vertical bounds of `path[last]` starting from ancestor `startIdx`. */
private fun evalPaintedTargetBoundsFromAncestorPx(
    scene: NvSceneState,
    path: List<NvNode>,
    overlayRoot: NvOverlay?,
    startIdx: Int,
    density: Float,
    sticky: NvStickyState?,
    scratch: ComposeRevealScratch,
) {
    val cur = scratch.evalMatrix
    cur.set(scratch.matrixAt(startIdx))
    applyNodeScrollOffset(cur, scene, path[startIdx], density)
    val last = path.size - 1
    for (j in (startIdx + 1)..last) {
        applyNodeBoxTransform(cur, scene, path[j], null, density, sticky, scratch, null)
        if (j < last) applyNodeScrollOffset(cur, scene, path[j], density)
    }
    val target = path[last]
    val targetOv = if (last == 0) overlayRoot else null
    mapBoxVerticalBoundsPx(cur, (targetOv?.width ?: target.width) * density, (targetOv?.height ?: target.height) * density, scratch.corners)
}

/** Resolves the focus path in active overlays/root and accumulates box-to-surface matrices. */
private fun resolveFocusPathAndMatrices(
    scene: NvSceneState,
    focusedId: Int,
    density: Float,
    sticky: NvStickyState?,
    scratch: ComposeRevealScratch,
    outHasSticky: BooleanArray?,
): NvOverlay? {
    val path = scratch.path
    path.clear()
    if (outHasSticky != null) outHasSticky[0] = false
    fun findInChildren(children: List<Int>): Boolean {
        for (i in 0 until children.size) {
            val id = children[i]
            val n = scene[id] ?: continue
            path.add(n)
            if (id == focusedId || findInChildren(n.children)) return true
            path.removeAt(path.size - 1)
        }
        return false
    }
    var overlayRoot: NvOverlay? = null
    for (i in scene.overlays.size - 1 downTo 0) {
        val ov = scene.overlays[i]
        val rootNode = scene[ov.id] ?: continue
        path.add(rootNode)
        if (ov.id == focusedId || findInChildren(rootNode.children)) {
            overlayRoot = ov
            break
        }
        path.clear()
    }
    if (overlayRoot == null && !findInChildren(scene.rootChildren)) return null
    if (path.isEmpty()) return null

    val currentContent = scratch.currentContent
    currentContent.reset()
    for (i in 0 until path.size) {
        val boxM = scratch.matrixAt(i)
        boxM.set(currentContent)
        applyNodeBoxTransform(boxM, scene, path[i], if (i == 0) overlayRoot else null, density, sticky, scratch, outHasSticky)
        currentContent.set(boxM)
        applyNodeScrollOffset(currentContent, scene, path[i], density)
    }
    return overlayRoot
}

/**
 * Evaluates the painted surface-space vertical bounds `(topPx, bottomPx)` of `focusedId` in
 * `scene` using full [NvTransformMatrix] and live [NvStickyState] displacement.
 */
internal fun computeComposeNodeSurfaceVerticalBoundsPx(
    scene: NvSceneState,
    focusedId: Int,
    density: Float,
    sticky: NvStickyState? = null,
    scratch: ComposeRevealScratch = ComposeRevealScratch(),
): Pair<Float, Float>? {
    if (density <= 0f) return null
    val overlayRoot = resolveFocusPathAndMatrices(scene, focusedId, density, sticky, scratch, null)
    val path = scratch.path
    if (path.isEmpty()) return null
    val last = path.size - 1
    val target = path[last]
    val targetOv = if (last == 0) overlayRoot else null
    mapBoxVerticalBoundsPx(
        scratch.matrixAt(last),
        (targetOv?.width ?: target.width) * density,
        (targetOv?.height ?: target.height) * density,
        scratch.corners,
    )
    path.clear()
    return Pair(scratch.corners[0], scratch.corners[1])
}

private fun findStickyRevealScrollPx(
    scene: NvSceneState,
    path: List<NvNode>,
    overlayRoot: NvOverlay?,
    ancIdx: Int,
    live: NvLiveScrollState,
    anc: NvNode,
    curPx: Int,
    firstPx: Int,
    dySurfaceDp: Float,
    viewTopPx: Float,
    effViewBottomPx: Float,
    density: Float,
    sticky: NvStickyState?,
    scratch: ComposeRevealScratch,
): Int {
    fun evalAt(px: Int) {
        live.fallbackYPx = px.toFloat()
        evalPaintedTargetBoundsFromAncestorPx(scene, path, overlayRoot, ancIdx, density, sticky, scratch)
    }
    var bestPx = firstPx
    evalAt(bestPx)
    var bestTop = scratch.corners[0]
    var bestBottom = scratch.corners[1]
    val scrollDown = dySurfaceDp > 0f
    val clearedFirst = if (scrollDown) bestBottom <= effViewBottomPx + 0.5f else bestTop >= viewTopPx - 0.5f
    if (!clearedFirst) {
        val maxPx = when {
            live.down.maxValue < Int.MAX_VALUE -> live.down.maxValue
            anc.scrollContentHeight > anc.height -> ((anc.scrollContentHeight - anc.height) * density).roundToInt().coerceAtLeast(curPx)
            else -> bestPx
        }
        val extremePx = if (scrollDown) maxPx else 0
        if ((scrollDown && extremePx > bestPx) || (!scrollDown && extremePx < bestPx)) {
            evalAt(extremePx)
            val extTop = scratch.corners[0]
            val extBottom = scratch.corners[1]
            val extBetter = if (scrollDown) extBottom < bestBottom - 0.5f else extTop > bestTop + 0.5f
            if (extBetter) {
                val extCleared = if (scrollDown) extBottom <= effViewBottomPx + 0.5f else extTop >= viewTopPx - 0.5f
                if (extCleared) {
                    var lo = if (scrollDown) bestPx + 1 else extremePx
                    var hi = if (scrollDown) extremePx else bestPx - 1
                    bestPx = extremePx; bestTop = extTop; bestBottom = extBottom
                    while (lo <= hi) {
                        val mid = (lo + hi) ushr 1
                        evalAt(mid)
                        val ok = if (scrollDown) scratch.corners[1] <= effViewBottomPx + 0.5f else scratch.corners[0] >= viewTopPx - 0.5f
                        if (ok) {
                            bestPx = mid; bestTop = scratch.corners[0]; bestBottom = scratch.corners[1]
                            if (scrollDown) hi = mid - 1 else lo = mid + 1
                        } else {
                            if (scrollDown) lo = mid + 1 else hi = mid - 1
                        }
                    }
                } else {
                    bestPx = extremePx; bestTop = extTop; bestBottom = extBottom
                }
            }
        }
    }
    scratch.corners[0] = bestTop
    scratch.corners[1] = bestBottom
    return bestPx
}

/** Walks live [NvSceneState] overlays/root with full transform + sticky geometry into [scratch]. */
internal fun computeComposeKeyboardReveal(
    scene: NvSceneState,
    focusedId: Int,
    surfaceHeightDp: Float,
    keyboardHeightDp: Float,
    density: Float,
    sticky: NvStickyState? = null,
    scratch: ComposeRevealScratch = ComposeRevealScratch(),
): Int {
    scratch.clearSteps()
    val limitDp = NvKeyboardReveal.keyboardRevealLimitDp(surfaceHeightDp, keyboardHeightDp, true, false)
    if (!limitDp.isFinite() || density <= 0f) return 0
    val hasStickyFlag = scratch.hasStickyFlag
    val overlayRoot = resolveFocusPathAndMatrices(scene, focusedId, density, sticky, scratch, hasStickyFlag)
    val path = scratch.path
    if (path.isEmpty()) return 0
    val hasAnySticky = hasStickyFlag[0]

    val last = path.size - 1
    val target = path[last]
    val targetOv = if (last == 0) overlayRoot else null
    mapBoxVerticalBoundsPx(
        scratch.matrixAt(last),
        (targetOv?.width ?: target.width) * density,
        (targetOv?.height ?: target.height) * density,
        scratch.corners,
    )
    var targetTopPx = scratch.corners[0]
    var targetBottomPx = scratch.corners[1]
    val limitPx = limitDp * density

    try {
        for (i in last - 1 downTo 0) {
            val anc = path[i]
            if (!anc.scrollsVertically) continue
            val live = scene.liveScrollStates.get(anc.id) ?: continue
            val ancM = scratch.matrixAt(i)
            val ancOv = if (i == 0) overlayRoot else null
            val ancWPx = (ancOv?.width ?: anc.width) * density
            val ancHPx = (ancOv?.height ?: anc.height) * density
            mapBoxVerticalBoundsPx(ancM, ancWPx, ancHPx, scratch.corners)
            val viewTopPx = scratch.corners[0]
            val viewBottomPx = scratch.corners[1]
            val effViewBottomPx = min(viewBottomPx, limitPx)
            if (effViewBottomPx <= viewTopPx) continue
            val dySurfaceDp = NvKeyboardReveal.revealDelta(
                targetTopPx / density,
                targetBottomPx / density,
                viewTopPx / density,
                effViewBottomPx / density,
            )
            if (abs(dySurfaceDp) <= 0.5f) continue
            val yPerLocalPx = surfaceYPerLocalScrollPx(
                ancM, scratch.matValues, ancWPx * 0.5f, ancHPx * 0.5f, scratch.corners,
            )
            if (!yPerLocalPx.isFinite() || abs(yPerLocalPx) < 1e-3f) continue
            val curPx = live.down.value
            val deltaLocalPx = ((dySurfaceDp * density) / yPerLocalPx).roundToInt()
            val nextPx = (curPx + deltaLocalPx).coerceIn(0, live.down.maxValue)
            if (nextPx == curPx) continue

            if (!hasAnySticky) {
                val actualSurfaceShiftPx = (nextPx - curPx) * yPerLocalPx
                scratch.addStep(live, nextPx)
                targetTopPx -= actualSurfaceShiftPx
                targetBottomPx -= actualSurfaceShiftPx
                continue
            }

            val prevScrollsV = live.scrollsV
            val prevFallbackY = live.fallbackYPx
            var accepted = false
            live.scrollsV = false
            try {
                val bestPx = findStickyRevealScrollPx(
                    scene, path, overlayRoot, i, live, anc, curPx, nextPx,
                    dySurfaceDp, viewTopPx, effViewBottomPx, density, sticky, scratch,
                )
                val bestTopPx = scratch.corners[0]
                val bestBottomPx = scratch.corners[1]
                val improvedPx = if (dySurfaceDp > 0f) targetBottomPx - bestBottomPx else bestTopPx - targetTopPx
                if (improvedPx > 0.5f) {
                    live.fallbackYPx = bestPx.toFloat()
                    scratch.addStep(live, bestPx, prevScrollsV, prevFallbackY)
                    targetTopPx = bestTopPx
                    targetBottomPx = bestBottomPx
                    accepted = true
                }
            } finally {
                if (!accepted) {
                    live.scrollsV = prevScrollsV
                    live.fallbackYPx = prevFallbackY
                }
            }
        }
    } finally {
        if (hasAnySticky) {
            for (k in 0 until scratch.stepCount) {
                val st = scratch.states[k]
                st.scrollsV = scratch.savedScrollsV[k]
                st.fallbackYPx = scratch.savedFallbackY[k]
            }
        }
    }
    path.clear()
    return scratch.stepCount
}
