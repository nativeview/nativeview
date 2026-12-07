package io.github.nativeview.compose

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.view.KeyEvent
import io.github.nativeview.android.NvReducedMotionObserver
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberOverscrollEffect
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.host.generated.NvTables
import kotlin.math.roundToInt

/**
 * Renders a runtime surface: every node of [NvSurfaceController.scene] as a positioned
 * composable (text, scroll container, box, plus registered module components), with runtime
 * layout measured by Compose's own text stack and input sent back as runtime events.
 */
@Composable
fun NvSurface(
    controller: NvSurfaceController,
    modifier: Modifier = Modifier,
    onEvent: ((NvEmittedEvent) -> Unit)? = null,
    hostBridge: NvHostBridge? = null,
) {
    val density = LocalDensity.current
    LaunchedEffect(controller, density.fontScale) {
        controller.onFontScaleChanged(density.fontScale)
    }
    val textScale = controller.fontScale
    val measurer = key(controller.fontScaleEpoch, textScale, density.fontScale) { rememberTextMeasurer() }
    DisposableEffect(controller, measurer, density, textScale) {
        controller.setTextMeasurer(NvComposeTextMeasurer(measurer, density, textScale))
        onDispose { controller.setTextMeasurer(null) }
    }
    if (onEvent != null) {
        val currentOnEvent by rememberUpdatedState(onEvent)
        DisposableEffect(controller) {
            val handler: (NvEmittedEvent) -> Unit = { currentOnEvent(it) }
            controller.onEvent = handler
            onDispose {
                if (controller.onEvent === handler) controller.onEvent = null
            }
        }
    }
    if (hostBridge != null) {
        DisposableEffect(controller, hostBridge) {
            controller.setHostBridge(hostBridge)
            onDispose { controller.setHostBridge(null) }
        }
    }
    var sizePx by remember { mutableStateOf(IntSize.Zero) }
    val densityValue = density.density
    val viewConfig = LocalViewConfiguration.current
    val context = androidx.compose.ui.platform.LocalContext.current
    LaunchedEffect(controller, viewConfig, densityValue) {
        if (densityValue > 0f) {
            controller.setGestureSettings(
                touchSlopDp = viewConfig.touchSlop / densityValue,
                mouseDragSlopPx = 0f,
                longPressMs = viewConfig.longPressTimeoutMillis.toInt(),
                doubleTapMs = viewConfig.doubleTapTimeoutMillis.toInt(),
                minFlingDpS = 0f,
            )
        }
    }
    DisposableEffect(controller, context) {
        val observer = NvReducedMotionObserver(context, null) { reduced ->
            controller.setReducedMotion(reduced)
        }
        observer.register()
        onDispose { observer.unregister() }
    }
    LaunchedEffect(controller, sizePx, densityValue) {
        if (sizePx.width > 0 && sizePx.height > 0 && densityValue > 0f) {
            controller.setViewport(sizePx.width / densityValue, sizePx.height / densityValue, densityValue)
        }
    }
    // Updated inside `onGloballyPositioned` and read strictly inside `snapshotFlow` -> 0 recompositions.
    val surfaceBottomInWindowPx = remember { mutableIntStateOf(0) }
    NvWindowInsetsObserver(controller, surfaceBottomInWindowPx)
    val scene = controller.scene
    val root = scene.rootBox
    val hasModal = scene.topmostModal != 0
    // Back is intercepted when an overlay owns close requests or the runtime has a Back/KeyDown
    // handler; if the runtime passes Back through without an overlay, exit the hosting Activity.
    BackHandler(enabled = scene.closeTarget != 0 || scene.hasBackHandler) {
        val target = scene.closeTarget
        val consumed = controller.forwardBackGesture()
        if (!consumed && target == 0) {
            findHostActivity(context)?.finish()
        }
    }
    val focusManager = LocalFocusManager.current
    LaunchedEffect(scene.topmostModal) {
        if (scene.topmostModal != 0) {
            focusManager.clearFocus(force = true)
        }
    }
    Box(
        modifier
            .onSizeChanged {
                sizePx = it
                if (it.width > 0 && it.height > 0 && densityValue > 0f) {
                    controller.setViewport(it.width / densityValue, it.height / densityValue, densityValue)
                }
            }
            .onGloballyPositioned { coords ->
                surfaceBottomInWindowPx.intValue = (coords.positionInWindow().y + coords.size.height).roundToInt()
            }
            // Forward raw pointer samples (or top-layer press fallback for fake-host tests) before
            // child composables see them; consume when core returns MODAL_BARRIER | CLAIMED | CONSUMED.
            .pointerInput(controller, densityValue) {
                awaitPointerEventScope {
                    var prevButtons = 0
                    try {
                        while (true) {
                            val ev = awaitPointerEvent(PointerEventPass.Initial)
                            if (!controller.handlesRawPointer) {
                                val p = ev.primaryPressDown() ?: continue
                                controller.pressTopLayer(p.position.x / densityValue, p.position.y / densityValue)
                                continue
                            }
                            if (ev.type != PointerEventType.Press && ev.type != PointerEventType.Move &&
                                ev.type != PointerEventType.Enter && ev.type != PointerEventType.Release &&
                                ev.type != PointerEventType.Exit
                            ) {
                                continue
                            }
                            val rawButtons =
                                (if (ev.buttons.isPrimaryPressed) 1 else 0) or
                                    (if (ev.buttons.isSecondaryPressed) 2 else 0) or
                                    (if (ev.buttons.isTertiaryPressed) 4 else 0)
                            val changed = rawButtons xor prevButtons
                            val button = when {
                                (changed and 2) != 0 -> 2
                                (changed and 4) != 0 -> 1
                                (changed and 1) != 0 -> 0
                                (rawButtons and 2) != 0 -> 2
                                (rawButtons and 4) != 0 -> 1
                                else -> 0
                            }
                            prevButtons = rawButtons
                            val consumeMask = NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER or
                                NvRuntimeAbi.POINTER_OUTCOME_CLAIMED or
                                NvRuntimeAbi.POINTER_OUTCOME_CONSUMED
                            var awaitFinalClear = false
                            for (change in ev.changes) {
                                val kind = when {
                                    ev.type == PointerEventType.Exit -> NvAbi.INTERACTION_EVENT_POINTER_LEAVE
                                    !change.previousPressed && change.pressed -> NvAbi.INTERACTION_EVENT_POINTER_DOWN
                                    change.previousPressed && !change.pressed -> NvAbi.INTERACTION_EVENT_POINTER_UP
                                    ev.type == PointerEventType.Press && changed != 0 -> NvAbi.INTERACTION_EVENT_POINTER_DOWN
                                    ev.type == PointerEventType.Release && changed != 0 -> NvAbi.INTERACTION_EVENT_POINTER_UP
                                    else -> NvAbi.INTERACTION_EVENT_POINTER_MOVE
                                }
                                val ptype = when (change.type) {
                                    PointerType.Mouse -> NvAbi.POINTER_TYPE_MOUSE
                                    PointerType.Stylus, PointerType.Eraser -> NvAbi.POINTER_TYPE_PEN
                                    else -> NvAbi.POINTER_TYPE_TOUCH
                                }
                                val buttons = if (rawButtons == 0 && ptype != NvAbi.POINTER_TYPE_MOUSE &&
                                    (kind == NvAbi.INTERACTION_EVENT_POINTER_DOWN || kind == NvAbi.INTERACTION_EVENT_POINTER_MOVE)
                                ) 1 else rawButtons
                                val outcome = controller.dispatchPointerRaw(
                                    kind = kind,
                                    timestampUs = change.uptimeMillis * 1000L,
                                    xDp = change.position.x / densityValue,
                                    yDp = change.position.y / densityValue,
                                    pointerId = change.id.value.toInt(),
                                    pointerType = ptype,
                                    button = button,
                                    buttons = buttons,
                                    pressure = change.pressure,
                                )
                                if ((outcome and consumeMask) != 0) {
                                    change.consume()
                                } else if (kind == NvAbi.INTERACTION_EVENT_POINTER_UP && button == 0) {
                                    awaitFinalClear = true
                                }
                            }
                            if (awaitFinalClear) {
                                awaitPointerEvent(PointerEventPass.Final)
                                controller.clearRawPointerRelease()
                            }
                        }
                    } finally {
                        controller.clearRawPointerRelease()
                        if (controller.handlesRawPointer) {
                            controller.dispatchPointerRaw(
                                kind = NvAbi.INTERACTION_EVENT_POINTER_CANCEL,
                                timestampUs = 0L,
                                xDp = 0f,
                                yDp = 0f,
                                pointerId = NvAbi.POINTER_ID_ALL,
                                pointerType = NvAbi.POINTER_TYPE_TOUCH,
                                button = 0,
                                buttons = 0,
                                pressure = 0f,
                            )
                        }
                    }
                }
            }
            // Close keys (`Escape` / `Back` / Gamepad `ButtonB`) reach the runtime as plain keys via
            // the single-source `NvSceneFacts.isCloseRequestKey` table.
            .onPreviewKeyEvent { ev ->
                if (ev.key == Key.Tab && ev.type == KeyEventType.KeyDown
                    && !ev.isCtrlPressed && !ev.isAltPressed && !ev.isMetaPressed
                ) {
                    return@onPreviewKeyEvent controller.traverseFocus(reverse = ev.isShiftPressed)
                }
                if (ev.type != KeyEventType.KeyDown && ev.type != KeyEventType.KeyUp) {
                    return@onPreviewKeyEvent false
                }
                val code = ev.nativeKeyEvent.keyCode
                if (!NvSceneFacts.isCloseRequestKey(AndroidKeys.key(code, 0))) {
                    return@onPreviewKeyEvent false
                }
                val down = ev.type == KeyEventType.KeyDown
                controller.forwardCloseKey(code, down, repeat = down && ev.nativeKeyEvent.repeatCount > 0)
            }
            .nvLayer(root)
            .nvBox(root, densityValue),
    ) {
        // Everything beneath the topmost modal is inert: no focus entry, no semantics; its scrim
        // takes every press. The modal itself traps focus.
        val inert = Modifier.fillMaxSize()
            .focusProperties { onEnter = { cancelFocusChange() } }
            .focusGroup()
            .clearAndSetSemantics {}
        Box(if (hasModal) inert else Modifier.fillMaxSize()) {
            for (id in scene.rootChildren) NvNodeContent(scene, id, controller, root.visible)
        }
        if (scene.overlays.isNotEmpty()) {
            val modalIndex = scene.overlays.indexOfFirst { it.id == scene.topmostModal }
            Box(Modifier.fillMaxSize()) {
                scene.overlays.forEachIndexed { i, ov ->
                    if (ov.hasBackdropScrim || ov.isModal) {
                        val scrimColor = if (ov.hasBackdropScrim) Color(Rgba.toArgb(ov.backdropColor)) else Color.Transparent
                        Box(Modifier.fillMaxSize().background(scrimColor).then(if (ov.isModal) BlockPointer else Modifier))
                    }
                    val layer = when {
                        i < modalIndex -> inert
                        i == modalIndex -> Modifier.fillMaxSize()
                            .focusProperties { onExit = { cancelFocusChange() } }
                            .focusGroup()
                        else -> Modifier.fillMaxSize()
                    }
                    Box(layer) {
                        NvNodeContent(scene, ov.id, controller, root.visible, overlayBounds = ov)
                    }
                }
            }
        }
    }
}

