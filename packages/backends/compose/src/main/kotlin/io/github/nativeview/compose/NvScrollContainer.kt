package io.github.nativeview.compose

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberOverscrollEffect
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.SceneSemantics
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
) {
    val across = rememberScrollState()
    val down = rememberScrollState()
    val contentW = node.scrollContentWidth
    val contentH = node.scrollContentHeight
    val densityObj = LocalDensity.current
    val density = densityObj.density
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    val latestNode by rememberUpdatedState(node)
    val latestDisabled by rememberUpdatedState(disabled)
    val reported = remember { FloatArray(2) }
    val programmaticDepth = remember { mutableIntStateOf(0) }
    val programmaticGen = remember { mutableIntStateOf(0) }
    LaunchedEffect(node.id, node.scrollAxes, density) {
        trackScroll(across, down, node, controller, density, reported, programmaticDepth, programmaticGen, { latestNode }, { latestDisabled }) { content }
    }
    val target = node.scrollOffset
    val lastSeq = remember(node.id) { intArrayOf(node.requestedScrollSeq) }
    LaunchedEffect(node.id, node.scrollAxes, target, node.requestedScrollSeq, density, across.maxValue, down.maxValue) {
        val seek = node.requestedScrollSeq != 0 && node.requestedScrollSeq != lastSeq[0]
        lastSeq[0] = node.requestedScrollSeq
        if (seek) {
            programmaticGen.intValue++
        }
        suspend fun sync(s: ScrollState, i: Int, dest: Float) {
            if (seek || !s.isScrollInProgress) {
                reported[i] = dest
                val px = (dest * density).roundToInt()
                if (s.value != px) {
                    programmaticGen.intValue++
                    programmaticDepth.intValue++
                    try { s.scrollTo(px) } finally { programmaticDepth.intValue-- }
                }
            } else if (abs(dest - reported[i]) > 0.5f) {
                reported[i] += s.dispatchRawDelta((dest - reported[i]) * density) / density
            }
        }
        if (node.scrollsHorizontally) sync(across, 0, target.x)
        if (node.scrollsVertically) sync(down, 1, target.y)
    }
    val containX = node.scrollsHorizontally && node.overscrollBehaviorX != NvTables.Values.OverscrollBehavior.AUTO
    val containY = node.scrollsVertically && node.overscrollBehaviorY != NvTables.Values.OverscrollBehavior.AUTO
    val latestContainX by rememberUpdatedState(containX)
    val latestContainY by rememberUpdatedState(containY)
    val latestLayoutDir by rememberUpdatedState(LocalLayoutDirection.current)
    val prepareScratch = remember { FloatArray(4) }
    var scroller = if (node.scrollsHorizontally || node.scrollsVertically) {
        base.nestedScroll(remember(across, down, controller, density) {
            object : NestedScrollConnection {
                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                    val cur = latestNode
                    if (programmaticDepth.intValue == 0 && !latestDisabled && (consumed.x != 0f || consumed.y != 0f)) {
                        val x = if (cur.scrollsHorizontally) across.value / density else reported[0]
                        val y = if (cur.scrollsVertically) down.value / density else reported[1]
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
                    val cur = latestNode
                    if (programmaticDepth.intValue == 0 && !latestDisabled && cur.wantsScrollPrepare) {
                        val hSign = if (latestLayoutDir == LayoutDirection.Rtl) 1f else -1f
                        val vx = if (cur.scrollsHorizontally && abs(available.x) > 1f) (available.x * hSign) / density else 0f
                        val vy = if (cur.scrollsVertically && abs(available.y) > 1f) -available.y / density else 0f
                        if (vx != 0f || vy != 0f) {
                            val ox = if (cur.scrollsHorizontally) across.value / density else 0f
                            val oy = if (cur.scrollsVertically) down.value / density else 0f
                            val (cw, ch) = content
                            if (SceneSemantics.scrollPrepareRect(ox, oy, cur.width, cur.height, cw, ch, vx, vy, prepareScratch)) {
                                controller.scrollPrepared(
                                    cur.id,
                                    prepareScratch[0],
                                    prepareScratch[1],
                                    prepareScratch[2],
                                    prepareScratch[3],
                                )
                            }
                        }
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
    if (node.fadingEdgeLength > 0f) scroller = scroller.nvFadingEdges(node, across, down, density)
    val enabled = visible && !node.pointerEventsNone && !disabled
    if (node.scrollsVertically) scroller = scroller.verticalScroll(down, enabled = enabled, overscrollEffect = vOverscroll)
    if (node.scrollsHorizontally) scroller = scroller.horizontalScroll(across, enabled = enabled, overscrollEffect = hOverscroll)
    val clipped = node.scrollAxes == NvTables.Values.ScrollAxes.NONE
    if (clipped) scroller = scroller.clipToBounds()
    val box = Modifier.size(contentW.dp, contentH.dp)
    Box(scroller) {
        Box(if (clipped) box.offset((-target.x).dp, (-target.y).dp) else box) {
            NvOwnText(node, visible, densityObj, controller.fontScale)
            for (child in node.children) NvNodeContent(scene, child, controller, visible, parentDisabled = disabled)
        }
    }
}

private data class ScrollSample(val ax: Int, val ay: Int, val scrolling: Boolean, val inProg: Boolean, val progGen: Int)

private suspend fun trackScroll(
    across: ScrollState,
    down: ScrollState,
    node: NvNode,
    controller: NvSurfaceController,
    density: Float,
    reported: FloatArray,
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
    }.collect { (ax, ay, scrolling, inProg, progGen) ->
        val x = if (node.scrollsHorizontally) ax / density else reported[0]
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
            if (!wasUserScrolling) userStartSeq = latestNode().requestedScrollSeq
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
                if (!cur.scrollPaging || latestDisabled() || cur.requestedScrollSeq != seqAtStart) return@launch
                val curX = if (cur.scrollsHorizontally) across.value / density else reported[0]
                val curY = if (cur.scrollsVertically) down.value / density else reported[1]
                val (cw, ch) = content()
                val snapX = if (cur.scrollsHorizontally) SceneSemantics.pagingSnapAxis(curX, cur.width, cw) else curX
                val snapY = if (cur.scrollsVertically) SceneSemantics.pagingSnapAxis(curY, cur.height, ch) else curY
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
                        if (cur.scrollsHorizontally) across.scrollTo((snapX * density).roundToInt())
                        if (cur.scrollsVertically) down.scrollTo((snapY * density).roundToInt())
                    } finally {
                        programmaticDepth.intValue--
                    }
                    controller.scrolled(cur.id, sdx, sdy, snapX, snapY, cw, ch)
                }
                val after = latestNode()
                if (after.scrollPaging && after.wantsScrollSnap && !latestDisabled() &&
                    after.requestedScrollSeq == seqAtStart &&
                    programmaticDepth.intValue == 0 && programmaticGen.intValue == expectedGen
                ) {
                    controller.scrollSnapped(after.id, snapX, snapY, cw, ch)
                }
            }
        }
    }
}
