package io.github.nativeview.compose

import android.graphics.Matrix
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.pointerInput
import io.github.nativeview.android.internal.NvBoxContour
import io.github.nativeview.android.internal.NvBoxPainter
import io.github.nativeview.android.internal.NvMaskPainter
import io.github.nativeview.android.internal.NvTransformMatrix
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.BoxBorders
import io.github.nativeview.host.BoxShapeNative
import io.github.nativeview.host.Transform2D
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables

internal fun NvNode.usesCanvasMatrix(): Boolean = transform?.usesCanvasMatrix(width, height) == true

internal const val HIT_NONE = 0
internal const val HIT_TARGET = 1
internal const val HIT_OCCLUDED = 2
private const val HIT_OPAQUE_SURFACE = 3

/**
 * Zero-allocation handoff from [NvSurface]'s `Initial` raw-pointer dispatcher to [nvMatrixHitRouter]
 * so native-mode press indication distinguishes genuine `POINTER_UP` from synthetic `POINTER_CANCEL`
 * and child-consumed `Move` drags without misinterpreting raw-handler consumption.
 */
internal class NvRawPointerTrace {
    private var trackedPointerId: Long = Long.MIN_VALUE
    private var trackedKind: Int = -1
    private var trackedConsumedByRaw: Boolean = false

    fun arm(pointerId: Long) {
        trackedPointerId = pointerId
        trackedKind = -1
        trackedConsumedByRaw = false
    }

    fun disarm() {
        trackedPointerId = Long.MIN_VALUE
        trackedKind = -1
        trackedConsumedByRaw = false
    }

    fun beginEvent() {
        trackedKind = -1
        trackedConsumedByRaw = false
    }

    fun record(pointerId: Long, kind: Int, consumedByRaw: Boolean) {
        if (pointerId == trackedPointerId) {
            trackedKind = kind
            trackedConsumedByRaw = consumedByRaw
        }
    }

    fun markCancelled() {
        if (trackedPointerId != Long.MIN_VALUE) {
            trackedKind = NvAbi.INTERACTION_EVENT_POINTER_CANCEL
            trackedConsumedByRaw = false
        }
    }

    fun wasConsumedByRawHandler(pointerId: Long): Boolean =
        pointerId == trackedPointerId && trackedConsumedByRaw

    fun wasCancelled(pointerId: Long): Boolean =
        pointerId == trackedPointerId && trackedKind == NvAbi.INTERACTION_EVENT_POINTER_CANCEL

    fun wasRawPointerUp(pointerId: Long): Boolean =
        pointerId == trackedPointerId && trackedConsumedByRaw && trackedKind == NvAbi.INTERACTION_EVENT_POINTER_UP
}

/** Zero-allocation scratch state and output fields for [NvMatrixHitTest]. */
internal class NvMatrixHitScratch {
    val resolver = NvTransformMatrix()
    val tf = Transform2D()
    val inv = Matrix()
    val fwdValues = FloatArray(9)
    val pt = FloatArray(2)
    val borders = BoxBorders.Resolved()
    var zStack = IntArray(32)
    var zStackTop = 0

    var hitNodeId: Int = 0
    var hitLocalXDp: Float = 0f
    var hitLocalYDp: Float = 0f
    var hitInCanvasMatrix: Boolean = false

    fun clearHit() {
        hitNodeId = 0
        hitLocalXDp = 0f
        hitLocalYDp = 0f
        hitInCanvasMatrix = false
    }

    fun allocZSlice(count: Int): Int {
        val start = zStackTop
        val needed = start + count
        if (needed > zStack.size) zStack = zStack.copyOf(maxOf(needed, zStack.size * 2))
        zStackTop = needed
        return start
    }
}

/**
 * Zero-allocation inverse-mapped scene hit-tester for Compose `drawWithContent` projective/shear
 * matrix subtrees: enforces root/scroll/rounded/squircle/inset-border clips, foreground occlusion
 * (native controls and opaque surfaces), live Compose scroll offsets, sound Z-order across all
 * `Int` values, and behind-eye projective rejection (`w_fwd <= NEAR_EYE_EPS`).
 */
internal object NvMatrixHitTest {
    fun hitTestSurface(
        scene: NvSceneState,
        px: Float,
        py: Float,
        surfaceW: Float,
        surfaceH: Float,
        density: Float,
        scratch: NvMatrixHitScratch = NvMatrixHitScratch(),
        sticky: NvStickyState? = null,
    ): Int {
        scratch.clearHit()
        scratch.zStackTop = 0
        val root = scene.rootBox
        if (!root.visible) return HIT_NONE
        if (!passesBoxClip(root, px, py, surfaceW, surfaceH, density, forChildren = true, scratch = scratch)) {
            return HIT_NONE
        }
        val overlays = scene.overlays
        for (i in overlays.lastIndex downTo 0) {
            val ov = overlays[i]
            val res = hitNode(scene, ov.id, px, py, density, scene.rootDisabled, false, ov, scratch, sticky)
            if (res != HIT_NONE) return if (res == HIT_OPAQUE_SURFACE) HIT_OCCLUDED else res
            if (ov.isModal) return HIT_OCCLUDED
        }
        val rootRes = hitChildren(scene, scene.rootChildren, px, py, density, scene.rootDisabled, false, scratch, sticky)
        return if (rootRes == HIT_OPAQUE_SURFACE) HIT_OCCLUDED else rootRes
    }

