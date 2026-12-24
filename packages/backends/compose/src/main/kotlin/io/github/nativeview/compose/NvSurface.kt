package io.github.nativeview.compose

import android.view.KeyEvent
import io.github.nativeview.android.NvReducedMotionObserver
import io.github.nativeview.android.NvScrubHaptics
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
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
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.graphicsLayer
import io.github.nativeview.android.NvFilterEffects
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
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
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
    val hostView = LocalView.current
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
    var reducedMotion by remember { mutableStateOf(false) }
    DisposableEffect(controller, context) {
        val observer = NvReducedMotionObserver(context, null) { reduced ->
            reducedMotion = reduced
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
    NvSystemBarAppearance(scene.colorScheme)
    val root = scene.rootBox
    val hasModal = scene.topmostModal != 0
    val zoomScrubState = remember { NvZoomScrubState() }
    NvPredictiveBackZoomHandler(controller, scene, context, zoomScrubState)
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
                                    // Compose reports a cancelled stream (`ACTION_CANCEL`, an intercepting
                                    // parent) as a synthetic release whose down change is already consumed.
                                    change.previousPressed && !change.pressed ->
                                        if (change.isConsumed) NvAbi.INTERACTION_EVENT_POINTER_CANCEL
                                        else NvAbi.INTERACTION_EVENT_POINTER_UP
                                    ev.type == PointerEventType.Press && changed != 0 -> NvAbi.INTERACTION_EVENT_POINTER_DOWN
                                    ev.type == PointerEventType.Release && changed != 0 -> NvAbi.INTERACTION_EVENT_POINTER_UP
                                    else -> NvAbi.INTERACTION_EVENT_POINTER_MOVE
                                }
                                val ptype = when (change.type) {
                                    PointerType.Mouse -> NvAbi.POINTER_TYPE_MOUSE
                                    PointerType.Stylus, PointerType.Eraser -> NvAbi.POINTER_TYPE_PEN
                                    else -> NvAbi.POINTER_TYPE_TOUCH
                                }
                                // A touch contact cannot hover: a lifted finger still listed in the event
                                // (Compose's synthetic cancel repeats every change of the last event) is
                                // no sample.
                                if (ptype == NvAbi.POINTER_TYPE_TOUCH && !change.pressed && !change.previousPressed) continue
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
                                NvScrubHaptics.perform(hostView, outcome)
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
            NvSharedTransitionHost(scene, zoomScrubState, reducedMotion) {
                Box(Modifier.fillMaxSize()) {
                    for (id in scene.rootChildren) NvNodeContent(scene, id, controller, root.visible, parentDisabled = scene.rootDisabled)
                }
            }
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
                        NvNodeContent(scene, ov.id, controller, root.visible, overlayBounds = ov, parentDisabled = scene.rootDisabled)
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
internal fun NvNodeContent(
    scene: NvSceneState,
    id: Int,
    controller: NvSurfaceController,
    parentVisible: Boolean,
    overlayBounds: NvOverlay? = null,
    parentDisabled: Boolean = false,
    parentA11yHidden: Boolean = false,
    forceRootOpaque: Boolean = false,
) {
    val slot = scene.slot(id) ?: return
    key(scene.sceneEpoch, id) {
        val rawNode = slot.value
        val node = if (forceRootOpaque) {
            rawNode.copy(
                box = rawNode.box.copy(opacity = 1f),
                pointerEventsNone = parentDisabled,
            )
        } else {
            rawNode
        }
        LocalNodeCompositions.current?.invoke(id)
        val density = LocalDensity.current
        // `visibility: hidden` (here or on any ancestor) keeps the box but takes no input: no
        // click, no focus, no typing, no scrolling, no semantics.
        val visible = parentVisible && node.box.visible
        val disabled = parentDisabled || node.ownDisabled
        val a11yHidden = parentA11yHidden || node.semantics.hidden
        val x = overlayBounds?.x ?: node.x
        val y = overlayBounds?.y ?: node.y
        val w = overlayBounds?.width ?: node.width
        val h = overlayBounds?.height ?: node.height
        var base = Modifier
            .offset(x.dp, y.dp)
            .nvExactSize(w, h)
            .nvTransform(node.transform, density.density)
            .nvSharedTransition(node, scene)
        if (node.box.zIndex != 0) base = base.zIndex(node.box.zIndex.toFloat())
        val comp = if (node.componentSlot >= 0) controller.components.componentAtSlot(node.componentSlot) else null
        val snapshot = node.component
        val onPress: () -> Unit = { controller.clickFromNative(id, node.width / 2f, node.height / 2f) }
        if (comp is NvComposePaintComponent && snapshot != null) {
            val painter = remember(comp) { comp.createPainter() }
            val mod = base
                .nvLayer(node.box)
                .nvPaintBox(node.box, density.density, comp.paintLayer) { painter.draw(this, snapshot) }
                .nvSemantics(node, visible, disabled, a11yHidden, onPress)
                .nvClickable(node, visible, density.density, onPress)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            Box(mod) { for (child in node.children) NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = a11yHidden) }
        } else if (comp is NvComposeNativeViewComponent && snapshot != null) {
            val ownChrome = comp.ownsBoxAndClick
            base = base
                .nvLayer(node.box)
                .then(if (ownChrome) Modifier.nvOutline(node.box, density.density) else Modifier.nvBox(node.box, density.density))
                .nvSemantics(node, visible, disabled, a11yHidden, onPress)
                .then(if (!ownChrome) Modifier.nvClickable(node, visible, density.density, onPress) else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            comp.Content(node, snapshot, base, controller, visible) {
                for (child in node.children) NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = a11yHidden)
            }
        } else {
            base = base
                .nvLayer(node.box)
                .nvBox(node.box, density.density)
                .nvSemantics(node, visible, disabled, a11yHidden, onPress)
                .nvClickable(node, visible, density.density, onPress)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            when (node.kind) {
                NvNodeKind.TEXT -> NvLeafText(node, base, visible, density, controller.fontScale)
                NvNodeKind.SCROLL -> NvScrollContainer(scene, node, base, controller, visible, disabled)
                else -> Box(base) {
                    NvOwnText(node, visible, density, controller.fontScale)
                    for (child in node.children) NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = a11yHidden)
                }
            }
        }
    }
}

