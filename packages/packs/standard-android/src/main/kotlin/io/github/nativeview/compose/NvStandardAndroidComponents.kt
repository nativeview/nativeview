package io.github.nativeview.compose

import io.github.nativeview.android.NvAndroidComponentRegistry
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.NvVideoAndroidComponent
import io.github.nativeview.video.compose.NvVideoComposeComponent
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.NvWebViewAndroidComponent

/** Standard component pack wiring for Android Views and Jetpack Compose. */
object NvStandardAndroidComponents {
    @JvmOverloads
    fun composeRegistry(videoHost: AndroidVideoHost? = null): NvComposeComponentRegistry = NvComposeComponentRegistry()
        .register(io.github.nativeview.modules.glass.compose.NvGlassComposeComponent())
        .register(io.github.nativeview.modules.particles.compose.NvParticlesComposeComponent())
        .register(io.github.nativeview.modules.lottie.compose.NvLottieComposeComponent())
        .register(io.github.nativeview.modules.canvas.compose.NvCanvasComposeComponent())
        .register(io.github.nativeview.modules.image.compose.NvImageComposeComponent())
        .register(io.github.nativeview.modules.shader.compose.NvShaderComposeComponent())
        .register(io.github.nativeview.modules.svg.compose.NvSvgComposeComponent())
        .register(io.github.nativeview.modules.toggle.compose.NvToggleComposeComponent())
        .register(io.github.nativeview.modules.gauge.compose.NvGaugeComposeComponent())
        .register(io.github.nativeview.modules.progress.compose.NvProgressComposeComponent())
        .register(io.github.nativeview.modules.datetext.compose.NvDateTextComposeComponent())
        .register(io.github.nativeview.modules.charts.compose.NvChartsComposeComponent())
        .register(io.github.nativeview.modules.textinput.compose.NvTextInputComposeComponent())
        .register(io.github.nativeview.modules.button.compose.NvButtonComposeComponent()).register(io.github.nativeview.modules.button.compose.NvPressableComposeComponent())
        .register(io.github.nativeview.modules.checkbox.compose.NvCheckboxComposeComponent()).register(io.github.nativeview.modules.slider.compose.NvSliderComposeComponent())
        .register(io.github.nativeview.modules.select.compose.NvSelectComposeComponent()).register(io.github.nativeview.modules.date_picker.compose.NvDatePickerComposeComponent())
        .register(io.github.nativeview.modules.segmented_control.compose.NvSegmentedControlComposeComponent()).register(io.github.nativeview.modules.color_picker.compose.NvColorPickerComposeComponent())
        .register(io.github.nativeview.modules.time_picker.compose.NvTimePickerComposeComponent()).register(io.github.nativeview.modules.stepper.compose.NvStepperComposeComponent())
        .register(io.github.nativeview.modules.gpu_canvas.compose.NvGpuSurfaceComposeComponent())
        .register(io.github.nativeview.modules.nativecomponent.compose.NvNativeComponentComposeComponent())
        .register(io.github.nativeview.modules.context_menu.compose.NvContextMenuComposeComponent())
        .apply { if (videoHost != null) register(NvVideoComposeComponent(videoHost)) }

    @JvmOverloads
    fun androidRegistry(
        webViewHost: AndroidWebViewHost? = null,
        videoHost: AndroidVideoHost? = null,
    ): NvAndroidComponentRegistry = NvAndroidComponentRegistry()
        .register(io.github.nativeview.modules.glass.NvGlassAndroidComponent())
        .register(io.github.nativeview.modules.particles.NvParticlesAndroidComponent())
        .register(io.github.nativeview.modules.lottie.NvLottieAndroidComponent())
        .register(io.github.nativeview.modules.canvas.NvCanvasAndroidComponent())
        .register(io.github.nativeview.modules.image.NvImageAndroidComponent())
        .register(io.github.nativeview.modules.shader.NvShaderAndroidComponent())
        .register(io.github.nativeview.modules.svg.NvSvgAndroidComponent())
        .register(io.github.nativeview.modules.toggle.NvToggleAndroidComponent())
        .register(io.github.nativeview.modules.gauge.NvGaugeAndroidComponent())
        .register(io.github.nativeview.modules.progress.NvProgressAndroidComponent())
        .register(io.github.nativeview.modules.datetext.NvDateTextAndroidComponent())
        .register(io.github.nativeview.modules.charts.NvChartsAndroidComponent())
        .register(io.github.nativeview.modules.textinput.NvTextInputAndroidComponent())
        .register(io.github.nativeview.modules.button.NvButtonAndroidComponent()).register(io.github.nativeview.modules.button.NvPressableAndroidComponent())
        .register(io.github.nativeview.modules.checkbox.NvCheckboxAndroidComponent()).register(io.github.nativeview.modules.slider.NvSliderAndroidComponent())
        .register(io.github.nativeview.modules.select.NvSelectAndroidComponent()).register(io.github.nativeview.modules.date_picker.NvDatePickerAndroidComponent())
        .register(io.github.nativeview.modules.segmented_control.NvSegmentedControlAndroidComponent()).register(io.github.nativeview.modules.color_picker.NvColorPickerAndroidComponent())
        .register(io.github.nativeview.modules.time_picker.NvTimePickerAndroidComponent()).register(io.github.nativeview.modules.stepper.NvStepperAndroidComponent())
        .register(io.github.nativeview.modules.gpu_canvas.NvGpuSurfaceAndroidComponent())
        .register(io.github.nativeview.modules.nativecomponent.NvNativeComponentAndroidComponent())
        .register(io.github.nativeview.modules.context_menu.NvContextMenuAndroidComponent())
        .apply {
            if (webViewHost != null) register(NvWebViewAndroidComponent(webViewHost))
            if (videoHost != null) register(NvVideoAndroidComponent(videoHost))
        }
}
