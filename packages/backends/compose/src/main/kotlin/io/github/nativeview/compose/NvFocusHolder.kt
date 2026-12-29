package io.github.nativeview.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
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

/**
 * Takes the native focus from the controls inside of it and keeps it, when no control should have it.
 *
 * Clearing the focus is not enough: without touch mode (a hardware keyboard, a TV) the window gives it to its first control at
 * once. If that is a text field, the app would hear that people moved there.
 */
class NvFocusHolder {
    internal val requester = FocusRequester()
    /** People never move here: only [take] does. */
    internal var holds by mutableStateOf(false)
        private set
    private var isAround = false
    private var isTaking = false

    /** Takes the focus if a control inside has it. The keyboard on the screen closes. */
    fun take() {
        if (!isAround) return
        // The control loses the focus before this gets it.
        isTaking = true
        holds = true
        if (!requester.requestFocus()) holds = false
        isTaking = false
    }

    internal fun changed(state: FocusState) {
        isAround = state.hasFocus && !state.isFocused
        if (!isTaking) holds = state.isFocused
    }
}

@Composable
fun rememberNvFocusHolder(): NvFocusHolder = remember { NvFocusHolder() }

/** Everything after this modifier, and all content, is inside of [holder]. */
fun Modifier.nvFocusHolder(holder: NvFocusHolder): Modifier = this
    .focusRequester(holder.requester)
    .onFocusChanged { holder.changed(it) }
    .focusProperties { canFocus = holder.holds }
    .focusTarget()
