package io.github.nativeview.compose

import io.github.nativeview.android.NvControlViews
import io.github.nativeview.host.SceneListSemantics
import io.github.nativeview.android.NvReducedMotionObserver
import io.github.nativeview.android.NvScrubHaptics
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.graphics.Color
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
import androidx.compose.ui.input.pointer.changedToDownIgnoreConsumed
import androidx.compose.ui.input.pointer.isPrimaryPressed
import androidx.compose.ui.input.pointer.isSecondaryPressed
import androidx.compose.ui.input.pointer.isTertiaryPressed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.CollectionInfo
import androidx.compose.ui.semantics.CollectionItemInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyKey
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.collectionInfo
import androidx.compose.ui.semantics.collectionItemInfo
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
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import androidx.compose.ui.zIndex
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.host.generated.NvTables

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
    val reducedMotion = rememberNvReducedMotion(controller)
    LaunchedEffect(controller, sizePx, densityValue) {
        if (sizePx.width > 0 && sizePx.height > 0 && densityValue > 0f) {
            controller.setViewport(sizePx.width / densityValue, sizePx.height / densityValue, densityValue)
        }
    }
    // Updated inside `onGloballyPositioned` and read strictly inside `snapshotFlow` -> 0 recompositions.
    val surfaceInWindowPx = remember { mutableStateOf(IntRect.Zero) }
    val shadowMaskCache = controller.shadowMaskCache
    DisposableEffect(shadowMaskCache, densityValue) {
        onDispose { shadowMaskCache.clear() }
    }
    NvWindowInsetsObserver(controller, surfaceInWindowPx)
    val scene = controller.scene
    NvSystemBarAppearance(scene.colorScheme)
    val root = scene.rootBox
    val hasModal = scene.topmostModal != 0
    val zoomScrubState = remember { NvZoomScrubState() }
    val rawPointerTrace = remember { NvRawPointerTrace() }
    NvPredictiveBackZoomHandler(controller, scene, context, zoomScrubState)
    LaunchedEffect(scene.topmostModal) {
        // A field that the engine gave the focus to can have it by now.
        val isInField = controller.focusedNodeId != 0 && controller.activeTextInputNodeId == controller.focusedNodeId
        if (scene.topmostModal != 0 && !isInField) controller.focusHolder.take()
    }
    CompositionLocalProvider(LocalNvShadowMaskCache provides shadowMaskCache) {
    Box(
        modifier
            .onSizeChanged {
                sizePx = it
                if (it.width > 0 && it.height > 0 && densityValue > 0f) {
                    controller.setViewport(it.width / densityValue, it.height / densityValue, densityValue)
                }
            }
            .onGloballyPositioned { coords ->
                surfaceInWindowPx.value = IntRect(coords.positionInWindow().round(), coords.size)
            }
            // Forward raw pointer samples (or top-layer press fallback for fake-host tests) before
            // child composables see them; consume when core returns MODAL_BARRIER | CLAIMED | CONSUMED.
            .pointerInput(controller, densityValue) {
                awaitPointerEventScope {
                    var prevButtons = 0
                    try {
                        while (true) {
                            val ev = awaitPointerEvent(PointerEventPass.Initial)
                            rawPointerTrace.beginEvent()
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
                                val consumedByRaw = (outcome and consumeMask) != 0
                                rawPointerTrace.record(change.id.value, kind, consumedByRaw)
                                if (consumedByRaw) {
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
                        rawPointerTrace.markCancelled()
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
            .nvMatrixHitRouter(scene, controller, densityValue, rawPointerTrace)
            // Close keys (`Escape` / `Back` / Gamepad `ButtonB`) reach the runtime as plain keys via
            // the single-source `NvSceneFacts.isCloseRequestKey` table.
            .onPreviewKeyEvent { ev ->
                if (ev.type != KeyEventType.KeyDown && ev.type != KeyEventType.KeyUp) {
                    return@onPreviewKeyEvent false
                }
                if (controller.activeTextInputComposing) return@onPreviewKeyEvent false
                val nativeEv = ev.nativeKeyEvent
                val code = nativeEv.keyCode
                val down = ev.type == KeyEventType.KeyDown
                if (ev.key == Key.Tab && !ev.isCtrlPressed && !ev.isAltPressed && !ev.isMetaPressed) {
                    val mods = (if (ev.isShiftPressed) NvAbi.EVENT_FLAG_MOD_SHIFT else 0) or
                        (if (nativeEv.repeatCount > 0) NvAbi.EVENT_FLAG_MOD_REPEAT else 0)
                    if (controller.dispatchKeyPreventDefault(0, down, "Tab", "Tab", mods, code, false)) {
                        return@onPreviewKeyEvent true
                    }
                    return@onPreviewKeyEvent down && controller.traverseFocus(reverse = ev.isShiftPressed)
                }
                if (down && NvControlViews.isPasteKey(code, ev.isCtrlPressed, ev.isAltPressed, ev.isMetaPressed)) {
                    val mods = (if (ev.isMetaPressed) NvAbi.EVENT_FLAG_MOD_META else 0) or
                        (if (ev.isCtrlPressed) NvAbi.EVENT_FLAG_MOD_CTRL else 0) or
                        (if (ev.isAltPressed) NvAbi.EVENT_FLAG_MOD_ALT else 0) or
                        (if (ev.isShiftPressed) NvAbi.EVENT_FLAG_MOD_SHIFT else 0)
                    if (controller.dispatchKeyPreventDefault(
                            0, true, AndroidKeys.key(code, nativeEv.unicodeChar), AndroidKeys.code(code), mods, code, false,
                        )
                    ) {
                        return@onPreviewKeyEvent true
                    }
                    val clip = arrayOfNulls<String>(2)
                    NvControlViews.readClipboardPaste(context, clip)
                    if (controller.dispatchPastePreventDefault(0, clip[0], clip[1], mods)) {
                        return@onPreviewKeyEvent true
                    }
                }
                if (!NvSceneFacts.isCloseRequestKey(AndroidKeys.key(code, 0))) {
                    return@onPreviewKeyEvent false
                }
                controller.forwardCloseKey(code, down, repeat = down && nativeEv.repeatCount > 0)
            }
            .nvFocusHolder(controller.focusHolder)
            .nvLayer(root)
            .nvBox(root, densityValue),
    ) {
        // Everything beneath the topmost modal is inert: no focus entry, no semantics; its scrim
        // takes every press. The modal itself traps focus.
        val inert = Modifier.fillMaxSize()
            .focusProperties { onEnter = { cancelFocusChange() } }
            .focusGroup()
            .clearAndSetSemantics {}
        val hasOverlayBackdrop = NvBackdropFilter.anyInOverlays(scene)
        val hasRootBackdrop = hasOverlayBackdrop || NvBackdropFilter.anyInSubtree(scene, scene.rootChildren)
        val rootBackdropLayer = if (hasRootBackdrop) androidx.compose.ui.graphics.rememberGraphicsLayer() else null
        val rootBackdropOrigin = remember { mutableStateOf(androidx.compose.ui.geometry.Offset.Zero) }
        val mainLayerMod = if (rootBackdropLayer != null) {
            (if (hasModal) inert else Modifier.fillMaxSize())
                .onGloballyPositioned { rootBackdropOrigin.value = it.positionInWindow() }
                .nvBackdropSource(rootBackdropLayer)
        } else if (hasModal) {
            inert
        } else {
            Modifier.fillMaxSize()
        }
        Box(mainLayerMod) {
            NvSharedTransitionHost(scene, zoomScrubState, reducedMotion) {
                Box(Modifier.fillMaxSize()) {
                    NvBackdropAwareChildren(scene, scene.rootChildren) { id ->
                        NvNodeContent(scene, id, controller, root.visible, parentDisabled = scene.rootDisabled)
                    }
                }
            }
        }
        if (scene.overlays.isNotEmpty()) {
            val modalIndex = scene.overlays.indexOfFirst { it.id == scene.topmostModal }
            val overlayCapture = if (rootBackdropLayer != null) {
                remember(rootBackdropLayer) { NvBackdropCapture(rootBackdropLayer) { rootBackdropOrigin.value } }
            } else {
                null
            }
            NvBackdropOverlayStack(scene, overlayCapture) { i, ov ->
                if (ov.hasBackdropScrim || ov.isModal) {
                    val scrimColor = if (ov.hasBackdropScrim) Color(Rgba.toArgb(ov.backdropColor)) else Color.Transparent
                    Box(Modifier.fillMaxSize().background(scrimColor).then(if (ov.isModal) BlockPointer else Modifier))
                }
                val layer = when {
                    i < modalIndex -> inert
                    i == modalIndex -> Modifier.fillMaxSize()
                        .focusProperties { onExit = { if (!controller.focusHolder.isTaking) cancelFocusChange() } }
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
    parentInCanvasMatrix: Boolean = false,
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
        val inCanvasMatrix = parentInCanvasMatrix || (node.transform?.usesCanvasMatrix(w, h) == true)
        var base = Modifier
            .offset(x.dp, y.dp)
            .nvStickyOffset(controller.sticky, scene, id, node.box.zIndex)
            .nvExactSize(w, h)
            .nvTransform(node.transform, w, h, density.density)
            .nvSharedTransition(node, scene)
        if (node.box.zIndex != 0) base = base.zIndex(node.box.zIndex.toFloat())
        val comp = if (node.componentSlot >= 0) controller.components.componentAtSlot(node.componentSlot) else null
        val snapshot = node.component
        val onPress: () -> Unit = { controller.clickFromNative(id, node.width / 2f, node.height / 2f) }
        val isAtomicPressable = node.pressable && !hasInteractiveDescendant(scene, node)
        val childA11yHidden = a11yHidden || (isAtomicPressable && node.semantics.label.isNotEmpty())
        if (comp is NvComposePaintComponent && snapshot != null) {
            val painter = remember(comp) { comp.createPainter() }
            val reduced = LocalNvReducedMotion.current
            androidx.compose.runtime.SideEffect { painter.setReducedMotion(reduced) }
            val component = remember(painter, snapshot, reduced) { NvComponentPaint(comp.paintLayer) { painter.draw(this, snapshot) } }
            val mod = base
                .nvLayer(node.box)
                .nvBackdropFilter(node.box, density.density)
                .nvBox(node.box, density.density, component)
                .nvSemantics(node, visible, disabled, a11yHidden, onPress, atomicPressable = isAtomicPressable)
                .nvClickable(node, scene, visible, density.density, inCanvasMatrix, onPress)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            Box(mod) {
                NvBackdropAwareChildren(scene, node.children) { child ->
                    NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = childA11yHidden, parentInCanvasMatrix = inCanvasMatrix)
                }
            }
        } else if (comp is NvComposeNativeViewComponent && snapshot != null) {
            val ownChrome = comp.ownsBoxAndClick
            val nativeAtomic = !ownChrome && isAtomicPressable
            val nativeChildA11yHidden = if (!ownChrome) childA11yHidden else a11yHidden
            base = base
                .nvLayer(node.box)
                .nvBackdropFilter(node.box, density.density)
                .then(if (ownChrome) Modifier.nvOutline(node.box, density.density) else Modifier.nvBox(node.box, density.density))
                .nvSemantics(node, visible, disabled, a11yHidden, onPress, atomicPressable = nativeAtomic)
                .then(if (!ownChrome) Modifier.nvClickable(node, scene, visible, density.density, inCanvasMatrix, onPress) else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            comp.Content(node, snapshot, base, controller, visible) {
                NvBackdropAwareChildren(scene, node.children) { child ->
                    NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = nativeChildA11yHidden, parentInCanvasMatrix = inCanvasMatrix)
                }
            }
        } else {
            base = base
                .nvLayer(node.box)
                .nvBackdropFilter(node.box, density.density)
                .nvBox(node.box, density.density)
                .nvSemantics(node, visible, disabled, a11yHidden, onPress, atomicPressable = isAtomicPressable)
                .nvClickable(node, scene, visible, density.density, inCanvasMatrix, onPress)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            when (node.kind) {
                NvNodeKind.TEXT -> if (node.children.isEmpty()) {
                    NvLeafText(node, base, visible, density, controller.fontScale)
                } else {
                    Box(base) {
                        NvLeafText(node, Modifier.fillMaxSize(), visible, density, controller.fontScale)
                        NvBackdropAwareChildren(scene, node.children) { child ->
                            NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = childA11yHidden, parentInCanvasMatrix = inCanvasMatrix)
                        }
                    }
                }
                NvNodeKind.SCROLL -> NvScrollContainer(scene, node, base, controller, visible, disabled, inCanvasMatrix)
                else -> Box(base) {
                    NvOwnText(node, visible, density, controller.fontScale)
                    NvBackdropAwareChildren(scene, node.children) { child ->
                        NvNodeContent(scene, child, controller, visible, parentDisabled = disabled, parentA11yHidden = childA11yHidden, parentInCanvasMatrix = inCanvasMatrix)
                    }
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

/** Compose semantics key marking an `aria-required="true"` field. */
val NvRequiredSemanticsKey: SemanticsPropertyKey<Boolean> = SemanticsPropertyKey("Required")

/** Compose semantics key exposing `aria-keyshortcuts` (`Accessibility.KEY_SHORTCUTS`). */
val NvKeyShortcutsSemanticsKey: SemanticsPropertyKey<String> = SemanticsPropertyKey("KeyShortcuts")

private fun hasInteractiveDescendant(scene: NvSceneState, node: NvNode): Boolean {
    for (childId in node.children) {
        val child = scene[childId] ?: continue
        if (child.pressable || child.componentSlot >= 0) return true
        if (child.children.isNotEmpty() && hasInteractiveDescendant(scene, child)) return true
    }
    return false
}

private fun Modifier.nvSemantics(
    node: NvNode,
    visible: Boolean,
    disabled: Boolean,
    a11yHidden: Boolean,
    onPress: () -> Unit,
    atomicPressable: Boolean = false,
): Modifier {
    val s = node.semantics
    if (a11yHidden || !visible) return clearAndSetSemantics {}
    val hasLive = s.live == NvTables.Values.AriaLive.POLITE || s.live == NvTables.Values.AriaLive.ASSERTIVE
    val min = s.valueMin
    val max = s.valueMax
    val now = s.valueNow
    val hasRange = min != null && max != null && now != null && max >= min
    if (!atomicPressable && s.label.isEmpty() && s.testId.isEmpty() && !disabled && s.role == null &&
        s.current == null && s.selected == null && s.valueText.isEmpty() && s.keyShortcuts.isEmpty() &&
        !hasLive && s.expanded == null && s.checked == null && !hasRange && !s.required &&
        s.posInSet == 0 && s.listItemCount == 0
    ) return this
    return semantics(mergeDescendants = atomicPressable) {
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
        if (s.keyShortcuts.isNotEmpty()) this[NvKeyShortcutsSemanticsKey] = s.keyShortcuts
        val baseSd = SceneSemantics.stateDescription(s.valueText, s.current ?: -1, s.expanded ?: -1, s.required)
        val sd = when {
            s.keyShortcuts.isEmpty() -> baseSd
            baseSd.isEmpty() -> "Shortcut: ${s.keyShortcuts}"
            else -> "$baseSd, Shortcut: ${s.keyShortcuts}"
        }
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
            null -> if (atomicPressable) role = Role.Button
        }
        if (s.role == NvTables.Values.AriaRole.LIST && s.listItemCount > 0) {
            collectionInfo = CollectionInfo(rowCount = s.listItemCount, columnCount = 1)
        }
        if (s.posInSet > 0 && SceneListSemantics.isSetItemRole(s.role ?: -1)) {
            collectionItemInfo = CollectionItemInfo(rowIndex = s.posInSet - 1, rowSpan = 1, columnIndex = 0, columnSpan = 1)
        }
    }
}

/**
 * The DOWN of a primary press in this event (W3C `isPrimary` with button 0, the Rust / Web light
 * dismiss rule), else `null`: the first pointer of a gesture (no other pointer is already down)
 * with no secondary, tertiary or stylus-barrel button, and a mouse only with its primary button.
 */
internal fun PointerEvent.primaryPressDown(ignoreConsumed: Boolean = false): PointerInputChange? {
    if (type != PointerEventType.Press) return null
    val p = changes.singleOrNull {
        if (ignoreConsumed) it.changedToDownIgnoreConsumed() else it.changedToDown()
    } ?: return null
    if (changes.any { it.id != p.id && it.pressed }) return null
    if (buttons.isSecondaryPressed || buttons.isTertiaryPressed) return null
    return p.takeIf { it.type != PointerType.Mouse || buttons.isPrimaryPressed }
}

/** The same live OS motion preference for hosted and standalone Compose painters. */
@Composable
fun rememberNvReducedMotion(controller: NvSurfaceController? = null): Boolean {
    val context = androidx.compose.ui.platform.LocalContext.current
    var reduced by remember(context) { mutableStateOf(NvReducedMotionObserver.isReduced(context.contentResolver)) }
    DisposableEffect(controller, context) {
        val observer = NvReducedMotionObserver(context, null) {
            reduced = it
            controller?.setReducedMotion(it)
        }
        observer.register()
        onDispose { observer.unregister() }
    }
    return reduced
}
