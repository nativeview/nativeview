package io.github.nativeview.modules.context_menu.compose

import android.view.WindowManager
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupPositionProvider
import androidx.compose.ui.window.PopupProperties
import io.github.nativeview.compose.NvNodeSubtree
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.modules.context_menu.AccessoryPlacement
import io.github.nativeview.modules.context_menu.ContextMenuModel
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

private const val ACCESSORY_FADE_MS = 180
private const val ACCESSORY_MOTION_MS = 200
private const val ACCESSORY_SCALE_START = 0.88f

@Composable
internal fun RenderAccessoryPopups(
    spec: ContextMenuModel.Spec,
    controller: NvSurfaceController,
) {
    val accessories = spec.accessories
    if (accessories.isEmpty()) return
    val density = LocalDensity.current
    val densityPx = density.density
    val isRtl = LocalLayoutDirection.current == LayoutDirection.Rtl
    val accessorySizesPx = accessories.map { acc ->
        val accNode = controller.scene[acc.nodeId]
        val w = if (accNode != null && accNode.width > 0f) accNode.width * densityPx else 0f
        val h = if (accNode != null && accNode.height > 0f) accNode.height * densityPx else 0f
        AccessoryPlacement.Size(w, h)
    }
    val estMenuW = ContextMenuModel.minWidthDp() * densityPx
    val estMenuH = AccessoryPlacement.estimateMenuHeightDp(spec.items, spec.title) * densityPx

    accessories.forEachIndexed { index, acc ->
        key(acc.nodeId) {
            val isStretched = acc.alignment == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET ||
                acc.alignment == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN
            var stretchedSizePx by remember(acc.nodeId, acc.alignment, acc.edge) {
                mutableStateOf<IntSize?>(null)
            }
            var resolvedEdge by remember(acc.nodeId, acc.edge) {
                mutableIntStateOf(acc.edge)
            }

            val positionProvider = remember(accessories, accessorySizesPx, index, densityPx, estMenuW, estMenuH) {
                object : PopupPositionProvider {
                    override fun calculatePosition(
                        anchorBounds: IntRect,
                        windowSize: IntSize,
                        layoutDirection: LayoutDirection,
                        popupContentSize: IntSize,
                    ): IntOffset {
                        val resolvedSizes = accessorySizesPx.toMutableList()
                        if (!isStretched && popupContentSize.width > 0 && popupContentSize.height > 0) {
                            resolvedSizes[index] = AccessoryPlacement.Size(
                                popupContentSize.width.toFloat(),
                                popupContentSize.height.toFloat(),
                            )
                        }
                        val previewRect = AccessoryPlacement.Rect(
                            anchorBounds.left.toFloat(),
                            anchorBounds.top.toFloat(),
                            anchorBounds.width.toFloat(),
                            anchorBounds.height.toFloat(),
                        )
                        val menuRect = AccessoryPlacement.Rect(
                            anchorBounds.left.toFloat(),
                            anchorBounds.bottom.toFloat(),
                            estMenuW,
                            estMenuH,
                        )
                        val viewport = AccessoryPlacement.Rect(
                            0f,
                            0f,
                            windowSize.width.toFloat(),
                            windowSize.height.toFloat(),
                        )
                        val placed = AccessoryPlacement.place(
                            accessories,
                            resolvedSizes,
                            previewRect,
                            menuRect,
                            viewport,
                            ContextMenuModel.viewportMarginDp(),
                            layoutDirection == LayoutDirection.Rtl,
                            densityPx,
                        )
                        val r = placed[index]
                        val targetRect = if (acc.location == ContextMenuModel.ACCESSORY_LOCATION_PREVIEW &&
                            !previewRect.isEmpty()
                        ) {
                            previewRect
                        } else {
                            menuRect
                        }
                        val edge = AccessoryPlacement.resolveEdge(
                            acc.edge,
                            targetRect,
                            viewport,
                            ContextMenuModel.viewportMarginDp(),
                            densityPx,
                        )
                        if (resolvedEdge != edge) {
                            resolvedEdge = edge
                        }
                        if (isStretched) {
                            val nextSize = IntSize(
                                r.width.roundToInt().coerceAtLeast(1),
                                r.height.roundToInt().coerceAtLeast(1),
                            )
                            if (stretchedSizePx != nextSize) {
                                stretchedSizePx = nextSize
                            }
                        }
                        return IntOffset(r.x.roundToInt(), r.y.roundToInt())
                    }
                }
            }

            val popupProperties = if (acc.interactive) {
                PopupProperties(
                    focusable = false,
                    dismissOnBackPress = false,
                    dismissOnClickOutside = false,
                    clippingEnabled = false,
                )
            } else {
                PopupProperties(
                    flags = WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                        WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                        WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    inheritSecurePolicy = true,
                    dismissOnBackPress = false,
                    dismissOnClickOutside = false,
                    excludeFromSystemGesture = true,
                    usePlatformDefaultWidth = false,
                )
            }

            val progress = remember(acc.nodeId, acc.transition, acc.transitionDelayMs) {
                Animatable(if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_NONE) 1f else 0f)
            }
            LaunchedEffect(acc.nodeId, acc.transition, acc.transitionDelayMs) {
                if (acc.transition != ContextMenuModel.ACCESSORY_TRANSITION_NONE) {
                    val delayMs = acc.transitionDelayMs.coerceIn(0, ContextMenuModel.MAX_TRANSITION_DELAY_MS).toLong()
                    if (delayMs > 0L) delay(delayMs)
                    val durationMs = if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_FADE) {
                        ACCESSORY_FADE_MS
                    } else {
                        ACCESSORY_MOTION_MS
                    }
                    progress.animateTo(
                        targetValue = 1f,
                        animationSpec = tween(durationMillis = durationMs, easing = FastOutSlowInEasing),
                    )
                }
            }

            Popup(
                popupPositionProvider = positionProvider,
                properties = popupProperties,
            ) {
                val stretched = stretchedSizePx
                val widthDp = stretched?.let { it.width.toFloat() / densityPx }
                val heightDp = stretched?.let { it.height.toFloat() / densityPx }
                val sizeMod = if (widthDp != null && heightDp != null) {
                    Modifier.size(width = widthDp.dp, height = heightDp.dp)
                } else {
                    Modifier
                }
                val animMod = if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_NONE) {
                    Modifier
                } else {
                    val slidePx = with(density) { 10.dp.toPx() }
                    Modifier.graphicsLayer {
                        val p = progress.value
                        alpha = p
                        when (acc.transition) {
                            ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE -> {
                                val s = ACCESSORY_SCALE_START + (1f - ACCESSORY_SCALE_START) * p
                                scaleX = s
                                scaleY = s
                            }
                            ContextMenuModel.ACCESSORY_TRANSITION_SLIDE -> {
                                val rem = (1f - p) * slidePx
                                when (resolvedEdge) {
                                    ContextMenuModel.ACCESSORY_EDGE_BOTTOM -> translationY = -rem
                                    ContextMenuModel.ACCESSORY_EDGE_LEADING ->
                                        translationX = if (isRtl) -rem else rem
                                    ContextMenuModel.ACCESSORY_EDGE_TRAILING ->
                                        translationX = if (isRtl) rem else -rem
                                    else -> translationY = rem
                                }
                            }
                        }
                    }
                }
                val scrubMod = rememberScrubAccessory(acc.nodeId, acc.interactive, controller)
                Box(modifier = sizeMod.then(animMod).then(scrubMod)) {
                    NvNodeSubtree(
                        controller = controller,
                        nodeId = acc.nodeId,
                        parentVisible = true,
                        parentDisabled = !acc.interactive,
                        forceRootOpaque = true,
                        widthOverrideDp = widthDp,
                        heightOverrideDp = heightDp,
                    )
                }
            }
        }
    }
}