    private fun hitNode(
        scene: NvSceneState,
        id: Int,
        px: Float,
        py: Float,
        density: Float,
        parentDisabled: Boolean,
        parentInMatrix: Boolean,
        overrideBounds: NvOverlay?,
        scratch: NvMatrixHitScratch,
        sticky: NvStickyState?,
    ): Int {
        val node = scene[id] ?: return HIT_NONE
        if (!node.box.visible || node.transform?.backfaceCulled == true) return HIT_NONE
        val disabled = parentDisabled || node.ownDisabled
        var sdx = 0f
        var sdy = 0f
        if (overrideBounds == null && sticky != null && sticky.isStickyUntracked(id)) {
            sticky.computeOffsetUntrackedDp(id, scratch.pt, scene.liveScrollStates, density)
            sdx = scratch.pt[0]
            sdy = scratch.pt[1]
        }
        val nx = ((overrideBounds?.x ?: node.x) + sdx) * density
        val ny = ((overrideBounds?.y ?: node.y) + sdy) * density
        val wPx = (overrideBounds?.width ?: node.width) * density
        val hPx = (overrideBounds?.height ?: node.height) * density
        var lx = px - nx
        var ly = py - ny
        val tr = node.transform
        val inMatrix = parentInMatrix || (tr?.usesCanvasMatrix(wPx / density, hPx / density) == true)
        if (tr != null) {
            val tf = tr.toTransform2D(scratch.tf)
            if (tf.hasTransformOps()) {
                val m = scratch.resolver.resolve(
                    tf, tr.stagePerspective, tr.hasStagePerspective,
                    tr.stageOriginX, tr.stageOriginY, wPx, hPx, density,
                )
                if (!m.invert(scratch.inv)) return HIT_NONE
                m.getValues(scratch.fwdValues)
                if (!NvTransformMatrix.unprojectPoint(scratch.fwdValues, scratch.inv, lx, ly, scratch.pt)) {
                    return HIT_NONE
                }
                lx = scratch.pt[0]
                ly = scratch.pt[1]
            }
        }
        val clipPath = node.box.clipPath
        if (clipPath != null && !BoxShapeNative.containsPointScaled(clipPath.bytes, lx, ly, wPx, hPx, density)) {
            return HIT_NONE
        }
        val maskImage = node.box.maskImage
        if (maskImage != null && !NvMaskPainter.containsPoint(maskImage, lx, ly, wPx, hPx, density)) {
            return HIT_NONE
        }
        val clipsScroll = node.kind == NvNodeKind.SCROLL
        val childClipped = if (node.box.clipsOverflow || clipsScroll) {
            !passesBoxClip(node.box, lx, ly, wPx, hPx, density, forChildren = true, scratch = scratch)
        } else false
        if (!childClipped && node.children.isNotEmpty()) {
            val liveScroll = if (clipsScroll) scene.liveScrollStates.get(node.id) else null
            val sxPx = liveScroll?.xPx() ?: if (clipsScroll) node.scrollOffset.x * density else 0f
            val syPx = liveScroll?.yPx() ?: if (clipsScroll) node.scrollOffset.y * density else 0f
            val childRes = hitChildren(scene, node.children, lx + sxPx, ly + syPx, density, disabled, inMatrix, scratch, sticky)
            if (childRes != HIT_NONE && !(childRes == HIT_OPAQUE_SURFACE && node.box.opacity < 0.999f)) {
                return childRes
            }
        }
        if (node.pointerEventsNone) return HIT_NONE
        val inSelf = lx >= 0f && ly >= 0f && lx <= wPx && ly <= hPx &&
            passesBoxClip(node.box, lx, ly, wPx, hPx, density, forChildren = false, scratch = scratch)
        if (!inSelf) return HIT_NONE
        if (!disabled && node.pressable) {
            scratch.hitNodeId = node.id
            scratch.hitLocalXDp = lx / density
            scratch.hitLocalYDp = ly / density
            scratch.hitInCanvasMatrix = inMatrix
            return HIT_TARGET
        }
        // Native/interactive controls, scroll containers, and disabled pressables always occlude;
        // pure opaque surfaces occlude within their compositing group (downgraded by translucent parents).
        if (node.componentSlot >= 0 || clipsScroll || node.hasPressEvent) return HIT_OCCLUDED
        if (isOpaqueSurface(node.box)) return HIT_OPAQUE_SURFACE
        return HIT_NONE
    }