internal fun argb(rgba: Int): Color = Color(Rgba.toArgb(rgba))

/** Opacity / `visibility: hidden`, `mix-blend-mode`, `mask-image`, and `filter` in CSS effect order:
 *  `mix-blend-mode` (outermost) -> `opacity` -> `mask-image` -> `filter` (innermost). */
private fun Modifier.nvLayer(box: NvBox): Modifier {
    val alpha = if (box.visible) box.opacity else 0f
    val filter = box.filter?.takeIf { it.stageCount != 0 && android.os.Build.VERSION.SDK_INT >= 31 }
    var m = this
    if (box.mixBlendMode != NvTables.Values.BlendMode.NORMAL) m = m.nvMixBlendMode(box.mixBlendMode)
    if (box.maskImage != null) {
        if (alpha < 1f) m = m.graphicsLayer { this.alpha = alpha }
        m = m.nvMaskImage(box.maskImage)
        if (filter != null) {
            m = m.graphicsLayer { renderEffect = NvFilterEffects.renderEffect(filter, density)?.asComposeRenderEffect() }
        }
    } else if (alpha < 1f || filter != null) {
        m = m.graphicsLayer {
            this.alpha = alpha
            if (filter != null) renderEffect = NvFilterEffects.renderEffect(filter, density)?.asComposeRenderEffect()
        }
    }
    return m
}

/** Layout-neutral decoupled focus ring + styled CSS outline drawn above content and outside any corner clip. */
private fun Modifier.nvOutline(box: NvBox, rb: io.github.nativeview.host.BoxBorders.Resolved, density: Float = 1f): Modifier {
    val hasOutline = box.outlineWidth > 0f && box.outlineStyle != NvTables.Values.BorderStyle.NONE && (box.outlineColor ushr 24) != 0
    if (!hasOutline && !rb.hasVisibleRing()) return this
    val shape = SceneSemantics.OutlineShape()
    val shapeSlots = if (box.borderShape != null) NvShapeOutlineSlots() else null
    val cache = NvBorderDrawCache()
    return drawWithContent {
        drawContent()
        nvDrawRingAndStyledOutline(box, rb, density, shape, shapeSlots, cache)
    }
}

private fun Modifier.nvOutline(box: NvBox, density: Float = 1f): Modifier {
    val rb = io.github.nativeview.host.BoxBorders.Resolved()
    nvResolveBoxBorders(box, rb)
    return nvOutline(box, rb, density)
}

