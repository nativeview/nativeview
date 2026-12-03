package dev.nve.compose

import dev.nve.android.NveAndroidComponentRegistry
import dev.nve.modules.canvas.NveCanvasAndroidComponent
import dev.nve.modules.canvas.compose.NveCanvasComposeComponent
import dev.nve.modules.svg.NveSvgAndroidComponent
import dev.nve.modules.svg.compose.NveSvgComposeComponent

/**
 * Standard component pack wiring for Android Views and Jetpack Compose: registers the evicted
 * `nve.svg` and `nve.canvas` component leaves into module-free backend registries.
 */
object NveStandardAndroidComponents {
    /** Creates a Compose component registry with the standard built-in component leaves. */
    fun composeRegistry(): NveComposeComponentRegistry =
        NveComposeComponentRegistry()
            .register(NveSvgComposeComponent())
            .register(NveCanvasComposeComponent())

    /** Creates an Android Views component registry with the standard built-in component leaves. */
    fun androidRegistry(): NveAndroidComponentRegistry =
        NveAndroidComponentRegistry()
            .register(NveSvgAndroidComponent())
            .register(NveCanvasAndroidComponent())
}
