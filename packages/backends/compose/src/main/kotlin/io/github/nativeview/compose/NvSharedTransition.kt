package io.github.nativeview.compose

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.activity.BackEventCompat
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibilityScope
import androidx.compose.animation.ExperimentalSharedTransitionApi
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.SharedTransitionScope
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import io.github.nativeview.host.SharedTransitions
import io.github.nativeview.host.generated.NvTables
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.Flow

/**
 * Live predictive-back gesture scrub state read strictly inside `graphicsLayer` (draw phase),
 * so 60/120 Hz back gestures trigger zero Compose recompositions.
 */
@Stable
internal class NvZoomScrubState {
    var progress: Float by mutableFloatStateOf(0f)
    var swipeEdge: Int by mutableIntStateOf(SharedTransitions.EDGE_LEFT)
    var active: Boolean by mutableStateOf(false)

    fun reset() {
        active = false
        progress = 0f
    }
}

@OptIn(ExperimentalSharedTransitionApi::class)
internal val LocalNvSharedTransitionScope = staticCompositionLocalOf<SharedTransitionScope?> { null }
internal val LocalNvAnimatedVisibilityScope = staticCompositionLocalOf<AnimatedVisibilityScope?> { null }
internal val LocalNvZoomScrubState = staticCompositionLocalOf<NvZoomScrubState?> { null }
internal val LocalNvReducedMotion = staticCompositionLocalOf { false }

/**
 * Intercepts Android system Back / API 34+ Predictive Back gestures when an overlay owns close
 * requests or the runtime has a Back/KeyDown handler, driving [scrubState] live during the swipe
 * and forwarding `GoBack` through [NvSurfaceController.forwardBackGesture] on commit.
 */
@Composable
internal fun NvPredictiveBackZoomHandler(
    controller: NvSurfaceController,
    scene: NvSceneState,
    context: Context,
    scrubState: NvZoomScrubState,
) {
    val enabled = scene.closeTarget != 0 || scene.hasBackHandler
    PredictiveBackHandler(enabled = enabled) { progressFlow: Flow<BackEventCompat> ->
        try {
            progressFlow.collect { ev ->
                scrubState.active = true
                scrubState.swipeEdge =
                    if (ev.swipeEdge == BackEventCompat.EDGE_RIGHT) SharedTransitions.EDGE_RIGHT
                    else SharedTransitions.EDGE_LEFT
                scrubState.progress = ev.progress.coerceIn(0f, 1f)
            }
            scrubState.reset()
            val target = scene.closeTarget
            val consumed = controller.forwardBackGesture()
            if (!consumed && target == 0) {
                findActivityForBack(context)?.finish()
            }
        } catch (e: CancellationException) {
            scrubState.reset()
            throw e
        }
    }
}

/**
 * Wraps surface content in Compose's [SharedTransitionLayout] so visible `nv.shared_transition`
 * elements animate with `Modifier.sharedElement` across `ZoomDestination` route transitions,
 * while remaining a zero-switch fast path whenever no `ZoomDestination` is active.
 */
@OptIn(ExperimentalSharedTransitionApi::class)
@Composable
internal fun NvSharedTransitionHost(
    scene: NvSceneState,
    scrubState: NvZoomScrubState,
    reducedMotion: Boolean,
    content: @Composable () -> Unit,
) {
    val destKey = scene.sharedTransitions.destination?.id ?: 0
    SharedTransitionLayout {
        val sharedScope = this
        AnimatedContent(
            targetState = destKey,
            transitionSpec = {
                if (reducedMotion) {
                    fadeIn(tween(0)) togetherWith fadeOut(tween(0))
                } else {
                    fadeIn(tween(220, easing = FastOutSlowInEasing)) togetherWith
                        fadeOut(tween(180, easing = FastOutSlowInEasing))
                }
            },
            label = "nv-shared-transition",
        ) { _ ->
            CompositionLocalProvider(
                LocalNvSharedTransitionScope provides sharedScope,
                LocalNvAnimatedVisibilityScope provides this,
                LocalNvZoomScrubState provides scrubState,
                LocalNvReducedMotion provides reducedMotion,
            ) {
                content()
            }
        }
    }
}