/** Background, border, outline, overflow/corner clip, `border_shape`, and `clip-path`; plain unstyled box adds nothing. */
private fun Modifier.nvBox(box: NvBox, density: Float): Modifier {
    val hasClip = box.clipPath != null
    if (box.borderShape != null) {
        var m = this
        if (hasClip) m = m.clip(nvClipPathShape(box.clipPath!!, density))
        return m.nvBorderShapeBox(box, density)
    }
    val rb = io.github.nativeview.host.BoxBorders.Resolved()
    nvResolveBoxBorders(box, rb)
    val fillColor = nvResolveBoxFill(box)
    val fillBrush = if (fillColor == null) nvResolveBoxGradientBrush(box) else null
    val hasBorder = rb.hasVisibleBorder()
    val simpleUniformSolid = hasBorder && rb.isUniformBorder() && rb.styles[0] == NvTables.Values.BorderStyle.SOLID
    val hasOutline = box.outlineWidth > 0f && box.outlineStyle != NvTables.Values.BorderStyle.NONE && (box.outlineColor ushr 24) != 0
    val hasRing = rb.hasVisibleRing()
    if (fillColor == null && fillBrush == null && !hasBorder && !hasOutline && !hasRing && box.radius <= 0f && !box.clipsOverflow && !hasClip) return this
    val shape: Shape = nvCornerShapePx(box.radius, box.continuousCorners, density)
    var m = this
    if (hasClip) m = m.clip(nvClipPathShape(box.clipPath!!, density))
    if (hasOutline || hasRing) m = m.nvOutline(box, rb, density)
    if (fillColor != null) m = m.background(fillColor, shape)
    else if (fillBrush != null) m = m.background(fillBrush, shape)
    if (simpleUniformSolid) m = m.border(rb.widths[0].dp, argb(rb.colors[0]), shape)
    else if (hasBorder) m = m.nvCustomBorders(box, rb, density)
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
    if (box.borderShape != null) {
        var m = if (box.clipPath != null) this.clip(nvClipPathShape(box.clipPath, density)) else this
        return m.nvBorderShapeBox(box, density, layer, draw)
    }
    val rb = io.github.nativeview.host.BoxBorders.Resolved()
    nvResolveBoxBorders(box, rb)
    val fillColor = nvResolveBoxFill(box)
    val fillBrush = if (fillColor == null) nvResolveBoxGradientBrush(box) else null
    val hasBorder = rb.hasVisibleBorder()
    val simpleUniformSolid = hasBorder && rb.isUniformBorder() && rb.styles[0] == NvTables.Values.BorderStyle.SOLID
    val shape: Shape = nvCornerShapePx(box.radius, box.continuousCorners, density)
    var m = if (box.clipPath != null) this.clip(nvClipPathShape(box.clipPath, density)) else this
    m = m.nvOutline(box, rb, density)
    if (box.radius > 0f) m = m.clip(shape) else if (box.clipsOverflow) m = m.clipToBounds()
    if (fillColor != null) m = m.background(fillColor, shape)
    else if (fillBrush != null) m = m.background(fillBrush, shape)
    m = if (layer == NvComposePaintLayer.BEFORE_BORDERS) {
        m.drawBehind { draw() }
    } else {
        m.drawWithContent { drawContent(); draw() }
    }
    return if (simpleUniformSolid) m.border(rb.widths[0].dp, argb(rb.colors[0]), shape)
    else if (hasBorder) m.nvCustomBorders(box, rb, density) else m
}

/** Compose semantics key marking an `aria-required="true"` field. */
val NvRequiredSemanticsKey: SemanticsPropertyKey<Boolean> = SemanticsPropertyKey("Required")

private fun Modifier.nvSemantics(
    node: NvNode,
    visible: Boolean,
    disabled: Boolean,
    a11yHidden: Boolean,
    onPress: () -> Unit,
): Modifier {
    val s = node.semantics
    if (a11yHidden || !visible) return clearAndSetSemantics {}
    val hasLive = s.live == NvTables.Values.AriaLive.POLITE || s.live == NvTables.Values.AriaLive.ASSERTIVE
    val min = s.valueMin
    val max = s.valueMax
    val now = s.valueNow
    val hasRange = min != null && max != null && now != null && max >= min
    if (s.label.isEmpty() && s.testId.isEmpty() && !disabled && s.role == null &&
        s.current == null && s.selected == null && s.valueText.isEmpty() &&
        !hasLive && s.expanded == null && s.checked == null && !hasRange && !s.required
    ) return this
    return semantics {
        if (s.label.isNotEmpty()) contentDescription = s.label
        if (s.testId.isNotEmpty()) testTag = s.testId
        if (disabled) disabled()
        if (s.selected != null || s.current != null) {
            selected = s.selected == NvTables.Values.AriaTriState.TRUE || s.current != null
        }
        if (s.live == NvTables.Values.AriaLive.POLITE) liveRegion = LiveRegionMode.Polite
        else if (s.live == NvTables.Values.AriaLive.ASSERTIVE) liveRegion = LiveRegionMode.Assertive
        when (s.checked) {
            NvTables.Values.AriaTriState.TRUE -> toggleableState = ToggleableState.On
            NvTables.Values.AriaTriState.FALSE -> toggleableState = ToggleableState.Off
            NvTables.Values.AriaTriState.MIXED -> toggleableState = ToggleableState.Indeterminate
        }
        if (hasRange) {
            progressBarRangeInfo = ProgressBarRangeInfo(now!!.coerceIn(min!!, max!!), min..max)
        }
        if (s.required) this[NvRequiredSemanticsKey] = true
        val sd = SceneSemantics.stateDescription(s.valueText, s.current ?: -1, s.expanded ?: -1, s.required)
        if (sd.isNotEmpty()) stateDescription = sd
        if (!disabled && node.pressable) {
            if (s.expanded == NvTables.Values.AriaTriState.FALSE) {
                expand { onPress(); true }
            } else if (s.expanded == NvTables.Values.AriaTriState.TRUE || s.expanded == NvTables.Values.AriaTriState.MIXED) {
                collapse { onPress(); true }
            }
        }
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
