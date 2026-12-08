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
) {
    val across = rememberScrollState()
    val down = rememberScrollState()
    val contentW = node.scrollContentWidth
    val contentH = node.scrollContentHeight
    val densityObj = LocalDensity.current
    val density = densityObj.density
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    val latestNode by rememberUpdatedState(node)
    val reported = remember { FloatArray(2) }
    val programmatic = remember { mutableIntStateOf(0) }
    LaunchedEffect(node.id, node.scrollAxes, density) {
        trackScroll(across, down, node, controller, density, reported, programmatic, { latestNode }) { content }
    }
    val target = node.scrollOffset
    val lastSeq = remember(node.id) { intArrayOf(node.requestedScrollSeq) }
    LaunchedEffect(node.id, node.scrollAxes, target, node.requestedScrollSeq, density, across.maxValue, down.maxValue) {
        val seek = node.requestedScrollSeq != 0 && node.requestedScrollSeq != lastSeq[0]
        lastSeq[0] = node.requestedScrollSeq
        suspend fun sync(s: ScrollState, i: Int, dest: Float) {
            if (seek || !s.isScrollInProgress) {
                reported[i] = dest
                val px = (dest * density).roundToInt()
                if (s.value != px) {
                    programmatic.intValue++
                    try { s.scrollTo(px) } finally { programmatic.intValue-- }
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
    var scroller = if (containX || containY) {
        base.nestedScroll(remember(containX, containY) {
            object : NestedScrollConnection {
                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) =
                    Offset(if (containX) available.x else 0f, if (containY) available.y else 0f)
                override suspend fun onPostFling(consumed: Velocity, available: Velocity) =
                    Velocity(if (containX) available.x else 0f, if (containY) available.y else 0f)
            }
        })
    } else base
    val vOverscroll = if (node.overscrollBehaviorY == NvTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    val hOverscroll = if (node.overscrollBehaviorX == NvTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    if (node.fadingEdgeLength > 0f) scroller = scroller.nvFadingEdges(node, across, down, density)
    val enabled = visible && !node.pointerEventsNone && !node.semantics.disabled
    if (node.scrollsVertically) scroller = scroller.verticalScroll(down, enabled = enabled, overscrollEffect = vOverscroll)
    if (node.scrollsHorizontally) scroller = scroller.horizontalScroll(across, enabled = enabled, overscrollEffect = hOverscroll)
    val clipped = node.scrollAxes == NvTables.Values.ScrollAxes.NONE
    if (clipped) scroller = scroller.clipToBounds()
    val box = Modifier.size(contentW.dp, contentH.dp)
    Box(scroller) {
        Box(if (clipped) box.offset((-target.x).dp, (-target.y).dp) else box) {
            NvOwnText(node, visible, densityObj, controller.fontScale)
            for (child in node.children) NvNodeContent(scene, child, controller, visible)
        }
    }
}

private data class ScrollSample(val ax: Int, val ay: Int, val scrolling: Boolean, val prog: Boolean)

private suspend fun trackScroll(
    across: ScrollState,
    down: ScrollState,
    node: NvNode,
    controller: NvSurfaceController,
    density: Float,
    reported: FloatArray,
    programmatic: MutableIntState,
    latestNode: () -> NvNode,
    content: () -> FloatArray,
) = coroutineScope {
    if (!node.scrollsHorizontally && !node.scrollsVertically) return@coroutineScope
    var wasUserScrolling = false
    var settleJob: Job? = null
    snapshotFlow {
        ScrollSample(across.value, down.value, across.isScrollInProgress || down.isScrollInProgress, programmatic.intValue > 0)
    }.collect { (ax, ay, scrolling, prog) ->
        val x = if (node.scrollsHorizontally) ax / density else reported[0]
        val y = if (node.scrollsVertically) ay / density else reported[1]
        if (prog) {
            settleJob?.cancel()
            settleJob = null
            wasUserScrolling = false
            reported[0] = x
            reported[1] = y
            return@collect
        }
        val settled = wasUserScrolling && !scrolling
        val user = scrolling || wasUserScrolling
        if (scrolling) {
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
            settleJob?.cancel()
            settleJob = launch {
                withFrameNanos {}
                withFrameNanos {}
                if (across.isScrollInProgress || down.isScrollInProgress || programmatic.intValue > 0) return@launch
                wasUserScrolling = false
                val cur = latestNode()
                if (!cur.scrollPaging || cur.semantics.disabled) return@launch
                val curX = if (cur.scrollsHorizontally) across.value / density else reported[0]
                val curY = if (cur.scrollsVertically) down.value / density else reported[1]
                val (cw, ch) = content()
                val snapX = if (cur.scrollsHorizontally) SceneSemantics.pagingSnapAxis(curX, cur.width, cw) else curX
                val snapY = if (cur.scrollsVertically) SceneSemantics.pagingSnapAxis(curY, cur.height, ch) else curY
                val sdx = snapX - reported[0]
                val sdy = snapY - reported[1]
                if (abs(sdx) > 0.5f || abs(sdy) > 0.5f) {
                    programmatic.intValue++
                    try {
                        reported[0] = snapX
                        reported[1] = snapY
                        if (cur.scrollsHorizontally) across.scrollTo((snapX * density).roundToInt())
                        if (cur.scrollsVertically) down.scrollTo((snapY * density).roundToInt())
                    } finally {
                        programmatic.intValue--
                    }
                    controller.scrolled(cur.id, sdx, sdy, snapX, snapY, cw, ch)
                }
                if (cur.wantsScrollSnap && !cur.semantics.disabled) {
                    controller.scrollSnapped(cur.id, snapX, snapY, cw, ch)
                }
            }
        }
    }
}
