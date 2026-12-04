package dev.nve.compose

import dev.nve.android.NveAndroidComponentRegistry
import dev.nve.modules.canvas.NveCanvasAndroidComponent
import dev.nve.modules.canvas.compose.NveCanvasComposeComponent
import dev.nve.modules.charts.NveChartsAndroidComponent
import dev.nve.modules.charts.compose.NveChartsComposeComponent
import dev.nve.modules.datetext.NveDateTextAndroidComponent
import dev.nve.modules.datetext.compose.NveDateTextComposeComponent
import dev.nve.modules.gauge.NveGaugeAndroidComponent
import dev.nve.modules.gauge.compose.NveGaugeComposeComponent
import dev.nve.modules.image.NveImageAndroidComponent
import dev.nve.modules.image.compose.NveImageComposeComponent
import dev.nve.modules.progress.NveProgressAndroidComponent
import dev.nve.modules.progress.compose.NveProgressComposeComponent
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.compose.NveSvgComposeComponent
import dev.nve.modules.textinput.NveTextInputAndroidComponent
import dev.nve.modules.textinput.compose.NveTextInputComposeComponent
import dev.nve.modules.toggle.NveToggleAndroidComponent
import dev.nve.modules.toggle.compose.NveToggleComposeComponent

/**
 * Standard component pack wiring for Android Views and Jetpack Compose: registers all 9 component
 * leaves (`image`, `svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`, `charts`,
 * `text-input`) into module-free backend registries.
 */
object NveStandardAndroidComponents {
    /** Creates a Compose component registry with all 9 standard component leaves. */
    fun composeRegistry(): NveComposeComponentRegistry = NveComposeComponentRegistry()
        .register(NveImageComposeComponent()).register(NveSvgComposeComponent())
        .register(NveCanvasComposeComponent()).register(NveToggleComposeComponent())
        .register(NveGaugeComposeComponent()).register(NveProgressComposeComponent())
        .register(NveDateTextComposeComponent()).register(NveChartsComposeComponent())
        .register(NveTextInputComposeComponent())

    /** Creates an Android Views component registry with all 9 standard component leaves. */
    fun androidRegistry(): NveAndroidComponentRegistry = NveAndroidComponentRegistry()
        .register(NveImageAndroidComponent()).register(NveSvgAndroidComponent())
        .register(NveCanvasAndroidComponent()).register(NveToggleAndroidComponent())
        .register(NveGaugeAndroidComponent()).register(NveProgressAndroidComponent())
        .register(NveDateTextAndroidComponent()).register(NveChartsAndroidComponent())
        .register(NveTextInputAndroidComponent())
}