    private fun hitChildren(
        scene: NvSceneState,
        children: List<Int>,
        px: Float,
        py: Float,
        density: Float,
        parentDisabled: Boolean,
        parentInMatrix: Boolean,
        scratch: NvMatrixHitScratch,
        sticky: NvStickyState?,
    ): Int {
        val count = children.size
        if (count == 0) return HIT_NONE
        var hasCustomZ = false
        for (i in 0 until count) {
            val cid = children[i]
            if ((scene[cid]?.box?.zIndex ?: 0) != 0 || (sticky != null && sticky.isStickyUntracked(cid))) {
                hasCustomZ = true; break
            }
        }
        if (!hasCustomZ) {
            for (i in count - 1 downTo 0) {
                val res = hitNode(scene, children[i], px, py, density, parentDisabled, parentInMatrix, null, scratch, sticky)
                if (res != HIT_NONE) return res
            }
            return HIT_NONE
        }
        // Insertion-sort child indices in reusable scratch slice by (paintRank desc, tree index desc).
        val base = scratch.allocZSlice(count)
        try {
            val buf = scratch.zStack
            for (k in 0 until count) {
                val idx = count - 1 - k
                val cid = children[idx]
                val rank = io.github.nativeview.host.StickyPosition.paintRank(
                    scene[cid]?.box?.zIndex ?: 0, sticky != null && sticky.isStickyUntracked(cid),
                )
                var pos = base + k
                while (pos > base) {
                    val prevIdx = buf[pos - 1]
                    val prevCid = children[prevIdx]
                    val prevRank = io.github.nativeview.host.StickyPosition.paintRank(
                        scene[prevCid]?.box?.zIndex ?: 0, sticky != null && sticky.isStickyUntracked(prevCid),
                    )
                    if (prevRank > rank || (prevRank == rank && prevIdx > idx)) break
                    buf[pos] = prevIdx
                    pos--
                }
                buf[pos] = idx
            }
            for (k in 0 until count) {
                val childIdx = scratch.zStack[base + k]
                val res = hitNode(scene, children[childIdx], px, py, density, parentDisabled, parentInMatrix, null, scratch, sticky)
                if (res != HIT_NONE) return res
            }
            return HIT_NONE
        } finally {
            scratch.zStackTop = base
        }
    }

    private fun passesBoxClip(
        box: NvBox,
        x: Float,
        y: Float,
        w: Float,
        h: Float,
        density: Float,
        forChildren: Boolean,
        scratch: NvMatrixHitScratch,
    ): Boolean {
        val cp = box.clipPath
        if (cp != null && !BoxShapeNative.containsPointScaled(cp.bytes, x, y, w, h, density)) return false
        val mask = box.maskImage
        if (mask != null && !NvMaskPainter.containsPoint(mask, x, y, w, h, density)) return false
        val rPx = if (box.radius.isFinite() && box.radius > 0f) box.radius * density else 0f
        if (forChildren && box.clipsOverflow) {
            BoxBorders.resolve(
                box.borderWidth, box.borderColor, box.borderStyle, box.boxBorders, box.isRtl,
                box.borderCornerJoin == NvTables.Values.BorderCornerJoin.FOLLOW_CURVE, scratch.borders,
            )
            val b = scratch.borders.widths
            val bt = NvBoxPainter.borderPx(b[0], density)
            val br = NvBoxPainter.borderPx(b[1], density)
            val bb = NvBoxPainter.borderPx(b[2], density)
            val bl = NvBoxPainter.borderPx(b[3], density)
            return NvBoxContour.containsContour(
                box.borderShape?.bytes, rPx, box.continuousCorners, density,
                0f, 0f, w, h, bt, br, bb, bl, x, y,
            )
        }
        if (!forChildren && (box.borderShape != null || (box.clipsOverflow && rPx > 0f))) {
            return NvBoxContour.containsContour(
                box.borderShape?.bytes, if (box.clipsOverflow) rPx else 0f, box.continuousCorners, density,
                0f, 0f, w, h, 0f, 0f, 0f, 0f, x, y,
            )
        }
        return x >= 0f && y >= 0f && x <= w && y <= h
    }

    private fun isOpaqueSurface(box: NvBox): Boolean {
        if (box.opacity < 0.999f) return false
        val fill = box.backgroundFill
        if (fill != null) {
            return when (fill.tag) {
                BackgroundFill.TAG_SOLID -> (fill.solidRgba ushr 24) == 0xFF
                BackgroundFill.TAG_WIDE_SOLID -> fill.a >= 0.999f
                else -> {
                    val count = fill.stopCount()
                    if (count <= 0) return false
                    for (i in 0 until count) if ((fill.stopRgba(i) ushr 24) != 0xFF) return false
                    true
                }
            }
        }
        return (box.background ushr 24) == 0xFF
    }
}

