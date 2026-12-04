package io.github.nativeview.compose

import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.canvas.compose.NvCanvasComposeComponent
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
 * Standard component pack wiring for Android Views and Jetpack Compose: registers all 9 component
 * leaves (`image`, `svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`, `charts`,
 * `text-input`) into module-free backend registries.
 */
object NvStandardAndroidComponents {
    /** Creates a Compose component registry with all 9 standard component leaves. */
    fun composeRegistry(): NvComposeComponentRegistry = NvComposeComponentRegistry()
        .register(NvImageComposeComponent()).register(NvSvgComposeComponent())
        .register(NvCanvasComposeComponent()).register(NvToggleComposeComponent())
        .register(NvGaugeComposeComponent()).register(NvProgressComposeComponent())
        .register(NvDateTextComposeComponent()).register(NvChartsComposeComponent())
        .register(NvTextInputComposeComponent())

    /** Creates an Android Views component registry with all 9 standard component leaves. */
    fun androidRegistry(): NvAndroidComponentRegistry = NvAndroidComponentRegistry()
        .register(NvImageAndroidComponent()).register(NvSvgAndroidComponent())
        .register(NvCanvasAndroidComponent()).register(NvToggleAndroidComponent())
        .register(NvGaugeAndroidComponent()).register(NvProgressAndroidComponent())
        .register(NvDateTextAndroidComponent()).register(NvChartsAndroidComponent())
        .register(NvTextInputAndroidComponent())
}
