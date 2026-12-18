package io.github.nativeview.compose

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView
import io.github.nativeview.android.internal.NvSystemBars

/**
 * Styles the hosting window's status and navigation bar icons from the `color_scheme` scene fact
 * ([NvScene.colorScheme]): light icons over a dark app, dark icons over a light one, and the OS
 * night mode when the app declares no scheme.
 */
@Composable
internal fun NvSystemBarAppearance(colorScheme: Int) {
    val view = LocalView.current
    val bars = remember(view) { NvSystemBars() }
    LaunchedEffect(bars, colorScheme, isSystemInDarkTheme()) { bars.update(view, colorScheme) }
}
