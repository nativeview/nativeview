package io.github.nativeview.modules.textinput.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import io.github.nativeview.compose.NvSurfaceController

/**
 * Makes a text field follow [NvSurfaceController.focusedNodeId]: it takes the native focus (and the keyboard) when the app or
 * the engine moves the focus to node [nodeId], and gives it up when the focus goes to a node without a native field.
 */
@Composable
internal fun Modifier.followsFocusOf(controller: NvSurfaceController, nodeId: Int, enabled: Boolean, hasFocus: () -> Boolean): Modifier {
    val requester = remember(nodeId) { FocusRequester() }
    // Only the two fields that a move is about are drawn again.
    val wanted by remember(controller, nodeId, enabled) { derivedStateOf { enabled && controller.focusedNodeId == nodeId } }
    val isFocused by rememberUpdatedState(hasFocus)
    LaunchedEffect(nodeId, wanted) {
        if (wanted) {
            if (!isFocused()) requester.requestFocus()
        } else if (isFocused()) {
            // By the next frame, another field may have taken the focus over.
            withFrameNanos {}
            if (isFocused()) controller.focusHolder.take()
        }
    }
    return focusRequester(requester)
}
