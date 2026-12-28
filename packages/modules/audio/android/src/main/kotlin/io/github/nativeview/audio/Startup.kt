package io.github.nativeview.audio

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.*

class AudioInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val id = AudioDirectConstants.SERVICE_ID
        val hub = NvLocalEventHub()
        val host = lazy {
            AndroidAudioHost(
                context.applicationContext,
                onRemote = { ev -> val w = WireCodec.Writer(); AudioRemoteCommandEvent(ev).encodeWire(w); hub.emit(id, AudioDirectConstants.EVENT_REMOTE_COMMAND, 0, w.toByteArray()) },
                onMeter = { r -> val w = WireCodec.Writer(); AudioCaptureMeterEvent(r).encodeWire(w); hub.emit(id, AudioDirectConstants.EVENT_CAPTURE_METER, 0, w.toByteArray()) },
                onSpeech = { r -> val w = WireCodec.Writer(); AudioSpeechResultEvent(r).encodeWire(w); hub.emit(id, AudioDirectConstants.EVENT_SPEECH_RESULT, 0, w.toByteArray()) },
            )
        }
        NvServiceRegistry.registerDefaultProviderFactory(id) { host.value }
        NvServiceRegistry.registerDefaultEventTransportFactory(id) { host.value; hub }
    }
    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
