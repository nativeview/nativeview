package io.github.nativeview.mediapicker

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.MediaPickerDirectConstants

/**
 * Registers the lazy default [AndroidMediaPickerHost] and [NvLocalEventHub] factories on
 * [NvServiceRegistry] via `androidx.startup` so `MediaPickerClient()` works with zero setup.
 */
class MediaPickerInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        NvServiceRegistry.registerDefaultProviderFactory(MediaPickerDirectConstants.SERVICE_ID) {
            AndroidMediaPickerHost(context = appCtx)
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(MediaPickerDirectConstants.SERVICE_ID) {
            NvLocalEventHub()
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
