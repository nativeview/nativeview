package io.github.nativeview.compose

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.FocusState
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.focus.onFocusChanged

/**
 * Takes the native focus from the controls of an [NvSurface] and keeps it, when no control should have it.
 *
 * Clearing the focus is not enough: without touch mode (a hardware keyboard, a TV) the window gives it to its first control at
 * once. If that is a text field, the app would hear that people moved there.
 */
class NvFocusHolder internal constructor() {
    internal val requester = FocusRequester()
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
        if (!isAround) return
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

/** Everything after this modifier, and all content, is inside of [holder]. */
internal fun Modifier.nvFocusHolder(holder: NvFocusHolder): Modifier = this
    .focusRequester(holder.requester)
    .onFocusChanged { holder.changed(it) }
    .focusProperties { canFocus = holder.holds }
    .focusTarget()
