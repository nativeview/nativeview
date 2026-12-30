package io.github.nativeview.compose

import androidx.compose.animation.core.AnimationState
import androidx.compose.animation.core.DecayAnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateTo
import androidx.compose.animation.core.calculateTargetValue
import androidx.compose.animation.core.spring
import androidx.compose.animation.rememberSplineBasedDecay
import androidx.compose.foundation.ScrollState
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
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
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
import io.github.nativeview.android.internal.NvWindowInsetsBridge
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.ScrollSnap
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlin.math.abs
import kotlin.math.roundToInt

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
    val liveScroll = remember(node.id, across, down) {
        NvLiveScrollState(across, down, node.scrollsHorizontally, node.scrollsVertically, node.box.isRtl, node.scrollOffset.x * density, node.scrollOffset.y * density)
    }
    liveScroll.scrollsH = node.scrollsHorizontally
    liveScroll.scrollsV = node.scrollsVertically
    liveScroll.isRtl = node.box.isRtl
    liveScroll.fallbackXPx = node.scrollOffset.x * density
    liveScroll.fallbackYPx = node.scrollOffset.y * density
    DisposableEffect(scene, node.id, liveScroll) {
        scene.liveScrollStates.put(node.id, liveScroll)
        onDispose {
            if (scene.liveScrollStates.get(node.id) === liveScroll) scene.liveScrollStates.remove(node.id)
        }
    }
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    val latestNode by rememberUpdatedState(node)
    val latestDisabled by rememberUpdatedState(disabled)
    val reported = remember { FloatArray(2) }
    // Where `scroll-snap-stop` counts from: the offset a gesture starts at, then the item its fling goes to.
    val gestureOrigin = remember { FloatArray(2) }
    val programmaticDepth = remember { mutableIntStateOf(0) }
    val programmaticGen = remember { mutableIntStateOf(0) }
    LaunchedEffect(node.id, node.scrollAxes, density) {
        trackScroll(liveScroll, across, down, node, controller, density, reported, gestureOrigin, programmaticDepth, programmaticGen, { latestNode }, { latestDisabled }) { content }
    }
    val target = node.scrollOffset
    val lastSeq = remember(node.id) { intArrayOf(node.requestedScrollSeq) }
    LaunchedEffect(node.id, node.scrollAxes, target, node.requestedScrollSeq, density, across.maxValue, down.maxValue, node.box.isRtl) {
        val seek = node.requestedScrollSeq != 0 && node.requestedScrollSeq != lastSeq[0]
        lastSeq[0] = node.requestedScrollSeq
        if (seek) {
            programmaticGen.intValue++
        }
        suspend fun sync(s: ScrollState, i: Int, dest: Float, rtlX: Boolean = false) {
            if (seek || !s.isScrollInProgress) {
                reported[i] = dest
                val px = if (rtlX) liveScroll.toPhysicalXPx(dest, density) else (dest * density).roundToInt()
                if (s.value != px) {
                    programmaticGen.intValue++
                    programmaticDepth.intValue++
                    try { s.scrollTo(px) } finally { programmaticDepth.intValue-- }
                }
            } else if (abs(dest - reported[i]) > 0.5f) {
                reported[i] += s.dispatchRawDelta((dest - reported[i]) * density) / density
            }
        }
        if (node.scrollsHorizontally) sync(across, 0, target.x, rtlX = node.box.isRtl)
        if (node.scrollsVertically) sync(down, 1, target.y)
    }
    val containX = node.scrollsHorizontally && node.overscrollBehaviorX != NvTables.Values.OverscrollBehavior.AUTO
    val containY = node.scrollsVertically && node.overscrollBehaviorY != NvTables.Values.OverscrollBehavior.AUTO
    val latestContainX by rememberUpdatedState(containX)
    val latestContainY by rememberUpdatedState(containY)
    val hostView = LocalView.current
    val interactiveIme = remember(hostView) { NvWindowInsetsBridge.InteractiveImeDrag(hostView) }
    DisposableEffect(interactiveIme) {
        onDispose { interactiveIme.cancel() }
    }
    val prepareScratch = remember { FloatArray(4) }
    var scroller = if (node.scrollsHorizontally || node.scrollsVertically) {
        base.nestedScroll(remember(across, down, controller, density, hostView, interactiveIme) {
            object : NestedScrollConnection {
                override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                    val cur = latestNode
                    if (source == NestedScrollSource.UserInput && programmaticDepth.intValue == 0 && !latestDisabled) {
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
                    val cur = latestNode
                    if (programmaticDepth.intValue == 0 && !latestDisabled && (consumed.x != 0f || consumed.y != 0f)) {
                        val x = if (cur.scrollsHorizontally) liveScroll.xPx() / density else reported[0]
                        val y = if (cur.scrollsVertically) liveScroll.yPx() / density else reported[1]
                        val dx = x - reported[0]
                        val dy = y - reported[1]
                        if (dx != 0f || dy != 0f) {
                            reported[0] = x
                            reported[1] = y
                            val (w, h) = content
                            controller.scrolled(cur.id, dx, dy, x, y, w, h)
                        }
                    }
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
        remember(defaultFling, splineDecay, liveScroll, across, down, controller, density) {
            prepareFlingBehavior(
                defaultFling, splineDecay, vertical = true, liveScroll, across, down, controller, density,
                programmaticDepth, prepareScratch, gestureOrigin, { latestNode }, { latestDisabled },
            ) { content }
        }
    } else null
    val hFling = if (node.scrollsHorizontally && defaultFling != null && splineDecay != null) {
        remember(defaultFling, splineDecay, liveScroll, across, down, controller, density) {
            prepareFlingBehavior(
                defaultFling, splineDecay, vertical = false, liveScroll, across, down, controller, density,
                programmaticDepth, prepareScratch, gestureOrigin, { latestNode }, { latestDisabled },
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

private data class ScrollSample(val ax: Int, val ay: Int, val scrolling: Boolean, val inProg: Boolean, val progGen: Int)

private fun prepareFlingBehavior(
    delegate: FlingBehavior,
    decay: DecayAnimationSpec<Float>,
    vertical: Boolean,
    liveScroll: NvLiveScrollState,
    across: ScrollState,
    down: ScrollState,
    controller: NvSurfaceController,
    density: Float,
    programmaticDepth: MutableIntState,
    prepareScratch: FloatArray,
    gestureOrigin: FloatArray,
    latestNode: () -> NvNode,
    latestDisabled: () -> Boolean,
    content: () -> FloatArray,
): FlingBehavior = object : FlingBehavior {
    override suspend fun ScrollScope.performFling(initialVelocity: Float): Float {
        val cur = latestNode()
        val (cw, ch) = content()
        val ox = if (cur.scrollsHorizontally) liveScroll.xPx() / density else 0f
        val oy = if (cur.scrollsVertically) liveScroll.yPx() / density else 0f
        if (programmaticDepth.intValue == 0 && !latestDisabled() && cur.wantsScrollPrepare && abs(initialVelocity) > 1f) {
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
        val cfg = if (programmaticDepth.intValue == 0 && !latestDisabled()) controller.snapConfig(cur) else null
        if (cfg != null && (if (vertical) cfg.snapsY() else cfg.snapsX())) {
            val vp = if (vertical) cur.height else cur.width
            val maxDp = maxOf(0f, (if (vertical) ch else cw) - vp)
            if (vp > 0f && maxDp > 0.5f) {
                val rtlX = !vertical && cur.box.isRtl
                val curPx = if (vertical) down.value.toFloat() else across.value.toFloat()
                val projectedPx = decay.calculateTargetValue(curPx, initialVelocity)
                val maxPx = if (vertical) down.maxValue.toFloat() else across.maxValue.toFloat()
                val curDp = if (rtlX) (curPx - maxPx) / density else curPx / density
                val projDp = if (rtlX) (projectedPx - maxPx) / density else projectedPx / density
                val res = ScrollSnap.resolveAxis(
                    cfg, !vertical, curDp, projDp, initialVelocity / density,
                    vp, if (rtlX) -maxDp else 0f, if (rtlX) 0f else maxDp, false,
                )
                if (res != null) {
                    gestureOrigin[if (vertical) 1 else 0] = res.offset
                    val targetPx = if (rtlX) liveScroll.toPhysicalXPx(res.offset, density).toFloat() else res.offset * density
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

private suspend fun trackScroll(
    liveScroll: NvLiveScrollState,
    across: ScrollState,
    down: ScrollState,
    node: NvNode,
    controller: NvSurfaceController,
    density: Float,
    reported: FloatArray,
    gestureOrigin: FloatArray,
    programmaticDepth: MutableIntState,
    programmaticGen: MutableIntState,
    latestNode: () -> NvNode,
    latestDisabled: () -> Boolean,
    content: () -> FloatArray,
) = coroutineScope {
    if (!node.scrollsHorizontally && !node.scrollsVertically) return@coroutineScope
    var wasUserScrolling = false
    var userStartSeq = latestNode().requestedScrollSeq
    var lastProgGen = programmaticGen.intValue
    var selfSnapGen = -1
    var settleJob: Job? = null
    snapshotFlow {
        ScrollSample(
            across.value,
            down.value,
            across.isScrollInProgress || down.isScrollInProgress,
            programmaticDepth.intValue > 0,
            programmaticGen.intValue,
        )
    }.collect { (_, ay, scrolling, inProg, progGen) ->
        val x = if (node.scrollsHorizontally) liveScroll.xPx() / density else reported[0]
        val y = if (node.scrollsVertically) ay / density else reported[1]
        if (inProg || progGen != lastProgGen) {
            lastProgGen = progGen
            reported[0] = x
            reported[1] = y
            if (progGen != selfSnapGen) {
                settleJob?.cancel()
                settleJob = null
                wasUserScrolling = false
            }
            return@collect
        }
        val settled = wasUserScrolling && !scrolling
        val user = scrolling || wasUserScrolling
        if (scrolling) {
            if (!wasUserScrolling) {
                userStartSeq = latestNode().requestedScrollSeq
                gestureOrigin[0] = reported[0]
                gestureOrigin[1] = reported[1]
            }
            settleJob?.cancel()
            settleJob = null
            wasUserScrolling = true
        }
        val dx = x - reported[0]
        val dy = y - reported[1]
        reported[0] = x
        reported[1] = y
        val (w, h) = content()
        if (user && (dx != 0f || dy != 0f)) {
            controller.scrolled(node.id, dx, dy, x, y, w, h)
        }
        if (settled) {
            val genAtStart = lastProgGen
            val seqAtStart = userStartSeq
            settleJob?.cancel()
            settleJob = launch {
                withFrameNanos {}
                withFrameNanos {}
                if (across.isScrollInProgress || down.isScrollInProgress ||
                    programmaticDepth.intValue > 0 || programmaticGen.intValue != genAtStart
                ) return@launch
                wasUserScrolling = false
                val cur = latestNode()
                if (!cur.hasScrollSnap || latestDisabled() || cur.requestedScrollSeq != seqAtStart) return@launch
                val curX = if (cur.scrollsHorizontally) liveScroll.xPx() / density else reported[0]
                val curY = if (cur.scrollsVertically) liveScroll.yPx() / density else reported[1]
                val (cw, ch) = content()
                val cfg = controller.snapConfig(cur)
                val (fromX, fromY) = gestureOrigin
                val snap = ScrollSnap.resolve2D(
                    cfg, cur.scrollAxes, cur.scrollPaging,
                    fromX, fromY, curX, curY, curX - fromX, curY - fromY,
                    cur.width, cur.height, cw, ch, false, cur.box.isRtl,
                )
                val snapX = snap.x
                val snapY = snap.y
                val sdx = snapX - reported[0]
                val sdy = snapY - reported[1]
                var expectedGen = genAtStart
                if (abs(sdx) > 0.5f || abs(sdy) > 0.5f) {
                    val nextSelf = programmaticGen.intValue + 1
                    selfSnapGen = nextSelf
                    expectedGen = nextSelf
                    programmaticGen.intValue = nextSelf
                    programmaticDepth.intValue++
                    try {
                        reported[0] = snapX
                        reported[1] = snapY
                        if (cur.scrollsHorizontally) across.scrollTo(liveScroll.toPhysicalXPx(snapX, density))
                        if (cur.scrollsVertically) down.scrollTo((snapY * density).roundToInt())
                    } finally {
                        programmaticDepth.intValue--
                    }
                    controller.scrolled(cur.id, sdx, sdy, snapX, snapY, cw, ch)
                }
                val after = latestNode()
                val activeSnap = after.scrollPaging || (cfg != null && snap.snapped())
                if (activeSnap && after.wantsScrollSnap && !latestDisabled() &&
                    after.requestedScrollSeq == seqAtStart &&
                    programmaticDepth.intValue == 0 && programmaticGen.intValue == expectedGen
                ) {
                    controller.scrollSnapped(after.id, snapX, snapY, cw, ch, snap.itemIndexPlusOne)
                }
            }
        }
    }
}
