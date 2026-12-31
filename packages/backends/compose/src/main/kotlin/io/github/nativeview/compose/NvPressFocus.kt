package io.github.nativeview.compose

import io.github.nativeview.host.FocusPress
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.generated.NvAbi

/**
 * Ends what people edit when they press outside of it, as in a browser ([FocusPress]). In touch mode Compose leaves the focus,
 * and with it the keyboard, where it is for a press on anything that takes no focus itself.
 *
 * [slop]: how far a finger moves in a tap, in dp.
 */
internal class NvPressFocus(private val controller: NvSurfaceController, slop: Float, longPressMs: Int) {
    private val press = FocusPress(slop, longPressMs)

    /** Lets the app have a sample ([send], which returns the answer of the core), and moves the focus if it is a press. */
    inline fun dispatch(
        event: Int, contact: Int, pointerType: Int, button: Int, x: Float, y: Float, timestampUs: Long, send: () -> Int,
    ): Int {
        if (press.before(event, contact, pointerType, x, y, timestampUs)) move(controller.host.pressHit(x, y))
        // The app may take away what the mouse went down on, in answer to it.
        val isMouseDown = pointerType == NvAbi.POINTER_TYPE_MOUSE && event == NvAbi.INTERACTION_EVENT_POINTER_DOWN
        val underMouse = if (isMouseDown) controller.host.pressHit(x, y) else FrameHost.PRESS_HIT_UNKNOWN
        val outcome = send()
        if (press.after(event, pointerType, button, outcome)) move(underMouse)
        return outcome
    }

    /** No contact is left: the surface is gone, or something else has them. */
    fun clear() = press.clear()

    private fun move(hit: Long) {
        val holder = controller.focusHolder
        val current = if (controller.focusedNodeId != 0) controller.focusedNodeId else holder.nativeNode
        // Without a focus in the surface there is nothing to end, and Compose focuses what people tap.
        if (current == 0 || hit == FrameHost.PRESS_HIT_UNKNOWN) return
        val target = controller.host.readScene { FocusPress.target(it, hit.toInt(), current) } ?: return
        if (target == current) return
        // The field gives up the focus before the app hears of it, so that the app has everything people typed.
        if (target != 0) holder.moveTo(target) else holder.take()
        controller.setFocusedNode(target)
    }
}
