package io.github.nativeview.compose

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.DecayAnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateTo
import androidx.compose.animation.core.calculateTargetValue
import androidx.compose.animation.core.spring
import androidx.compose.animation.rememberSplineBasedDecay
import androidx.compose.foundation.gestures.FlingBehavior
import androidx.compose.foundation.gestures.ScrollScope
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.absoluteOffset
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.rememberOverscrollEffect
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.internal.InteractiveImeDrag
import io.github.nativeview.android.internal.NvWindowInsetsBridge
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.ScrollSnap
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlin.math.abs

@Composable
internal fun NvScrollContainer(
    scene: NvSceneState,
    node: NvNode,
    base: Modifier,
    controller: NvSurfaceController,
    visible: Boolean,
    disabled: Boolean = false,
    parentInCanvasMatrix: Boolean = false,
) {
    val across = rememberScrollState()
    val down = rememberScrollState()
    val contentW = node.scrollContentWidth
    val contentH = node.scrollContentHeight
    val densityObj = LocalDensity.current
    val density = densityObj.density
    val scope = rememberCoroutineScope()
    val liveScroll = remember(node.id, across, down, scope) {
        NvLiveScrollState(
            across, down, node.scrollsHorizontally, node.scrollsVertically, node.box.isRtl,
            density, node.scrollOffset.x * density, node.scrollOffset.y * density, scope,
        )
    }
    liveScroll.scrollsH = node.scrollsHorizontally
    liveScroll.scrollsV = node.scrollsVertically
    liveScroll.isRtl = node.box.isRtl
    liveScroll.density = density
    liveScroll.fallbackXPx = node.scrollOffset.x * density
    liveScroll.fallbackYPx = node.scrollOffset.y * density
    DisposableEffect(scene, node.id, liveScroll) {
        scene.liveScrollStates.put(node.id, liveScroll)
        scene[node.id]?.scrollOffset?.let { liveScroll.moveTo(it.x, it.y) }
        onDispose {
            if (scene.liveScrollStates.get(node.id) === liveScroll) scene.liveScrollStates.remove(node.id)
        }
    }
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    val latestNode by rememberUpdatedState(node)
    val latestDisabled by rememberUpdatedState(disabled)
    LaunchedEffect(liveScroll, node.scrollAxes, node.box.isRtl, density) {
        trackScroll(liveScroll, controller, { latestNode }, { latestDisabled }) { content }
    }
    val target = node.scrollOffset
    val containX = node.scrollsHorizontally && node.overscrollBehaviorX != NvTables.Values.OverscrollBehavior.AUTO
    val containY = node.scrollsVertically && node.overscrollBehaviorY != NvTables.Values.OverscrollBehavior.AUTO
    val latestContainX by rememberUpdatedState(containX)
    val latestContainY by rememberUpdatedState(containY)
    val hostView = LocalView.current
    val interactiveIme = remember(hostView) { InteractiveImeDrag(hostView) }
    DisposableEffect(interactiveIme) {
        onDispose { interactiveIme.cancel() }
    }
    val prepareScratch = remember { FloatArray(4) }
    var scroller = if (node.scrollsHorizontally || node.scrollsVertically) {
        base.nestedScroll(remember(liveScroll, controller, hostView, interactiveIme) {
            object : NestedScrollConnection {
                override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                    val cur = latestNode
                    if (source == NestedScrollSource.UserInput && !latestDisabled) {
                        when (cur.keyboardDismissMode) {
                            NvTables.Values.KeyboardDismissMode.ON_DRAG -> {
                                if (available.x != 0f || available.y != 0f) {
                                    NvWindowInsetsBridge.hideSoftInput(hostView)
                                }
                            }
                            NvTables.Values.KeyboardDismissMode.INTERACTIVE -> {
                                if (available.y != 0f) {
                                    interactiveIme.onDragMove(available.y)
                                }
                            }
                        }
                    }
                    return Offset.Zero
                }

                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                    if (liveScroll.takeStep()) controller.scrolled(node.id, liveScroll, content)
                    return Offset(
                        if (latestContainX) available.x else 0f,
                        if (latestContainY) available.y else 0f,
                    )
                }

                override suspend fun onPreFling(available: Velocity): Velocity {
                    if (latestNode.keyboardDismissMode == NvTables.Values.KeyboardDismissMode.INTERACTIVE) {
                        interactiveIme.end()
                    }
                    return Velocity.Zero
                }

                override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity =
                    Velocity(
                        if (latestContainX) available.x else 0f,
                        if (latestContainY) available.y else 0f,
                    )
            }
        })
    } else base
    val vOverscroll = if (node.overscrollBehaviorY == NvTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    val hOverscroll = if (node.overscrollBehaviorX == NvTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    val defaultFling = if (node.scrollsVertically || node.scrollsHorizontally) ScrollableDefaults.flingBehavior() else null
    val splineDecay = if (node.scrollsVertically || node.scrollsHorizontally) rememberSplineBasedDecay<Float>() else null
    val vFling = if (node.scrollsVertically && defaultFling != null && splineDecay != null) {
        remember(defaultFling, splineDecay, liveScroll, controller) {
            prepareFlingBehavior(
                defaultFling, splineDecay, vertical = true, liveScroll, controller, prepareScratch, { latestNode }, { latestDisabled },
            ) { content }
        }
    } else null
    val hFling = if (node.scrollsHorizontally && defaultFling != null && splineDecay != null) {
        remember(defaultFling, splineDecay, liveScroll, controller) {
            prepareFlingBehavior(
                defaultFling, splineDecay, vertical = false, liveScroll, controller, prepareScratch, { latestNode }, { latestDisabled },
            ) { content }
        }
    } else null
    if (node.fadingEdgeLength > 0f) scroller = scroller.nvFadingEdges(node, across, down, density)
    val enabled = visible && !node.pointerEventsNone && !disabled
    if (node.scrollsVertically) {
        scroller = scroller.verticalScroll(down, enabled = enabled, overscrollEffect = vOverscroll, flingBehavior = vFling)
    }
    if (node.scrollsHorizontally) {
        scroller = scroller.horizontalScroll(across, enabled = enabled, overscrollEffect = hOverscroll, flingBehavior = hFling)
    }
    val clipped = node.scrollAxes == NvTables.Values.ScrollAxes.NONE
    if (clipped) scroller = scroller.clipToBounds()
    val box = Modifier.nvExactSize(contentW, contentH)
    val rtlShift = if (!clipped && node.scrollRtlShiftDp != 0f) node.scrollRtlShiftDp else 0f
    Box(scroller) {
        Box(if (clipped) box.offset((-target.x).dp, (-target.y).dp) else box) {
            if (rtlShift != 0f) {
                Box(Modifier.absoluteOffset(x = rtlShift.dp)) {
                    NvOwnText(node, visible, densityObj, controller.fontScale)
                    NvBackdropAwareChildren(scene, node.children) { child ->
                        NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentInCanvasMatrix = parentInCanvasMatrix)
                    }
                }
            } else {
                NvOwnText(node, visible, densityObj, controller.fontScale)
                NvBackdropAwareChildren(scene, node.children) { child ->
                    NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentInCanvasMatrix = parentInCanvasMatrix)
                }
            }
        }
    }
}