/** A modal scrim: swallows every pointer event so nothing beneath it scrolls or presses. */
private val BlockPointer = Modifier.pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) awaitPointerEvent().changes.forEach { it.consume() }
    }
}

/** Observes which nodes (re)compose; tests only (`null` in apps). */
internal val LocalNodeCompositions = staticCompositionLocalOf<((Int) -> Unit)?> { null }

/**
 * One node, keyed by `(scene epoch, node id)`: a new epoch reuses ids for unrelated nodes, so no
 * remembered state (scroll position, field text, focus) survives into it. Reads only its own
 * slot, so a frame that rebuilt other nodes skips it. [parentVisible]: every ancestor is visible.
 */
@Composable
private fun NvNodeContent(
    scene: NvSceneState,
    id: Int,
    controller: NvSurfaceController,
    parentVisible: Boolean,
    overlayBounds: NvOverlay? = null,
) {
    val slot = scene.slot(id) ?: return
    key(scene.sceneEpoch, id) {
        val node = slot.value
        LocalNodeCompositions.current?.invoke(id)
        val density = LocalDensity.current
        // `visibility: hidden` (here or on any ancestor) keeps the box but takes no input: no
        // click, no focus, no typing, no scrolling, no semantics.
        val visible = parentVisible && node.box.visible
        val x = overlayBounds?.x ?: node.x
        val y = overlayBounds?.y ?: node.y
        val w = overlayBounds?.width ?: node.width
        val h = overlayBounds?.height ?: node.height
        var base = Modifier
            .offset(x.dp, y.dp)
            .size(w.dp, h.dp)
        if (node.box.zIndex != 0) base = base.zIndex(node.box.zIndex.toFloat())
        val comp = if (node.componentSlot >= 0) controller.components.componentAtSlot(node.componentSlot) else null
        val snapshot = node.component
        if (comp is NvComposePaintComponent && snapshot != null) {
            val painter = remember(comp) { comp.createPainter() }
            val mod = base
                .nvLayer(node.box)
                .nvPaintBox(node.box, density.density, comp.paintLayer) { painter.draw(this, snapshot) }
                .nvSemantics(node, visible)
                .then(if (visible && !node.pointerEventsNone && node.pressable) Modifier.clickable { controller.clickFromNative(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            Box(mod) { for (child in node.children) NvNodeContent(scene, child, controller, visible) }
        } else if (comp is NvComposeNativeViewComponent && snapshot != null) {
            val ownChrome = comp.ownsBoxAndClick
            base = base
                .nvLayer(node.box)
                .then(if (ownChrome) Modifier.nvOutline(node.box) else Modifier.nvBox(node.box, density.density))
                .nvSemantics(node, visible)
                .then(if (!ownChrome && visible && !node.pointerEventsNone && node.pressable) Modifier.clickable { controller.clickFromNative(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            comp.Content(node, snapshot, base, controller, visible) {
                for (child in node.children) NvNodeContent(scene, child, controller, visible)
            }
        } else {
            base = base
                .nvLayer(node.box)
                .nvBox(node.box, density.density)
                .nvSemantics(node, visible)
                .then(if (visible && !node.pointerEventsNone && node.pressable) Modifier.clickable { controller.clickFromNative(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            when (node.kind) {
                NvNodeKind.TEXT -> NvLeafText(node, base, visible, density, controller.fontScale)
                NvNodeKind.SCROLL -> NvScrollContainer(scene, node, base, controller, visible)
                else -> Box(base) {
                    NvOwnText(node, visible, density, controller.fontScale)
                    for (child in node.children) NvNodeContent(scene, child, controller, visible)
                }
            }
        }
    }
}

@Composable
private fun NvScrollContainer(scene: NvSceneState, node: NvNode, base: Modifier, controller: NvSurfaceController, visible: Boolean) {
    val across = rememberScrollState()
    val down = rememberScrollState()
    val contentW = node.scrollContentWidth
    val contentH = node.scrollContentHeight
    val densityObj = LocalDensity.current
    val density = densityObj.density
    // The collector outlives recompositions: it must read the latest content size, not the first.
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    // The position (dp, both axes) the runtime is known to be at: user deltas are measured
    // against it, so a missed emission never lets the runtime drift from the native position.
    val reported = remember { FloatArray(2) }
    LaunchedEffect(node.id, node.scrollAxes, density) {
        trackScroll(across, down, node, controller, density, reported) { content }
    }
    // Runtime scroll-to & anchor compensation: explicit seeks / idle use `scrollTo`; active
    // drag/fling applies Rust deltas via `dispatchRawDelta` without cancelling momentum or echoing.
    val target = node.scrollOffset
    val lastSeq = remember(node.id) { intArrayOf(node.requestedScrollSeq) }
    LaunchedEffect(node.id, node.scrollAxes, target, node.requestedScrollSeq, density, across.maxValue, down.maxValue) {
        val seek = node.requestedScrollSeq != 0 && node.requestedScrollSeq != lastSeq[0]
        lastSeq[0] = node.requestedScrollSeq
        suspend fun sync(s: ScrollState, i: Int, dest: Float) {
            if (seek || !s.isScrollInProgress) {
                reported[i] = dest; val px = (dest * density).roundToInt(); if (s.value != px) s.scrollTo(px)
            } else if (kotlin.math.abs(dest - reported[i]) > 0.5f) {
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
    if (node.scrollsVertically) scroller = scroller.verticalScroll(down, enabled = visible && !node.pointerEventsNone, overscrollEffect = vOverscroll)
    if (node.scrollsHorizontally) scroller = scroller.horizontalScroll(across, enabled = visible && !node.pointerEventsNone, overscrollEffect = hOverscroll)
    // `ScrollAxes.NONE` (`overflow: hidden`): no user scrolling, but it clips its content and the
    // runtime still scrolls it programmatically (a web scroll-to), so the content shifts by it.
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

/**
 * Reports user scrolls of [node] with both axes read together (a `BOTH` container never sends
 * a stale `0` for the other axis), as deltas from [reported]. The emission right after a
 * gesture / fling ends still counts; any other change (runtime scroll-to, a clamp from a content
 * resize, which the runtime applies on its own) is adopted without an event.
 */
private suspend fun trackScroll(
    across: ScrollState,
    down: ScrollState,
    node: NvNode,
    controller: NvSurfaceController,
    density: Float,
    reported: FloatArray,
    content: () -> FloatArray,
) {
    if (!node.scrollsHorizontally && !node.scrollsVertically) return
    var wasScrolling = false
    snapshotFlow { Triple(across.value, down.value, across.isScrollInProgress || down.isScrollInProgress) }
        .collect { (ax, ay, scrolling) ->
            val x = if (node.scrollsHorizontally) ax / density else reported[0]
            val y = if (node.scrollsVertically) ay / density else reported[1]
            val user = scrolling || wasScrolling
            wasScrolling = scrolling
            val dx = x - reported[0]
            val dy = y - reported[1]
            reported[0] = x
            reported[1] = y
            if (!user || (dx == 0f && dy == 0f)) return@collect
            val (w, h) = content()
            controller.scrolled(node.id, dx, dy, x, y, w, h)
        }
}

internal fun argb(rgba: Int): Color = Color(Rgba.toArgb(rgba))

/** Opacity / `visibility: hidden` as one layer, only when the box needs it. */
private fun Modifier.nvLayer(box: NvBox): Modifier {
    val alpha = if (box.visible) box.opacity else 0f
    return if (alpha >= 1f) this else graphicsLayer { this.alpha = alpha }
}

/** Layout-neutral CSS outline drawn above content and outside any corner clip. */
private fun Modifier.nvOutline(box: NvBox): Modifier {
    if (box.outlineWidth <= 0f || (box.outlineColor ushr 24) == 0) return this
    val shape = SceneSemantics.OutlineShape()
    return drawWithContent {
        drawContent()
        if (SceneSemantics.computeOutline(
                0f, 0f, size.width, size.height,
                box.radius.dp.toPx(), box.outlineWidth.dp.toPx(), box.outlineOffset.dp.toPx(),
                shape,
            )
        ) {
            if (box.continuousCorners && shape.radius > 0f) {
                val p = androidx.compose.ui.graphics.Path()
                nvBuildContinuousPath(p, shape.x, shape.y, shape.width, shape.height, shape.radius)
                drawPath(path = p, color = argb(box.outlineColor), style = Stroke(width = shape.strokeWidth))
            } else {
                drawRoundRect(
                    color = argb(box.outlineColor),
                    topLeft = Offset(shape.x, shape.y),
                    size = Size(shape.width, shape.height),
                    cornerRadius = CornerRadius(shape.radius, shape.radius),
                    style = Stroke(width = shape.strokeWidth),
                )
            }
        }
    }
}

/** Background, border, outline, overflow/corner clip, and `clip-path`; plain unstyled box adds nothing. */
private fun Modifier.nvBox(box: NvBox, density: Float): Modifier {
    val fill = (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    val hasOutline = box.outlineWidth > 0f && (box.outlineColor ushr 24) != 0
    val hasClip = box.clipPath?.isActive() == true
    if (!fill && !stroke && !hasOutline && box.radius <= 0f && !box.clipsOverflow && !hasClip) return this
    val shape: Shape = nvCornerShapePx(box.radius, box.continuousCorners, density)
    var m = this
    if (hasClip) m = m.clip(nvClipPathShape(box.clipPath!!, density))
    if (hasOutline) m = m.nvOutline(box)
    if (fill) m = m.background(argb(box.background), shape)
    if (stroke) m = m.border(box.borderWidth.dp, argb(box.borderColor), shape)
    if (box.radius > 0f) m = m.clip(shape) else if (box.clipsOverflow) m = m.clipToBounds()
    return m
}

/** Splits fill vs border around [draw] so `BEFORE_BORDERS` paints behind borders and `FOREGROUND` paints above children. */
private fun Modifier.nvPaintBox(
    box: NvBox,
    density: Float,
    layer: NvComposePaintLayer,
    draw: androidx.compose.ui.graphics.drawscope.DrawScope.() -> Unit,
): Modifier {
    val fill = (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    val shape: Shape = nvCornerShapePx(box.radius, box.continuousCorners, density)
    var m = if (box.clipPath?.isActive() == true) this.clip(nvClipPathShape(box.clipPath, density)) else this
    m = m.nvOutline(box)
    if (box.radius > 0f) m = m.clip(shape) else if (box.clipsOverflow) m = m.clipToBounds()
    if (fill) m = m.background(argb(box.background), shape)
    m = if (layer == NvComposePaintLayer.BEFORE_BORDERS) {
        m.drawBehind { draw() }
    } else {
        m.drawWithContent { drawContent(); draw() }
    }
    return if (stroke) m.border(box.borderWidth.dp, argb(box.borderColor), shape) else m
}

private fun Modifier.nvSemantics(node: NvNode, visible: Boolean): Modifier {
    val s = node.semantics
    if (s.hidden || !visible) return clearAndSetSemantics {}
    if (s.label.isEmpty() && s.testId.isEmpty() && !s.disabled && s.role == null &&
        s.current == null && s.selected == null && s.valueText.isEmpty()
    ) return this
    return semantics {
        if (s.label.isNotEmpty()) contentDescription = s.label
        if (s.testId.isNotEmpty()) testTag = s.testId
        if (s.disabled) disabled()
        if (s.selected != null || s.current != null) {
            selected = s.selected == NvTables.Values.AriaTriState.TRUE || s.current != null
        }
        val sd = SceneSemantics.stateDescription(s.valueText, s.current ?: -1)
        if (sd.isNotEmpty()) stateDescription = sd
        when (s.role) {
            NvTables.Values.AriaRole.BUTTON, NvTables.Values.AriaRole.LINK -> role = Role.Button
            NvTables.Values.AriaRole.CHECKBOX -> role = Role.Checkbox
            NvTables.Values.AriaRole.SWITCH -> role = Role.Switch
            NvTables.Values.AriaRole.RADIO -> role = Role.RadioButton
            NvTables.Values.AriaRole.IMAGE -> role = Role.Image
            NvTables.Values.AriaRole.TAB -> role = Role.Tab
            NvTables.Values.AriaRole.HEADING -> heading()
        }
    }
}

/**
 * The DOWN of a primary press in this event (W3C `isPrimary` with button 0, the Rust / Web light
 * dismiss rule), else `null`: the first pointer of a gesture (no other pointer is already down)
 * with no secondary, tertiary or stylus-barrel button, and a mouse only with its primary button.
 */
internal fun PointerEvent.primaryPressDown(): PointerInputChange? {
    if (type != PointerEventType.Press) return null
    val p = changes.singleOrNull { it.changedToDown() } ?: return null
    if (changes.any { it.id != p.id && it.pressed }) return null
    if (buttons.isSecondaryPressed || buttons.isTertiaryPressed) return null
    return p.takeIf { it.type != PointerType.Mouse || buttons.isPrimaryPressed }
}

private fun findHostActivity(context: Context): Activity? {
    var cur: Context? = context
    while (cur is ContextWrapper) {
        if (cur is Activity) return cur
        cur = cur.baseContext
    }
    return null
}