/**
 * Attaches Compose `Modifier.sharedElement` for native `nv.shared_transition` elements and
 * container-zoom entry + live predictive-back `graphicsLayer` scrubbing for active
 * `ZoomDestination` containers.
 */
@OptIn(ExperimentalSharedTransitionApi::class)
internal fun Modifier.nvSharedTransition(node: NvNode, scene: NvSceneState): Modifier {
    val tag = node.sharedTransitionTag ?: return this
    if (node.sharedTransitionRole == NvTables.Values.SharedTransitionRole.ZOOM_DESTINATION) {
        return this.nvZoomDestinationEffect(node.id, tag, scene.sharedTransitions)
    }
    return composed {
        val sharedScope = LocalNvSharedTransitionScope.current
        val animScope = LocalNvAnimatedVisibilityScope.current
        val reduced = LocalNvReducedMotion.current
        if (sharedScope == null || animScope == null || reduced) {
            this
        } else {
            with(sharedScope) {
                this@composed.sharedElement(
                    sharedContentState = rememberSharedContentState(key = tag),
                    animatedVisibilityScope = animScope,
                )
            }
        }
    }
}

private fun Modifier.nvZoomDestinationEffect(
    nodeId: Int,
    tag: String,
    snapshot: SharedTransitions.Snapshot,
): Modifier = composed {
    val scrub = LocalNvZoomScrubState.current
    val reduced = LocalNvReducedMotion.current
    val dest = snapshot.destination?.takeIf { it.id == nodeId }
    val hasSource = dest?.source != null
    val entryProgress = remember(nodeId, tag) { Animatable(if (hasSource && !reduced) 0f else 1f) }
    LaunchedEffect(nodeId, tag, hasSource, reduced) {
        if (hasSource && !reduced && entryProgress.value < 1f) {
            entryProgress.animateTo(1f, animationSpec = tween(300, easing = FastOutSlowInEasing))
        } else {
            entryProgress.snapTo(1f)
        }
    }
    val scratch = remember { SharedTransitions.ScrubTransform() }
    this.graphicsLayer {
        val isScrubbing = scrub != null && scrub.active && scrub.progress > 0f
        if (isScrubbing && dest != null) {
            if (reduced) {
                alpha = 1f - 0.12f * scrub!!.progress
            } else {
                SharedTransitions.computePredictiveBackScrub(dest, scrub!!.progress, scrub.swipeEdge, scratch)
                scaleX = scratch.scale
                scaleY = scratch.scale
                translationX = scratch.translationXDp * density
                translationY = scratch.translationYDp * density
                alpha = scratch.alpha
                if (scratch.cornerRadiusDp > 0.5f) {
                    shape = RoundedCornerShape(scratch.cornerRadiusDp.dp)
                    clip = true
                } else {
                    shape = RectangleShape
                    clip = false
                }
            }
        } else if (entryProgress.value < 0.999f && dest != null && dest.source != null) {
            SharedTransitions.computeZoomEntry(dest, entryProgress.value, scratch)
            scaleX = scratch.scale
            scaleY = scratch.scale
            translationX = scratch.translationXDp * density
            translationY = scratch.translationYDp * density
            alpha = scratch.alpha
            if (scratch.cornerRadiusDp > 0.5f) {
                shape = RoundedCornerShape(scratch.cornerRadiusDp.dp)
                clip = true
            } else {
                shape = RectangleShape
                clip = false
            }
        }
    }
}

private fun findActivityForBack(context: Context): Activity? {
    var cur: Context? = context
    while (cur is ContextWrapper) {
        if (cur is Activity) return cur
        cur = cur.baseContext
    }
    return null
}