private data class ScrollSample(
    val across: Int, val down: Int, val endAcross: Int, val endDown: Int, val isMoving: Boolean, val request: Int,
)

/** Tells the runtime and the app where people have brought the container to. */
private fun NvSurfaceController.scrolled(id: Int, at: NvLiveScrollState, content: FloatArray) =
    scrolled(id, at.placeX, at.placeY, content[0], content[1])

private fun prepareFlingBehavior(
    delegate: FlingBehavior,
    decay: DecayAnimationSpec<Float>,
    vertical: Boolean,
    liveScroll: NvLiveScrollState,
    controller: NvSurfaceController,
    prepareScratch: FloatArray,
    latestNode: () -> NvNode,
    latestDisabled: () -> Boolean,
    content: () -> FloatArray,
): FlingBehavior = object : FlingBehavior {
    override suspend fun ScrollScope.performFling(initialVelocity: Float): Float {
        val cur = latestNode()
        val (cw, ch) = content()
        val density = liveScroll.density
        val state = if (vertical) liveScroll.down else liveScroll.across
        val ox = if (cur.scrollsHorizontally) liveScroll.xPx() / density else 0f
        val oy = if (cur.scrollsVertically) liveScroll.yPx() / density else 0f
        if (!latestDisabled() && cur.wantsScrollPrepare && abs(initialVelocity) > 1f) {
            val velDp = initialVelocity / density
            if (SceneSemantics.scrollPrepareRect(
                    ox, oy, cur.width, cur.height, cw, ch,
                    if (vertical) 0f else velDp,
                    if (vertical) velDp else 0f,
                    prepareScratch,
                )
            ) {
                controller.scrollPrepared(
                    cur.id,
                    prepareScratch[0],
                    prepareScratch[1],
                    prepareScratch[2],
                    prepareScratch[3],
                )
            }
        }
        val cfg = if (!latestDisabled()) controller.snapConfig(cur) else null
        if (cfg != null && (if (vertical) cfg.snapsY() else cfg.snapsX())) {
            val vp = if (vertical) cur.height else cur.width
            val maxDp = maxOf(0f, (if (vertical) ch else cw) - vp)
            if (vp > 0f && maxDp > 0.5f) {
                val rtlX = !vertical && cur.box.isRtl
                val curPx = state.value.toFloat()
                val projectedPx = decay.calculateTargetValue(curPx, initialVelocity)
                val maxPx = state.maxValue.toFloat()
                val curDp = if (rtlX) (curPx - maxPx) / density else curPx / density
                val projDp = if (rtlX) (projectedPx - maxPx) / density else projectedPx / density
                val res = ScrollSnap.resolveAxis(
                    cfg, !vertical, curDp, projDp, initialVelocity / density,
                    vp, if (rtlX) -maxDp else 0f, if (rtlX) 0f else maxDp, false,
                )
                if (res != null) {
                    if (vertical) liveScroll.originY = res.offset else liveScroll.originX = res.offset
                    val targetPx = if (rtlX) liveScroll.toPhysicalXPx(res.offset).toFloat() else res.offset * density
                    var prev = curPx
                    var remainingVel = initialVelocity
                    AnimationState(initialValue = curPx, initialVelocity = initialVelocity).animateTo(
                        targetValue = targetPx,
                        animationSpec = spring(stiffness = Spring.StiffnessMediumLow),
                    ) {
                        val delta = value - prev
                        val consumed = scrollBy(delta)
                        prev = value
                        remainingVel = velocity
                        if (abs(delta - consumed) > 0.5f) cancelAnimation()
                    }
                    return remainingVel
                }
            }
        }
        return with(delegate) { performFling(initialVelocity) }
    }
}

