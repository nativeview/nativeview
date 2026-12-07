package io.github.nativeview.compose

import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.modules.button.NvButtonAndroidComponent
import io.github.nativeview.modules.button.NvPressableAndroidComponent
import io.github.nativeview.modules.button.compose.NvButtonComposeComponent
import io.github.nativeview.modules.button.compose.NvPressableComposeComponent
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.charts.compose.NvChartsComposeComponent
import io.github.nativeview.modules.datetext.NvDateTextAndroidComponent
import io.github.nativeview.modules.datetext.compose.NvDateTextComposeComponent
import io.github.nativeview.modules.gauge.NvGaugeAndroidComponent
import io.github.nativeview.modules.gauge.compose.NvGaugeComposeComponent
import io.github.nativeview.modules.image.NvImageAndroidComponent
import io.github.nativeview.modules.image.compose.NvImageComposeComponent
import io.github.nativeview.modules.progress.NvProgressAndroidComponent
import io.github.nativeview.modules.progress.compose.NvProgressComposeComponent
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import io.github.nativeview.modules.svg.compose.NvSvgComposeComponent
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.compose.NvTextInputComposeComponent
import io.github.nativeview.modules.toggle.NvToggleAndroidComponent
import io.github.nativeview.modules.toggle.compose.NvToggleComposeComponent

/**
 * Standard Wave 1 component pack wiring for Android Views and Jetpack Compose: registers all 8
 * component leaves (`image`, `svg`, `toggle`, `gauge`, `progress`, `date-text`, `charts`,
 * `text-input`) into module-free backend registries.
 */
object NvStandardAndroidComponents {
    /** Creates a Compose component registry with all standard component leaves. */
    fun composeRegistry(): NvComposeComponentRegistry = NvComposeComponentRegistry()
        .register(NvImageComposeComponent()).register(NvSvgComposeComponent()).register(NvToggleComposeComponent()).register(NvGaugeComposeComponent())
        .register(NvProgressComposeComponent()).register(NvDateTextComposeComponent()).register(NvChartsComposeComponent())
        .register(NvTextInputComposeComponent()).register(NvButtonComposeComponent()).register(NvPressableComposeComponent())

    /** Creates an Android Views component registry with all standard component leaves. */
    fun androidRegistry(): NvAndroidComponentRegistry = NvAndroidComponentRegistry()
        .register(NvImageAndroidComponent()).register(NvSvgAndroidComponent()).register(NvToggleAndroidComponent()).register(NvGaugeAndroidComponent())
        .register(NvProgressAndroidComponent()).register(NvDateTextAndroidComponent()).register(NvChartsAndroidComponent())
        .register(NvTextInputAndroidComponent()).register(NvButtonAndroidComponent()).register(NvPressableAndroidComponent())
}
