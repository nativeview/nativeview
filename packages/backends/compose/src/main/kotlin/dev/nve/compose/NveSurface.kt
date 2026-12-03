package dev.nve.compose

import android.content.Context
import android.graphics.Bitmap
import android.view.KeyEvent
import androidx.activity.compose.BackHandler
import dev.nve.android.NveBitmapCache
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.Image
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
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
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
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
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
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import dev.nve.host.Rgba
import dev.nve.host.generated.NveTables
import kotlin.math.roundToInt

/**
 * Renders a runtime surface: every node of [NveSurfaceController.scene] as a positioned
 * composable (text, text field, image, canvas draw list, scroll container, box), with runtime
 * layout measured by Compose's own text stack and input sent back as runtime events.
 */
@Composable
fun NveSurface(
    controller: NveSurfaceController,
    modifier: Modifier = Modifier,
    onEvent: ((NveEmittedEvent) -> Unit)? = null,
    hostBridge: NveHostBridge? = null,
) {
    val density = LocalDensity.current
    val appContext = LocalContext.current.let { it.applicationContext ?: it }
    DisposableEffect(appContext) {
        val unregister = NveBitmapCache.shared().registerComponentCallbacks(appContext)
        onDispose { unregister.run() }
    }
    val measurer = rememberTextMeasurer()
    DisposableEffect(controller, measurer, density) {
        controller.setTextMeasurer(NveComposeTextMeasurer(measurer, density))
        onDispose { controller.setTextMeasurer(null) }
    }
    if (onEvent != null) {
        val currentOnEvent by rememberUpdatedState(onEvent)
        DisposableEffect(controller) {
            val handler: (NveEmittedEvent) -> Unit = { currentOnEvent(it) }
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
    LaunchedEffect(controller, sizePx, densityValue) {
        if (sizePx.width > 0 && sizePx.height > 0 && densityValue > 0f) {
            controller.setViewport(sizePx.width / densityValue, sizePx.height / densityValue, densityValue)
        }
    }
    // Updated inside `onGloballyPositioned` and read strictly inside `snapshotFlow` -> 0 recompositions.
    val surfaceBottomInWindowPx = remember { mutableIntStateOf(0) }
    NveWindowInsetsObserver(controller, surfaceBottomInWindowPx)
    val scene = controller.scene
    val root = scene.rootBox
    val hasModal = scene.topmostModal != 0
    // Back is consumed iff the runtime's `close_target` fact is set; it reaches the runtime as a
    // plain `GoBack` key, which closes that overlay (hosts never send `close` for it).
    BackHandler(enabled = scene.closeTarget != 0) {
        controller.forwardCloseKey(KeyEvent.KEYCODE_BACK, down = true)
        controller.forwardCloseKey(KeyEvent.KEYCODE_BACK, down = false)
    }
    val focusManager = LocalFocusManager.current
    LaunchedEffect(scene.topmostModal) {
        if (scene.topmostModal != 0) focusManager.clearFocus(force = true)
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
            // Light dismiss on pointer DOWN, observed before any child (and the modal scrim) sees it.
            .pointerInput(controller) {
                awaitPointerEventScope {
                    while (true) {
                        val ev = awaitPointerEvent(PointerEventPass.Initial)
                        val p = ev.primaryPressDown() ?: continue
                        controller.pressTopLayer(p.position.x / densityValue, p.position.y / densityValue)
                    }
                }
            }
            // `Escape` reaches the runtime as a plain key; the press is consumed iff its first DOWN
            // found an overlay owning the close request.
            .onPreviewKeyEvent { ev ->
                if (ev.key != Key.Escape || (ev.type != KeyEventType.KeyDown && ev.type != KeyEventType.KeyUp)) {
                    return@onPreviewKeyEvent false
                }
                val down = ev.type == KeyEventType.KeyDown
                controller.forwardCloseKey(KeyEvent.KEYCODE_ESCAPE, down, repeat = down && ev.nativeKeyEvent.repeatCount > 0)
            }
            .nveLayer(root)
            .nveBox(root),
    ) {
        // Everything beneath the topmost modal is inert: no focus entry, no semantics; its scrim
        // takes every press. The modal itself traps focus.
        val inert = Modifier.fillMaxSize()
            .focusProperties { onEnter = { cancelFocusChange() } }
            .focusGroup()
            .clearAndSetSemantics {}
        Box(if (hasModal) inert else Modifier.fillMaxSize()) {
            for (id in scene.rootChildren) NveNodeContent(scene, id, controller, root.visible)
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
                        NveNodeContent(scene, ov.id, controller, root.visible, overlayBounds = ov)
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
private fun NveNodeContent(
    scene: NveSceneState,
    id: Int,
    controller: NveSurfaceController,
    parentVisible: Boolean,
    overlayBounds: NveOverlay? = null,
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
        if (comp is NveComposePaintComponent && snapshot != null) {
            val painter = remember(comp) { comp.createPainter() }
            val mod = base
                .nveLayer(node.box)
                .nvePaintBox(node.box, comp.paintLayer) { painter.draw(this, snapshot) }
                .nveSemantics(node, visible)
                .then(if (visible && node.pressable) Modifier.clickable { controller.press(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            Box(mod) { for (child in node.children) NveNodeContent(scene, child, controller, visible) }
        } else if (comp is NveComposeNativeViewComponent && snapshot != null) {
            base = base
                .nveLayer(node.box)
                .nveBox(node.box)
                .nveSemantics(node, visible)
                .then(if (visible && node.pressable) Modifier.clickable { controller.press(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            comp.Content(node, snapshot, base) {
                for (child in node.children) NveNodeContent(scene, child, controller, visible)
            }
        } else {
            base = base
                .nveLayer(node.box)
                .nveBox(node.box)
                .nveSemantics(node, visible)
                .then(if (visible && node.pressable) Modifier.clickable { controller.press(id, node.width / 2f, node.height / 2f) } else Modifier)
                .then(if (visible) Modifier else Modifier.focusProperties { canFocus = false })
            when (node.kind) {
                NveNodeKind.TEXT -> {
                    val style = node.textStyle.toCompose(density)
                    val selectable = visible && (
                        node.textStyle.userSelect == NveTables.Values.UserSelect.TEXT ||
                            node.textStyle.userSelect == NveTables.Values.UserSelect.ALL
                        )
                    if (selectable) {
                        SelectionContainer(modifier = base) {
                            if (node.runs.isNotEmpty()) {
                                BasicText(node.runs.toAnnotatedString(density), Modifier.fillMaxSize(), style = style)
                            } else {
                                BasicText(node.text, Modifier.fillMaxSize(), style = style)
                            }
                        }
                    } else if (node.runs.isNotEmpty()) {
                        BasicText(node.runs.toAnnotatedString(density), base, style = style)
                    } else {
                        BasicText(node.text, base, style = style)
                    }
                }
                NveNodeKind.INPUT -> NveTextField(node, base, controller, enabled = visible && !node.semantics.disabled)
                NveNodeKind.IMAGE -> NveImageContent(node, base)
                NveNodeKind.SCROLL -> NveScrollContainer(scene, node, base, controller, visible)
                NveNodeKind.CONTAINER -> Box(base) { for (child in node.children) NveNodeContent(scene, child, controller, visible) }
            }
        }
    }
}

@Composable
private fun NveScrollContainer(scene: NveSceneState, node: NveNode, base: Modifier, controller: NveSurfaceController, visible: Boolean) {
    val across = rememberScrollState()
    val down = rememberScrollState()
    val contentW = node.scrollContentWidth
    val contentH = node.scrollContentHeight
    val density = LocalDensity.current.density
    // The collector outlives recompositions: it must read the latest content size, not the first.
    val content by rememberUpdatedState(floatArrayOf(contentW, contentH))
    // The position (dp, both axes) the runtime is known to be at: user deltas are measured
    // against it, so a missed emission never lets the runtime drift from the native position.
    val reported = remember { FloatArray(2) }
    LaunchedEffect(node.id, node.scrollAxes, density) {
        trackScroll(across, down, node, controller, density, reported) { content }
    }
    // Runtime / app scroll-to and restore: follow `scroll_offsets` unless the user is scrolling.
    val target = node.scrollOffset
    LaunchedEffect(node.id, node.scrollAxes, target, node.requestedScrollSeq, density) {
        if (node.scrollsHorizontally && !across.isScrollInProgress) {
            reported[0] = target.x
            val x = (target.x * density).roundToInt()
            if (across.value != x) across.scrollTo(x)
        }
        if (node.scrollsVertically && !down.isScrollInProgress) {
            reported[1] = target.y
            val y = (target.y * density).roundToInt()
            if (down.value != y) down.scrollTo(y)
        }
    }
    val containX = node.scrollsHorizontally && node.overscrollBehaviorX != NveTables.Values.OverscrollBehavior.AUTO
    val containY = node.scrollsVertically && node.overscrollBehaviorY != NveTables.Values.OverscrollBehavior.AUTO
    var scroller = base
    if (containX || containY) {
        val blocker = remember(containX, containY) {
            object : NestedScrollConnection {
                override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
                    Offset(if (containX) available.x else 0f, if (containY) available.y else 0f)

                override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity =
                    Velocity(if (containX) available.x else 0f, if (containY) available.y else 0f)
            }
        }
        scroller = scroller.nestedScroll(blocker)
    }
    val vOverscroll = if (node.overscrollBehaviorY == NveTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    val hOverscroll = if (node.overscrollBehaviorX == NveTables.Values.OverscrollBehavior.NONE) null else rememberOverscrollEffect()
    if (node.scrollsVertically) scroller = scroller.verticalScroll(down, enabled = visible, overscrollEffect = vOverscroll)
    if (node.scrollsHorizontally) scroller = scroller.horizontalScroll(across, enabled = visible, overscrollEffect = hOverscroll)
    // `ScrollAxes.NONE` (`overflow: hidden`): no user scrolling, but it clips its content and the
    // runtime still scrolls it programmatically (a web scroll-to), so the content shifts by it.
    val clipped = node.scrollAxes == NveTables.Values.ScrollAxes.NONE
    if (clipped) scroller = scroller.clipToBounds()
    val box = Modifier.size(contentW.dp, contentH.dp)
    Box(scroller) {
        Box(if (clipped) box.offset((-target.x).dp, (-target.y).dp) else box) {
            for (child in node.children) NveNodeContent(scene, child, controller, visible)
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
    node: NveNode,
    controller: NveSurfaceController,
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

@Composable
private fun NveImageContent(node: NveNode, base: Modifier) {
    val appContext = LocalContext.current.let { it.applicationContext ?: it }
    val density = LocalDensity.current.density
    val image = node.image
    if (image == null) {
        Box(base)
        return
    }
    val reqW = (node.width * density).roundToInt().coerceAtLeast(0)
    val reqH = (node.height * density).roundToInt().coerceAtLeast(0)
    val fit = node.imageFit
    val bytes = (image as? NveImage.Encoded)?.bytes
    val url = (image as? NveImage.Url)?.url
    val key = bytes?.let { NveBitmapCache.encodedKey(node.imageResource, it) } ?: url.orEmpty()
    val cache = NveBitmapCache.shared()
    val resolved = rememberKeyedBitmap(
        key = key,
        bucket = NveBitmapCache.requestedBucket(reqW, reqH, fit),
        sync = { cache.peekOrDecodeTiny(appContext, key, bytes, url, reqW, reqH, fit) },
        load = { cache.awaitBitmap(appContext, key, bytes, url, reqW, reqH, fit) },
    )
    if (resolved == null) {
        Box(base)
        return
    }
    Image(resolved.asImageBitmap(), contentDescription = null, modifier = base, contentScale = contentScale(node.imageFit))
}

/**
 * Bitmap for `(key, bucket)`: the synchronous cache hit / tiny decode when available, else the
 * async [load] result. A new `key` (another `src` / resource) never shows the previous image, while
 * a same-key bucket upgrade keeps drawing the last bitmap as a placeholder until the sharper one lands.
 */
@Composable
internal fun rememberKeyedBitmap(
    key: String,
    bucket: Int,
    sync: () -> Bitmap?,
    load: suspend () -> Bitmap?,
): Bitmap? {
    val initial = remember(key, bucket) { sync() }
    val latest by produceState<Pair<String, Bitmap?>?>(initialValue = null, key, bucket) {
        value = key to (initial ?: load())
    }
    return initial ?: latest?.takeIf { it.first == key }?.second
}

/**
 * Suspends until the shared cache delivers this request's bitmap, re-requesting on its `null`
 * "request again" signal (fenced by a memory trim, or deferred by a full queue). A failed decode
 * never delivers, so the image stays empty until the composable leaves or its key changes.
 */
internal suspend fun NveBitmapCache.awaitBitmap(
    context: Context,
    key: String,
    bytes: ByteArray?,
    url: String?,
    reqW: Int,
    reqH: Int,
    fit: Int,
): Bitmap {
    while (true) {
        val delivered = suspendCancellableCoroutine<Bitmap?> { cont ->
            val immediate = lookupOrLoad(context, key, bytes, url, reqW, reqH, fit, true) { bitmap ->
                if (cont.isActive) cont.resume(bitmap)
            }
            if (immediate != null && cont.isActive) cont.resume(immediate)
        }
        if (delivered != null) return delivered
    }
}

internal fun contentScale(fit: Int): ContentScale = when (fit) {
    NveTables.Values.ImageFit.CONTAIN -> ContentScale.Fit
    NveTables.Values.ImageFit.FILL -> ContentScale.FillBounds
    NveTables.Values.ImageFit.NONE -> ContentScale.None
    NveTables.Values.ImageFit.SCALE_DOWN -> ContentScale.Inside
    else -> ContentScale.Crop
}

internal fun argb(rgba: Int): Color = Color(Rgba.toArgb(rgba))

/** Opacity / `visibility: hidden` as one layer, only when the box needs it. */
private fun Modifier.nveLayer(box: NveBox): Modifier {
    val alpha = if (box.visible) box.opacity else 0f
    return if (alpha >= 1f) this else graphicsLayer { this.alpha = alpha }
}

/** Background, border, and corner clip; a plain unstyled box adds nothing (no shape allocated). */
private fun Modifier.nveBox(box: NveBox): Modifier {
    val fill = (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    if (!fill && !stroke && box.radius <= 0f) return this
    val shape: Shape = if (box.radius > 0f) RoundedCornerShape(box.radius.dp) else RectangleShape
    var m = this
    if (fill) m = m.background(argb(box.background), shape)
    if (stroke) m = m.border(box.borderWidth.dp, argb(box.borderColor), shape)
    if (box.radius > 0f) m = m.clip(shape)
    return m
}

/** Splits fill vs border around [draw] so `BEFORE_BORDERS` paints behind borders and `FOREGROUND` paints above children. */
private fun Modifier.nvePaintBox(
    box: NveBox,
    layer: NveComposePaintLayer,
    draw: androidx.compose.ui.graphics.drawscope.DrawScope.() -> Unit,
): Modifier {
    val fill = (box.background ushr 24) != 0
    val stroke = box.borderWidth > 0f && (box.borderColor ushr 24) != 0
    val shape: Shape = if (box.radius > 0f) RoundedCornerShape(box.radius.dp) else RectangleShape
    var m = this
    if (box.radius > 0f) m = m.clip(shape)
    if (fill) m = m.background(argb(box.background), shape)
    return when (layer) {
        NveComposePaintLayer.BEFORE_BORDERS -> {
            m = m.drawBehind { draw() }
            if (stroke) m = m.border(box.borderWidth.dp, argb(box.borderColor), shape)
            m
        }
        NveComposePaintLayer.FOREGROUND -> {
            if (stroke) m = m.border(box.borderWidth.dp, argb(box.borderColor), shape)
            m.drawWithContent {
                drawContent()
                draw()
            }
        }
    }
}

private fun Modifier.nveSemantics(node: NveNode, visible: Boolean): Modifier {
    val s = node.semantics
    if (s.hidden || !visible) return clearAndSetSemantics {}
    if (s.label.isEmpty() && s.testId.isEmpty() && !s.disabled && s.role == null) return this
    return semantics {
        if (s.label.isNotEmpty()) contentDescription = s.label
        if (s.testId.isNotEmpty()) testTag = s.testId
        if (s.disabled) disabled()
        when (s.role) {
            NveTables.Values.AriaRole.BUTTON, NveTables.Values.AriaRole.LINK -> role = Role.Button
            NveTables.Values.AriaRole.CHECKBOX -> role = Role.Checkbox
            NveTables.Values.AriaRole.SWITCH -> role = Role.Switch
            NveTables.Values.AriaRole.RADIO -> role = Role.RadioButton
            NveTables.Values.AriaRole.IMAGE -> role = Role.Image
            NveTables.Values.AriaRole.TAB -> role = Role.Tab
            NveTables.Values.AriaRole.HEADING -> heading()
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
