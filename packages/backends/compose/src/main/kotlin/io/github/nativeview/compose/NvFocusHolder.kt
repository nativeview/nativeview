package io.github.nativeview.compose

import androidx.compose.foundation.focusable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.FocusState
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.platform.LocalInputModeManager

/**
 * Takes the native focus from the controls of an [NvSurface] and keeps it, when no control should have it.
 *
 * Clearing the focus is not enough: without touch mode (a hardware keyboard, a TV) the window gives it to its first control at
 * once. If that is a text field, the app would hear that people moved there.
 */
class NvFocusHolder internal constructor() {
    internal val requester = FocusRequester()
    internal val targets = IntObjectSparseMap<FocusRequester>()
    internal var nativeNode by mutableIntStateOf(0)
    private var moving = false

    internal fun moveTo(id: Int) {
        if (id == nativeNode || isTaking || moving) return
        moving = true
        try {
            targets.get(id)?.requestFocus()
            // Clickables can refuse the focus in touch mode. A previous editor must lose
            // its input connection even if the new engine target has no native receiver.
            if (nativeNode != id) take()
        } finally {
            moving = false
        }
    }

    /** During a native target replacement Compose may briefly give focus to its first
     * control. Preserve the engine owner until that frame is applied, then reconcile the
     * actual receiver. A label-only update leaves both focus and any held key untouched. */
    internal var updating by mutableIntStateOf(0)

    internal fun prepareChange(previous: NvNode, current: NvNode?) {
        if (previous.id == nativeNode && (previous.pressable != current?.pressable || previous.component != current.component)) {
            updating = nativeNode
        }
    }

    internal fun report(id: Int, focused: Boolean, owner: Int): Boolean {
        if (focused) nativeNode = id else if (nativeNode == id) nativeNode = 0
        return !isTaking && (updating == 0 || updating != owner)
    }

    /** People never move here: only [take] does. */
    internal var holds by mutableStateOf(false)
        private set
    private var isAround = false
    /** It takes the focus right now, also from a control in a modal, which lets it go nowhere else. */
    internal var isTaking = false
        private set
    private var isFocused = false

    /** Takes the focus if a control of the surface has it. The keyboard on the screen closes. */
    fun take() {
        if (!isAround || isTaking) return
        // The control loses the focus before this gets it, and what listens to it can give it to another one.
        isTaking = true
        holds = true
        try {
            requester.requestFocus()
        } finally {
            isTaking = false
            holds = isFocused
        }
    }

    internal fun changed(state: FocusState) {
        isAround = state.hasFocus && !state.isFocused
        isFocused = state.isFocused
        if (!isTaking) holds = isFocused
    }
}

/** Apply scene focus only once composition has mounted the new targets. A synchronous
 * snapshot observer can otherwise start a second request from inside a native focus callback. */
@Composable
internal fun NvSurfaceFocus(controller: NvSurfaceController) {
    val id = controller.focusedNodeId
    val modal = controller.scene.topmostModal
    // A synchronous focus handler can send the engine back to its original id. Observe
    // the native owner too, and retry a parked target when its component changes.
    val holder = controller.focusHolder
    val native = holder.nativeNode
    val pending = if (id != 0 && id != native) controller.scene[id] else null
    LaunchedEffect(holder, id, native, holder.updating, pending, modal, controller.scene.sceneEpoch, LocalInputModeManager.current.inputMode) {
        holder.updating = 0
        if (controller.focusedNodeId != id) return@LaunchedEffect
        if (id != 0) holder.moveTo(id)
        else if (modal != 0) holder.take()
    }
}

/** Everything after this modifier, and all content, is inside of [holder]. */
internal fun Modifier.nvFocusHolder(holder: NvFocusHolder): Modifier = this
    .onKeyEvent { holder.holds && it.isActivationKey() }
    .focusRequester(holder.requester)
    .onFocusChanged { holder.changed(it) }
    .focusProperties { canFocus = holder.holds }
    .focusTarget()

/** Use the control's own target wherever possible so its focus indication and key defaults stay native. */
@Composable
internal fun Modifier.nvNodeFocus(
    node: NvNode, controller: NvSurfaceController, component: NvComposeNativeViewComponent?,
): Modifier {
    val clickable = node.pressable && !node.pointerEventsNone
    val ownsInput = component?.ownsFocusAndClick == true
    if (!ownsInput && !clickable && (!node.focusable || (component != null && !component.ownsBoxAndClick))) return this
    val target = remember(controller, node.id) { FocusRequester() }
    val targets = controller.focusHolder.targets
    DisposableEffect(targets, node.id) {
        targets.put(node.id, target)
        onDispose { if (targets.get(node.id) === target) targets.remove(node.id) }
    }
    if (ownsInput) return focusRequester(target)
    val track = remember(controller, node.id) {
        var focused = false
        Modifier.focusRequester(target).onFocusChanged {
            // The initial inactive notification must not cancel an engine focus request.
            if (focused != it.isFocused) {
                focused = it.isFocused
                controller.focusChanged(node.id, focused)
            }
        }
    }
    val base = then(track)
    if (component != null || clickable) return base
    // A plain focused child has no activation default. Stop the event before it reaches
    // a clickable ancestor or Compose's default Enter traversal.
    if (!node.interactiveActivation) return base.onKeyEvent { it.isActivationKey() }.focusable()
    return base.nvKeyActivation(node.id) {
        controller.press(node.id, node.width / 2f, node.height / 2f)
    }.focusable()
}