/** Tells what people scroll without a nested scroll event, and snaps when they are done. */
private suspend fun trackScroll(
    liveScroll: NvLiveScrollState,
    controller: NvSurfaceController,
    latestNode: () -> NvNode,
    latestDisabled: () -> Boolean,
    content: () -> FloatArray,
) = coroutineScope {
    if (!liveScroll.scrollsH && !liveScroll.scrollsV) return@coroutineScope
    var isGesture = false
    var request = latestNode().requestedScrollSeq
    var settleJob: Job? = null
    snapshotFlow {
        val (across, down) = liveScroll.across to liveScroll.down
        ScrollSample(across.value, down.value, across.maxValue, down.maxValue, liveScroll.isMoving, latestNode().requestedScrollSeq)
    }.collect { sample ->
        if (sample.request != request) {
            // The app has the last word: nothing snaps after it. A finger that still holds the container begins anew.
            request = sample.request
            isGesture = false
            settleJob?.cancel()
        }
        if (sample.isMoving) {
            if (!isGesture) liveScroll.beginGesture()
            isGesture = true
            settleJob?.cancel()
        }
        if (liveScroll.takeStep()) controller.scrolled(latestNode().id, liveScroll, content())
        if (isGesture && !sample.isMoving) {
            settleJob?.cancel()
            settleJob = launch {
                withFrameNanos {}
                withFrameNanos {}
                if (liveScroll.isMoving) return@launch
                isGesture = false
                val cur = latestNode()
                if (!cur.hasScrollSnap || latestDisabled() || cur.requestedScrollSeq != request) return@launch
                val curX = liveScroll.placeX
                val curY = liveScroll.placeY
                val (cw, ch) = content()
                val cfg = controller.snapConfig(cur)
                val snap = ScrollSnap.resolve2D(
                    cfg, cur.scrollAxes, cur.scrollPaging,
                    liveScroll.originX, liveScroll.originY, curX, curY, curX - liveScroll.originX, curY - liveScroll.originY,
                    cur.width, cur.height, cw, ch, false, cur.box.isRtl,
                )
                if (abs(snap.x - curX) > 0.5f || abs(snap.y - curY) > 0.5f) {
                    liveScroll.moveTo(snap.x, snap.y)
                    controller.scrolled(cur.id, liveScroll, content())
                }
                val after = latestNode()
                val isThere = abs(liveScroll.placeX - snap.x) <= 0.5f && abs(liveScroll.placeY - snap.y) <= 0.5f
                if ((after.scrollPaging || (cfg != null && snap.snapped())) && after.wantsScrollSnap && !latestDisabled() &&
                    after.requestedScrollSeq == request && isThere
                ) {
                    controller.scrollSnapped(after.id, snap.x, snap.y, cw, ch, snap.itemIndexPlusOne)
                }
            }
        }
    }
}
