package io.github.nativeview.compose

import android.content.Context
import android.view.KeyEvent
import android.view.View
import android.widget.EditText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import io.github.nativeview.android.NvControlViews
import io.github.nativeview.android.internal.NvWindowAppearance
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.BinCodecException
import io.github.nativeview.host.BinWriter
import io.github.nativeview.host.CloseBatch
import io.github.nativeview.host.CloseKeyPress
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.Key64
import io.github.nativeview.host.KeySend
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.OverlayFocusRestore
import io.github.nativeview.host.OverlaySlab
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.ScrollSnap
import io.github.nativeview.host.SurfaceMeasure
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.host.generated.NvTables

/**
 * Compose-facing state of one runtime surface: the [NvSceneState] (one per-node observable slot
 * each, updated in O(changed)) plus input, Runtime ABI v6 props/events/state/Frame-0/hot-patch,
 * measurement, and thin host-bridge entry points. Use on the main thread (except cross-thread host
 * completion/push/channel helpers). Pass the window [context] when starting an app before mounting
 * [NvSurface] so the first frame uses the window's appearance.
 */
class NvSurfaceController(
    internal val host: NvRuntimeHost,
    val components: NvComposeComponentRegistry = NvComposeComponentRegistry.EMPTY,
    context: Context? = null,
) : AutoCloseable {
    val scene = NvSceneState(host); internal val sticky = NvStickyState()

    /**
     * `true` while a local app renders: a dispatched event's frame is applied before
     * [textChanged] returns, so a controlled field can show the app's verdict at once. `false`
     * while paired: the echo arrives later (or never), so fields keep the user's typing.
     * Delegated to [NvRuntimeHost.dispatchIsSynchronous] (`RuntimeSurface.dispatchesSynchronously`).
     */
    val dispatchIsSynchronous: Boolean get() = host.dispatchIsSynchronous

    /** Last start / runtime failure, `null` while healthy. */
    var error: String? by mutableStateOf(null)
        private set

    /** Monotonic epoch incremented on live OS `fontScale` changes to flush Compose text caches. */
    var fontScaleEpoch: Int by mutableIntStateOf(0)
        private set

    /** Live OS text-scale multiplier (`1.0f` = default) propagated to the app via `NV_EVENT_WINDOW_TEXT_SCALE`. */
    var fontScale: Float by mutableFloatStateOf(1f)
        private set

    private var activeTextMeasurer: NativeRuntime.TextMeasurer? = null
    private val mountedMeasurers = mutableListOf<NvComposeTextMeasurer>()
    private var lastFontScale: Float = 1f

    private val emittedBatchCallback: (ByteArray) -> Unit = { batch -> dispatchEmittedBatch(batch) }
    private val eventRingReader = EventRingReader()
    private val changedOut = BooleanArray(1)
    private var dispatchDepth = 0
    private var closed = false
    internal val appearance = NvWindowAppearance(host::pushHostEvent, host::render)

    /**
     * Listener receiving each outbound event drained from the attached app after renders and
     * dispatches. Wired to [NvRuntimeHost.setEmittedEventListener] only while non-null so manual
     * [drainEmittedEvents] receives queued events when [onEvent] is `null`.
     */
    var onEvent: ((NvEmittedEvent) -> Unit)? = null
        set(value) {
            val hadListener = field != null
            field = value
            val hasListener = value != null
            if (hadListener != hasListener && !closed) {
                host.setEmittedEventListener(if (hasListener) emittedBatchCallback else null)
            }
        }

    /** Optional callback invoked immediately after a frame is released (e.g. Companion command polling). */
    var onAfterFrame: (() -> Unit)? = null

    private var lastViewport = FloatArray(3)
    private val scratchWriter = BinWriter()

    internal val shadowMaskCache = io.github.nativeview.android.internal.NvShadowMaskCache()
    private val hostBinding = components.bindHost(host) { activeTextMeasurer }

    init {
        // Activity hosts can start a local app before setContent. Do not retain the Activity.
        if (context != null) appearance.sync(context, context.resources.configuration)
        host.setFrameListener { reader, resources ->
            if (scene.sceneEpoch != 0 && reader.sceneEpoch() != scene.sceneEpoch) resetOverlayFocus()
            val focusedBefore = focusedNodeId
            val previous = if (focusedBefore != 0 && focusedBefore != activeTextInputNodeId) scene[focusedBefore] else null
            NvSceneCapture.capture(reader, resources, scene, components); sticky.syncScene(reader)
            val frame = ++framesSettled
            overlayFocus.settleHost(reader, focusedBefore, overlayFocusHost)
            if (frame == framesSettled) {  // else a frame inside of this one had the last word
                if (!OverlayFocusRestore.takesFocus(reader, focusedNodeId)) setFocusedNode(0)
                // Park before Compose removes the native target and gives focus to the first
                // surviving control in a hardware-keyboard window.
                val native = focusHolder.nativeNode
                if (native != 0 && !OverlayFocusRestore.takesFocus(reader, native)) focusHolder.take()
                else if (previous != null) focusHolder.prepareChange(previous, scene[native])
            }
        }
        host.setAfterFrameListener { overlayFocus.completePendingTrap(overlayFocusHost); onAfterFrame?.invoke() }
    }

    /** Has the native focus while no control of the surface should have it. */
    val focusHolder = NvFocusHolder()

    private fun resetOverlayFocus() {
        overlayFocus.clear()
        focusedNodeId = 0
    }

    internal fun setFocusedNode(next: Int) {
        val prev = focusedNodeId
        if (next == prev) return
        focusedNodeId = next
        host.send {
            val ts = now()
            if (prev != 0) it.blur(prev, ts)
            if (next != 0) it.focus(next, ts)
        }
    }

    private val overlayFocusHost = object : OverlayFocusRestore.FocusHost {
        override fun focusedNode(): Int = focusedNodeId
        override fun focusNode(nodeId: Int): Boolean { setFocusedNode(nodeId); return true }
        override fun clearFocus() { setFocusedNode(0) }
        override fun focusTraverseFirst(outTarget: IntArray, outFlags: IntArray): Int =
            host.focusTraverse(0, NvRuntimeAbi.FOCUS_DIR_FIRST, NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW, outTarget, outFlags)
    }

    private fun dispatchEmittedBatch(batchBytes: ByteArray) {
        val listener = onEvent ?: return
        if (batchBytes.isEmpty()) return
        val reader = if (dispatchDepth == 0) eventRingReader else EventRingReader()
        dispatchDepth++
        try {
            try {
                reader.attach(batchBytes)
            } catch (_: BinCodecException) {
                return
            }
            for (i in 0 until reader.count()) {
                val tableBits = reader.tableBits(i)
                val flags = reader.flags(i)
                val custom = tableBits == NvAbi.TABLE_CUSTOM.value() && (flags and NvAbi.EVENT_FLAG_CUSTOM_NAMED) != 0
                val ev = NvEmittedEvent(
                    tableBits = tableBits,
                    eventId = reader.event(i),
                    nodeId = reader.node(i),
                    timestampUs = reader.timestamp(i),
                    flags = flags,
                    name = if (custom) reader.customName(i) else "",
                    payloadBytes = if (custom) reader.customData(i) else reader.bytes(i),
                )
                listener(ev)
            }
        } finally {
            dispatchDepth--
        }
    }

    private fun finishSourceOp(op: String, st: Int, initialProps: ByteArray? = null): Boolean {
        if (st != NvRuntimeAbi.STATUS_OK) { error = "$op failed ($st): ${host.lastError}"; return false }
        if (initialProps != null && initialProps.isNotEmpty()) host.setProps(initialProps, changedOut)
        resetOverlayFocus(); error = null; host.render(); return true
    }

    /** Attaches the app or pairing session (applying optional `initialProps` before first render). */
    fun start(source: NvSource, initialProps: ByteArray? = null): Boolean {
        if (closed) return false
        return finishSourceOp("start", host.start(source), initialProps)
    }
    /** Detaches the active local app and renders an empty frame; `false` (with [error]) on failure. */
    fun detachApp(): Boolean = !closed && finishSourceOp("detachApp", host.detachApp())
    /** Disconnects any active `nv pair` session and renders; `false` (with [error]) on failure. */
    fun unpair(): Boolean = !closed && finishSourceOp("unpair", host.unpair())
    /** Raw C-ABI `NvRuntimeHandle` pointer on the owner thread (`0L` when closed or backed by a fake). */
    fun rawRuntimeHandle(): Long = if (closed) 0L else host.rawRuntimeHandle()

    /** Effects may leave in either order during a crossfade. Each owns only its own measurer. */
    internal fun attachTextMeasurer(measurer: NvComposeTextMeasurer): () -> Unit {
        mountedMeasurers.add(measurer)
        setTextMeasurer(measurer)
        return {
            if (mountedMeasurers.remove(measurer) && activeTextMeasurer === measurer) {
                setTextMeasurer(mountedMeasurers.lastOrNull())
            }
        }
    }

    fun setTextMeasurer(measurer: NativeRuntime.TextMeasurer?) {
        if (measurer == null && closed) return
        activeTextMeasurer = measurer
        host.setTextMeasurer(measurer)
        host.render()
    }

    /** Flushes stale text caches and propagates live OS text-scale changes via `NV_EVENT_WINDOW_TEXT_SCALE`. */
    fun onFontScaleChanged(fontScale: Float) {
        if (closed || !fontScale.isFinite() || fontScale <= 0f) return
        if (kotlin.math.abs(fontScale - lastFontScale) <= 1e-4f) return
        lastFontScale = fontScale
        this.fontScale = fontScale
        appearance.syncTextScale(fontScale)
        fontScaleEpoch++
        // Scene font sizes already carry the app's `TextScale`; keep measurer at 1.0x to avoid double-scaling.
        (activeTextMeasurer as? NvComposeTextMeasurer)?.setFontScale(1f)
        host.setTextMeasurer(activeTextMeasurer)
        host.render()
    }

    fun setViewport(widthDp: Float, heightDp: Float, density: Float) {
        if (!(widthDp > 0f && heightDp > 0f)) return
        if (lastViewport[0] == widthDp && lastViewport[1] == heightDp && lastViewport[2] == density) return
        lastViewport = floatArrayOf(widthDp, heightDp, density)
        host.setViewport(widthDp, heightDp, density)
        host.render()
    }

    /** Forwards embedding-host props encoded as a single `BinWriter` `NvBinValue` map and renders when changed. */
    fun setProps(binMap: ByteArray): Boolean {
        changedOut[0] = false
        val st = host.setProps(binMap, changedOut)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "setProps failed ($st): ${host.lastError}"
            return false
        }
        error = null
        if (changedOut[0]) host.render()
        return true
    }

    /** Encodes a `BinWriter` `NvBinValue` map and forwards it via [setProps]. */
    fun setProps(encode: (BinWriter) -> Unit): Boolean {
        scratchWriter.clear()
        encode(scratchWriter)
        return setProps(scratchWriter.toByteArray())
    }

    fun press(nodeId: Int, xDp: Float, yDp: Float) {
        host.send { it.press(nodeId, now(), xDp, yDp) }
    }

    /** Dispatches a module-defined table event with up to 6 inline payload words and optional binary [data]. */
    fun sendTableEvent(
        tableKey: Key64, eventId: Int, nodeId: Int, flags: Int = 0,
        p0: Int = 0, p1: Int = 0, p2: Int = 0, p3: Int = 0, p4: Int = 0, p5: Int = 0, data: ByteArray? = null,
    ): Int = host.send { it.tableEvent(tableKey, eventId, nodeId, now(), flags, p0, p1, p2, p3, p4, p5, data) }

    /** Dispatches multiple table events atomically in a single event-ring batch. */
    fun sendTableEventBatch(write: (EventRingWriter, Long) -> Unit): Int = host.send { write(it, now()) }

    fun sendTableEventText(
        tableKey: Key64, eventId: Int, nodeId: Int, text: String, flags: Int = 0,
        p0: Int = 0, p1: Int = 0, p2: Int = 0, p3: Int = 0, p4: Int = 0, p5: Int = 0,
    ): Int = host.send { it.tableEventText(tableKey, eventId, nodeId, now(), flags, p0, p1, p2, p3, p4, p5, text) }

    /** The native focus of a component changed. The app hears of a move once, also of one that began here. */
    fun focusChanged(nodeId: Int, focused: Boolean) {
        if (!focusHolder.report(nodeId, focused, focusedNodeId)) return
        if (focused) setFocusedNode(nodeId) else if (focusedNodeId == nodeId) setFocusedNode(0)
    }

    fun dispatchCustom(name: String, payload: ByteArray? = null, nodeId: Int = 0, flags: Int = 0): Int =
        host.send { it.custom(nodeId, now(), name, payload, flags) }

    /** The editor previews its own keys except for traversal, paste DOWN and close requests. */
    internal fun previewKey(hostView: View, event: KeyEvent): Boolean {
        val down = event.action == KeyEvent.ACTION_DOWN
        if (closed || activeTextInputComposing || (!down && event.action != KeyEvent.ACTION_UP)) return false
        val code = event.keyCode
        val focused = hostView.findFocus()
        val nativeEditor = focused != null && focused !== hostView && (focused is EditText || focused.onCheckIsTextEditor())
        val modifiers = NvControlViews.keyModifiers(event) or (if (nativeEditor) NvAbi.EVENT_FLAG_IN_TEXT_INPUT else 0)
        if (NvSceneFacts.isCloseRequestKey(AndroidKeys.key(code, 0))) {
            return forwardCloseKey(code, down, down && event.repeatCount > 0, modifiers)
        }
        val tab = NvControlViews.isTraversalKey(event)
        val paste = down && NvControlViews.isPasteKey(code, event.isCtrlPressed, event.isAltPressed, event.isMetaPressed)
        if (activeTextInputNodeId != 0 && !tab && !paste) return false
        val key = AndroidKeys.key(code, NvControlViews.keyCharacter(event))
        if (dispatchKeyPreventDefault(0, down, key, AndroidKeys.code(code), modifiers, code)) return true
        if (closed || !down) return false
        if (tab) return traverseFocus(event.isShiftPressed)
        if (!paste) return false
        val clip = arrayOfNulls<String>(2)
        NvControlViews.readClipboardPaste(hostView.context, clip)
        return dispatchPastePreventDefault(0, clip[0], clip[1], modifiers)
    }

    /** Dispatches a hardware key for [nodeId]; returns `true` iff the app called `prevent_default()`. */
    fun dispatchKeyPreventDefault(
        nodeId: Int, down: Boolean, key: String, code: String = "", modifiers: Int = 0, keyCode: Int = 0, composing: Boolean = false,
    ): Boolean {
        val target = if (nodeId != 0) nodeId else focusedNodeId
        val disposition = sendKey(target, down, key, code, modifiers, keyCode, composing)
        return down && !composing && disposition == NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
    }

    private fun sendKey(
        target: Int, down: Boolean, key: String, code: String, modifiers: Int, keyCode: Int, composing: Boolean = false,
    ): Int {
        val kind = if (down) NvAbi.INTERACTION_EVENT_KEY_DOWN else NvAbi.INTERACTION_EVENT_KEY_UP
        val flags = modifiers or when {
            composing -> NvAbi.EVENT_FLAG_COMPOSING or NvAbi.EVENT_FLAG_IN_TEXT_INPUT
            target != 0 && target == activeTextInputNodeId -> NvAbi.EVENT_FLAG_IN_TEXT_INPUT
            down && modifiers and NvAbi.EVENT_FLAG_IN_TEXT_INPUT == 0 && target != 0 && scene[target]?.interactiveActivation == true -> NvAbi.EVENT_FLAG_IN_INTERACTIVE_CONTROL
            else -> 0
        }
        keyDispositionOut[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        keySend.sendEx(host, kind, target, now(), key, code, flags, keyCode, keyDispositionOut)
        return keyDispositionOut[0] and NvRuntimeAbi.INPUT_DISPOSITION_MASK
    }

    /** Dispatches `InteractionEvent::Paste` for [nodeId]; returns `true` iff the app called `prevent_default()`. */
    fun dispatchPastePreventDefault(nodeId: Int = 0, text: String? = null, html: String? = null, modifiers: Int = 0): Boolean {
        val target = if (nodeId != 0) nodeId else if (focusedNodeId != 0) focusedNodeId else if (scene.topmostModal != 0) scene.topmostModal else 1
        keyDispositionOut[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
        keySend.sendPasteEx(host, target, now(), text, html, modifiers, keyDispositionOut)
        return (keyDispositionOut[0] and NvRuntimeAbi.INPUT_DISPOSITION_MASK) == NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT
    }

    /** Forwards close-request key [code] (`KEYCODE_BACK`/`KEYCODE_ESCAPE`) via the single runtime path. */
    fun forwardCloseKey(code: Int, down: Boolean, repeat: Boolean = false, modifiers: Int = 0): Boolean {
        val key = AndroidKeys.key(code, 0)
        val flags = modifiers or (if (repeat) NvAbi.EVENT_FLAG_MOD_REPEAT else 0)
        if (down) {
            val closeTarget = scene.closeTarget
            val disposition = sendKey(focusedNodeId, true, key, AndroidKeys.code(code), flags, code)
            val appConsumed = disposition != NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH
            val consumed = closeKeyPress.down(key, repeat, closeTarget, appConsumed)
            if (code == KeyEvent.KEYCODE_BACK && !repeat) forwardingUnhandledBackKey = !consumed
            return consumed
        }
        val up = closeKeyPress.up(key)
        if (code == KeyEvent.KEYCODE_BACK) forwardingUnhandledBackKey = false
        if (up and CloseKeyPress.UP_FORWARD == 0) return false
        sendKey(focusedNodeId, false, key, AndroidKeys.code(code), flags, code)
        return up and CloseKeyPress.UP_CONSUMED != 0
    }

    /** Synthesizes one Back press (`GoBack` DOWN + UP) for Compose `BackHandler`, avoiding duplicate dispatch. */
    fun forwardBackGesture(): Boolean {
        if (forwardingUnhandledBackKey) return false
        val c = forwardCloseKey(KeyEvent.KEYCODE_BACK, down = true); forwardCloseKey(KeyEvent.KEYCODE_BACK, down = false); return c
    }
    private val closeKeyPress = CloseKeyPress()
    private val keySend = KeySend()
    private val keyDispositionOut = IntArray(1)
    private var forwardingUnhandledBackKey = false
    /** Set by focused Compose text inputs while an IME composition span is active. */
    var activeTextInputComposing: Boolean = false
    var activeTextInputNodeId: Int = 0

    val handlesRawPointer: Boolean get() = host.handlesRawPointer

    fun setGestureSettings(
        touchSlopDp: Float,
        mouseDragSlopPx: Float,
        longPressMs: Int,
        doubleTapMs: Int,
        minFlingDpS: Float,
    ): Int = host.setGestureSettings(touchSlopDp, mouseDragSlopPx, longPressMs, doubleTapMs, minFlingDpS)

    fun setReducedMotion(reduced: Boolean): Int = host.setReducedMotion(reduced)

    /**
     * Dispatches one untargeted OS pointer sample (`RAW_POINTER`) to the core pointer stage and
     * returns the `NvRuntimeAbi.POINTER_OUTCOME_*` bits (`CLAIMED | CONSUMED | MODAL_BARRIER`
     * signals Compose to consume the pointer change).
     */
    fun dispatchPointerRaw(
        kind: Int,
        timestampUs: Long,
        xDp: Float,
        yDp: Float,
        pointerId: Int,
        pointerType: Int,
        button: Int,
        buttons: Int,
        pressure: Float,
    ): Int {
        if (!host.handlesRawPointer) return 0
        if (kind == NvAbi.INTERACTION_EVENT_POINTER_DOWN) rawPointerHandledRelease = false
        val ext = if (pressure > 0f && pressure.isFinite()) {
            rawExtScratch[0] = pressure.coerceIn(0f, 1f)
            for (k in 1 until 7) rawExtScratch[k] = 0f
            rawExtScratch
        } else {
            null
        }
        val flags = (button and 7) shl NvAbi.EVENT_FLAG_BUTTON_SHIFT
        rawDispOut[0] = 0
        rawDispOut[1] = 0
        host.sendEx({ it.pointerRaw(kind, timestampUs, xDp, yDp, pointerId, buttons, pointerType, flags, ext) }, rawDispOut)
        val outcome = rawDispOut[1]
        val swallowMask = NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER or
            NvRuntimeAbi.POINTER_OUTCOME_CLAIMED or
            NvRuntimeAbi.POINTER_OUTCOME_CONSUMED
        if (kind == NvAbi.INTERACTION_EVENT_POINTER_UP && button == 0 &&
            (outcome and NvRuntimeAbi.POINTER_OUTCOME_TARGETED) != 0 &&
            (outcome and swallowMask) == 0
        ) {
            rawPointerHandledRelease = true
        } else if (kind != NvAbi.INTERACTION_EVENT_POINTER_UP) {
            rawPointerHandledRelease = false
        }
        return outcome
    }

    val scrubSink: io.github.nativeview.host.EventSink get() = host /* of a `PointerScrub` over an open menu */
    /** Clears scoped raw pointer release suppression at `PointerEventPass.Final` / cancellation. */
    internal fun clearRawPointerRelease() {
        rawPointerHandledRelease = false
    }

    /** Called from `Modifier.clickable` or native button components: skips duplicate `Press` when raw pointer release already resolved it. */
    fun clickFromNative(nodeId: Int, xDp: Float, yDp: Float) {
        if (rawPointerHandledRelease) {
            rawPointerHandledRelease = false
            return
        }
        press(nodeId, xDp, yDp)
    }

    /**
     * Resolves a primary press at surface [xDp], [yDp] on pointer DOWN against the open overlays
     * with the shared [OverlaySlab.pressOutcome] on the runtime's press hit (the deepest painted node) (the "hide popovers
     * until" rule, anchor exclusion included): a light dismiss sends `close` to every dismissed
     * overlay in one batch. The modal barrier itself is the modal scrim, which swallows the gesture.
     */
    fun pressTopLayer(xDp: Float, yDp: Float) {
        val slab = scene.overlaySlab ?: return
        closes.clear()
        val press = slab.pressOutcome(xDp, yDp, host.pressHit(xDp, yDp), closes)
        if (OverlaySlab.pressKind(press) == OverlaySlab.PRESS_LIGHT_DISMISS) closes.dispatchClose(host, now())
    }
    /**
     * Advances focus via the runtime's unified `FocusTraversalPolicy` (honoring `NO_WRAP` outside
     * modals so hardware Tab can exit an embedded surface, and trapping unconditionally inside
     * modals). Returns `true` when focus moved or an active modal trapped Tab.
     */
    fun traverseFocus(reverse: Boolean): Boolean {
        val dir = if (reverse) NvRuntimeAbi.FOCUS_DIR_PREV else NvRuntimeAbi.FOCUS_DIR_NEXT
        val flags = NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW
        focusTargetOut[0] = 0
        focusFlagsOut[0] = 0
        val st = host.focusTraverse(focusedNodeId, dir, flags, focusTargetOut, focusFlagsOut)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        val target = focusTargetOut[0]
        val outFlags = focusFlagsOut[0]
        val trapped = (outFlags and NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED) != 0
        if ((outFlags and NvRuntimeAbi.FOCUS_TRAVERSE_OUT_SCROLLED) != 0) {
            render()
        }
        if (target == 0) {
            if (!trapped) setFocusedNode(0)
            return trapped
        }
        setFocusedNode(target)
        // Do this before another hardware event can hit the previous clickable, even in the same frame.
        if (!closed && focusedNodeId == target) focusHolder.moveTo(target)
        return true
    }

    /** The overlays one press light-dismisses, front to back (reused). */
    private val closes = CloseBatch()
    private val rawDispOut = IntArray(2)
    private val rawExtScratch = FloatArray(7)
    private var rawPointerHandledRelease = false
    private val focusTargetOut = IntArray(1)
    private val focusFlagsOut = IntArray(1)
    private val overlayFocus = OverlayFocusRestore()
    private var framesSettled = 0
    var focusedNodeId: Int by mutableIntStateOf(0)
        private set

    /** Encodes a `BinWriter` payload and sends a named `nv.custom` event to the runtime. */
    fun dispatchCustom(name: String, nodeId: Int = 0, encode: (BinWriter) -> Unit): Int {
        scratchWriter.clear()
        encode(scratchWriter)
        return dispatchCustom(name, scratchWriter.toByteArray(), nodeId)
    }

    /** A native scroll is at `(x, y)`: syncs runtime hit testing and tells the app. */
    fun scrolled(nodeId: Int, xDp: Float, yDp: Float, contentWDp: Float, contentHDp: Float) { sticky.onScroll(nodeId, xDp, yDp); host.scrollTo(nodeId, xDp, yDp); host.send { it.scroll(nodeId, now(), xDp, yDp, contentWDp, contentHDp) } }

    /** What scroll container [node] snaps to now (`null` without a snap axis), for when a gesture ends. */
    internal fun snapConfig(node: NvNode): ScrollSnap.Config? =
        if (node.scrollSnapAxis == NvTables.Values.ScrollSnapAxis.NONE) null else host.readScene { ScrollSnap.of(it, node.id) }

    /** Scroll container settled onto a scroll-snap target: emits `ScrollEvent::Snap`. */
    fun scrollSnapped(nodeId: Int, xDp: Float, yDp: Float, contentWDp: Float, contentHDp: Float, itemIndexPlusOne: Int = 0) {
        host.send { it.scrollSnap(nodeId, now(), xDp, yDp, contentWDp, contentHDp, itemIndexPlusOne) }
    }

    /** Speculative lookahead rect `(x, y, w, h)` (dp) ahead of a fling: emits `ScrollEvent::Prepare`. */
    fun scrollPrepared(nodeId: Int, xDp: Float, yDp: Float, widthDp: Float, heightDp: Float) { host.send { it.scrollPrepare(nodeId, now(), xDp, yDp, widthDp, heightDp) } }

    /** Manually drains outbound app events as an `NV0V` v2 byte array (`null` when empty/unsupported). */
    fun drainEmittedEvents(): ByteArray? = host.drainEmittedEvents()

    /** Snapshots the attached app's state (`null` when unavailable/unsupported). */
    fun snapshotState(): ByteArray? = host.snapshotState()

    /** Restores a state snapshot and renders on success. */
    fun restoreState(state: ByteArray): Boolean {
        val st = host.restoreState(state)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "restoreState failed ($st): ${host.lastError}"
            return false
        }
        resetOverlayFocus()
        error = null
        host.render()
        return true
    }

    fun saveStateFile(path: String, schemaVersion: Int): Boolean =
        host.saveStateFile(path, schemaVersion) == NvRuntimeAbi.STATUS_OK

    fun restoreStateFile(path: String, schemaVersion: Int): Boolean {
        val st = host.restoreStateFile(path, schemaVersion)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        resetOverlayFocus()
        host.render()
        return true
    }

    fun clearStateFile(path: String): Boolean = host.clearStateFile(path) == NvRuntimeAbi.STATUS_OK

    fun saveFrame0File(path: String, appBuildId: Long, envHash: Long): Boolean =
        host.saveFrame0File(path, appBuildId, envHash) == NvRuntimeAbi.STATUS_OK

    fun bootFrame0File(path: String, appBuildId: Long, envHash: Long): Boolean {
        val st = host.bootFrame0File(path, appBuildId, envHash)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        resetOverlayFocus()
        error = null
        host.render()
        return true
    }

    fun bootFrame0Bytes(envelope: ByteArray, appBuildId: Long, envHash: Long): Boolean {
        val st = host.bootFrame0Bytes(envelope, appBuildId, envHash)
        if (st != NvRuntimeAbi.STATUS_OK) return false
        resetOverlayFocus()
        error = null
        host.render()
        return true
    }

    /** Applies one Tier-1 binary hot patch and renders when changed. */
    fun applyHotPatch(patch: ByteArray): Boolean {
        changedOut[0] = false
        val st = host.applyHotPatch(patch, changedOut)
        if (st != NvRuntimeAbi.STATUS_OK) {
            error = "applyHotPatch failed ($st): ${host.lastError}"
            return false
        }
        error = null
        if (changedOut[0]) host.render()
        return true
    }

    /** Measures the surface under constraints (`MEASURE_FLAG_DRY_RUN` by default) without mutating committed rects. */
    fun measureSurface(
        minWidthDp: Float = 0f,
        minHeightDp: Float = 0f,
        maxWidthDp: Float = Float.POSITIVE_INFINITY,
        maxHeightDp: Float = Float.POSITIVE_INFINITY,
        flags: Int = NvRuntimeAbi.MEASURE_FLAG_DRY_RUN,
    ): SurfaceMeasure? =
        host.measureSurface(minWidthDp, minHeightDp, maxWidthDp, maxHeightDp, flags)

    fun setIntrinsicSizeInvalidatedListener(listener: Runnable?): Int =
        if (listener == null && closed) NvRuntimeAbi.STATUS_OK else host.setIntrinsicSizeInvalidatedListener(listener)

    fun setHostBridge(bridge: NvHostBridge?): Int =
        if (bridge == null && closed) NvRuntimeAbi.STATUS_OK else host.setHostCallbackBridge(bridge)

    fun completeHostRequest(requestId: Long, hostStatus: Int, payload: ByteArray? = null): Int =
        host.completeHostRequest(requestId, hostStatus, payload)

    fun pushHostEvent(serviceId: Int, eventId: Int, payload: ByteArray? = null): Int =
        host.pushHostEvent(serviceId, eventId, payload)

    fun publishHostChannel(channelId: Int, flags: Int = 0, payload: ByteArray? = null): Int =
        host.publishHostChannel(channelId, flags, payload)

    /** Broadcasts an `NvAbi.MEMORY_PRESSURE_*` signal to the runtime, Compose components, and shadow cache. */
    fun notifyMemoryPressure(level: Int): Int {
        if (closed) return NvRuntimeAbi.STATUS_INVALID_ARG
        val status = host.notifyMemoryPressure(level)
        if (level in NvAbi.MEMORY_PRESSURE_MODERATE..NvAbi.MEMORY_PRESSURE_CRITICAL) {
            shadowMaskCache.clear()
            components.notifyMemoryPressure(level)
        }
        return status
    }

    /** Maps an Android `ComponentCallbacks2.TRIM_MEMORY_*` level and forwards it via [notifyMemoryPressure]. */
    fun onTrimMemory(androidTrimLevel: Int): Int =
        RuntimeSurface.mapTrimMemoryLevel(androidTrimLevel).let { if (it != 0) notifyMemoryPressure(it) else NvRuntimeAbi.STATUS_OK }

    /** Wake-driven or explicit re-render (e.g. after resuming). */
    fun render(): Boolean = host.render()

    override fun close() {
        if (closed) return
        onEvent = null; onAfterFrame = null; closed = true
        shadowMaskCache.clear()
        appearance.detach()
        mountedMeasurers.clear()
        activeTextMeasurer = null
        hostBinding.close(); resetOverlayFocus(); host.close()
    }

    private fun now(): Long = System.nanoTime() / 1000L
}
