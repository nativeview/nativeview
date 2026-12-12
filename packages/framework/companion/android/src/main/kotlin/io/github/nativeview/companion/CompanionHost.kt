package io.github.nativeview.companion

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import io.github.nativeview.compose.NvSurface
import io.github.nativeview.compose.NvSurfaceController

/**
 * Root Jetpack Compose host for the Native View Companion Shell:
 * - Renders the primary [NvSurface] (`CompanionLauncherApp` / active WASM guest / `nv://pair`).
 * - When [devSheetVisible] is `true` (triggered by shake gesture or programmatically), presents a
 *   host-isolated Material 3 [ModalBottomSheet] hosting a secondary [NvSurface] (`DevSheetApp`)
 *   attached via `nativeAttachDevSheet` and detached cleanly when dismissed.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CompanionHost(
    primaryController: NvSurfaceController,
    devSheetVisible: Boolean,
    devSheetController: NvSurfaceController?,
    onAttachDevSheet: (NvSurfaceController) -> Unit,
    onDetachDevSheet: () -> Unit,
    onDismissDevSheet: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Box(modifier = modifier.fillMaxSize()) {
        NvSurface(primaryController, Modifier.fillMaxSize())
        primaryController.error?.let { err ->
            BasicText(
                text = err,
                modifier = Modifier.padding(20.dp),
                style = TextStyle(color = Color.White),
            )
        }
    }

    if (devSheetVisible && devSheetController != null) {
        val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        DisposableEffect(devSheetController) {
            onAttachDevSheet(devSheetController)
            onDispose { onDetachDevSheet() }
        }
        ModalBottomSheet(
            onDismissRequest = onDismissDevSheet,
            sheetState = sheetState,
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 320.dp, max = 560.dp),
            ) {
                NvSurface(devSheetController, Modifier.fillMaxSize())
            }
        }
    }
}
