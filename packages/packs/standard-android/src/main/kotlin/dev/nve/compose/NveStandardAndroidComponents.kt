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
import dev.nve.modules.progress.NveProgressAndroidComponent
import dev.nve.modules.progress.compose.NveProgressComposeComponent
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.compose.NveSvgComposeComponent
import dev.nve.modules.toggle.NveToggleAndroidComponent
import dev.nve.modules.toggle.compose.NveToggleComposeComponent

/**
 * Standard component pack wiring for Android Views and Jetpack Compose: registers all 7 component
 * leaves (`svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`, `charts`) into module-free
 * backend registries.
 */
object NveStandardAndroidComponents {
    /** Creates a Compose component registry with all 7 standard component leaves. */
    fun composeRegistry(): NveComposeComponentRegistry =
        NveComposeComponentRegistry()
            .register(NveSvgComposeComponent())
            .register(NveCanvasComposeComponent())
            .register(NveToggleComposeComponent())
            .register(NveGaugeComposeComponent())
            .register(NveProgressComposeComponent())
            .register(NveDateTextComposeComponent())
            .register(NveChartsComposeComponent())

    /** Creates an Android Views component registry with all 7 standard component leaves. */
    fun androidRegistry(): NveAndroidComponentRegistry =
        NveAndroidComponentRegistry()
            .register(NveSvgAndroidComponent())
            .register(NveCanvasAndroidComponent())
            .register(NveToggleAndroidComponent())
            .register(NveGaugeAndroidComponent())
            .register(NveProgressAndroidComponent())
            .register(NveDateTextAndroidComponent())
            .register(NveChartsAndroidComponent())
}