/**
 * Surface-level pointer router for nodes painted through `drawWithContent` projective/shear
 * matrices (and their descendants). Installed AFTER `NvSurface`'s raw-pointer / top-layer
 * light-dismiss handler so light-dismiss always observes `primaryPressDown()`.
 *
 * - When `!controller.handlesRawPointer`: handles press dispatch + `PressInteraction` indication on
 *   `Initial` DOWN, drains DOWN's own `Final` pass, then observes subsequent `Final` events so
 *   scroll drags cancel cleanly without self-cancelling the initial DOWN.
 * - When `controller.handlesRawPointer`: observes `Final` with `ignoreConsumed = true` on DOWN and
 *   uses [rawTrace] to distinguish genuine `POINTER_UP` from synthetic `ACTION_CANCEL` and child
 *   move consumption so matrix pressables keep accurate press indication under native runtime.
 */
internal fun Modifier.nvMatrixHitRouter(
    scene: NvSceneState,
    controller: NvSurfaceController,
    density: Float,
    rawTrace: NvRawPointerTrace = NvRawPointerTrace(),
): Modifier = pointerInput(controller, scene, density, rawTrace) {
    val scratch = NvMatrixHitScratch()
    awaitPointerEventScope {
        var activePress: PressInteraction.Press? = null
        var activeSource: MutableInteractionSource? = null
        fun cancelPress() {
            rawTrace.disarm()
            activePress?.let { p -> activeSource?.tryEmit(PressInteraction.Cancel(p)) }
            activePress = null
            activeSource = null
        }
        try {
            while (true) {
                val nativeMode = controller.handlesRawPointer
                val ev = awaitPointerEvent(if (nativeMode) PointerEventPass.Final else PointerEventPass.Initial)
                if (!scene.hasCanvasMatrixTransform) continue
                val down = ev.primaryPressDown(ignoreConsumed = nativeMode) ?: continue
                if (!nativeMode && down.isConsumed) continue
                val w = size.width.toFloat()
                val h = size.height.toFloat()
                if (NvMatrixHitTest.hitTestSurface(scene, down.position.x, down.position.y, w, h, density, scratch, controller.sticky) != HIT_TARGET) {
                    continue
                }
                if (!scratch.hitInCanvasMatrix) continue
                val targetId = scratch.hitNodeId
                if (!nativeMode) down.consume()
                val source = scene.matrixInteractions.get(targetId)
                if (source != null) {
                    val p = PressInteraction.Press(Offset(scratch.hitLocalXDp * density, scratch.hitLocalYDp * density))
                    activePress = p
                    activeSource = source
                    source.tryEmit(p)
                }
                if (nativeMode) {
                    rawTrace.arm(down.id.value)
                } else {
                    // Drain DOWN's own Final pass so the tracking loop below sees only subsequent
                    // Move / Release / Cancel events (never our own Initial DOWN consumption).
                    awaitPointerEvent(PointerEventPass.Final)
                }
                while (true) {
                    // Observe Final pass so scroll containers / drag gestures consuming Move cancel this press.
                    val next = awaitPointerEvent(PointerEventPass.Final)
                    val cur = next.changes.firstOrNull { it.id == down.id } ?: break
                    if (cur.pressed) {
                        val stolenByChild = cur.isConsumed && !(nativeMode && rawTrace.wasConsumedByRawHandler(cur.id.value))
                        if (stolenByChild) { cancelPress(); break }
                        continue
                    }
                    val isGenuineRelease = cur.previousPressed && next.type == PointerEventType.Release &&
                        if (nativeMode) {
                            !rawTrace.wasCancelled(cur.id.value) &&
                                (!cur.isConsumed || rawTrace.wasRawPointerUp(cur.id.value))
                        } else {
                            !cur.isConsumed
                        }
                    val upValid = isGenuineRelease &&
                        NvMatrixHitTest.hitTestSurface(scene, cur.position.x, cur.position.y, w, h, density, scratch, controller.sticky) == HIT_TARGET &&
                        scratch.hitNodeId == targetId
                    if (upValid) {
                        rawTrace.disarm()
                        activePress?.let { p -> activeSource?.tryEmit(PressInteraction.Release(p)) }
                        activePress = null
                        activeSource = null
                        if (!nativeMode) {
                            cur.consume()
                            controller.clickFromNative(targetId, scratch.hitLocalXDp, scratch.hitLocalYDp)
                        }
                    } else {
                        cancelPress()
                    }
                    break
                }
                cancelPress()
            }
        } finally {
            cancelPress()
        }
    }
}
