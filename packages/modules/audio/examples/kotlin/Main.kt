package io.github.nativeview.audio.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.io.ByteArrayOutputStream
import javax.sound.sampled.AudioFileFormat
import javax.sound.sampled.AudioFormat as PcmFormat
import javax.sound.sampled.AudioInputStream
import javax.sound.sampled.AudioSystem

// Encode 100 ms of silence without opening an audio device.
private fun silentWav(): ByteArray {
    val format = PcmFormat(16_000f, 16, 1, true, false)
    val frames = 1_600
    val pcm = ByteArray(frames * format.frameSize)
    val output = ByteArrayOutputStream()
    AudioInputStream(pcm.inputStream(), format, frames.toLong()).use {
        AudioSystem.write(it, AudioFileFormat.Type.WAVE, output)
    }
    return output.toByteArray()
}

private class DemoAudioProvider : AudioProvider {
    private val clips = mutableMapOf<Int, PlaybackStatus>()
    private var nextId = 1

    override fun capabilities(surfaceToken: Long) = AudioCapabilities(playback = true, rateControl = true)

    override fun loadClip(surfaceToken: Long, data: ByteArray, format: AudioFormat): Int {
        require(format == AudioFormat.Wav)
        val duration = AudioSystem.getAudioInputStream(data.inputStream()).use {
            (it.frameLength * 1000 / it.format.frameRate).toInt()
        }
        val id = nextId++
        clips[id] = PlaybackStatus(clipId = id, durationMs = duration, rate = 1f, volume = 1f)
        return id
    }

    override fun play(surfaceToken: Long, clipId: Int, volume: Float, rate: Float, looping: Boolean) {
        clips[clipId] = clips.getValue(clipId).copy(
            state = PlaybackState.Playing, volume = volume, rate = rate, looping = looping,
        )
    }

    override fun playbackStatus(surfaceToken: Long, clipId: Int) = clips.getValue(clipId)

    override fun pause(surfaceToken: Long, clipId: Int) {
        clips[clipId] = clips.getValue(clipId).copy(state = PlaybackState.Paused)
    }

    override fun stop(surfaceToken: Long, clipId: Int) {
        clips[clipId] = clips.getValue(clipId).copy(state = PlaybackState.Stopped, positionMs = 0)
    }

    override fun seek(surfaceToken: Long, clipId: Int, positionMs: Int) {
        val clip = clips.getValue(clipId)
        clips[clipId] = clip.copy(positionMs = positionMs.coerceIn(0, clip.durationMs))
    }

    override fun setRate(surfaceToken: Long, clipId: Int, rate: Float) {
        clips[clipId] = clips.getValue(clipId).copy(rate = rate)
    }

    override fun setVolume(surfaceToken: Long, clipId: Int, volume: Float) {
        clips[clipId] = clips.getValue(clipId).copy(volume = volume)
    }

    override fun unloadClip(surfaceToken: Long, clipId: Int) {
        clips.remove(clipId)
    }

    override fun setNowPlaying(surfaceToken: Long, metadata: NowPlayingMetadata) {}
    override fun clearNowPlaying(surfaceToken: Long) {}
    override fun startCapture(surfaceToken: Long, requestId: Long, config: CaptureConfig, onDone: (Int) -> Unit) =
        onDone(ModStatus.UNSUPPORTED.code)
    override fun stopCapture(surfaceToken: Long, requestId: Long, onDone: (Int, CapturedAudio?) -> Unit) =
        onDone(ModStatus.UNSUPPORTED.code, null)
    override fun startSpeech(surfaceToken: Long, requestId: Long, config: SpeechConfig, onDone: (Int) -> Unit) =
        onDone(ModStatus.UNSUPPORTED.code)
    override fun stopSpeech(surfaceToken: Long) {}
}

fun main() {
    NvServiceRegistry.registerProvider(AudioDirectConstants.SERVICE_ID, DemoAudioProvider())
    try {
        val wav = silentWav()
        // #region play
        val audio = AudioClient()
        val clip = audio.loadClip(wav, AudioFormat.Wav)
        audio.play(clip, 0.85f, 1.5f, false)
        // #endregion play

        val status = audio.playbackStatus(clip)
        check(status.clipId == clip && status.durationMs == 100)
        check(status.state == PlaybackState.Playing && !status.looping)
        check(status.volume == 0.85f && status.rate == 1.5f)
        audio.stop(clip)
        check(audio.playbackStatus(clip).state == PlaybackState.Stopped)
        audio.unloadClip(clip)
        println("Kotlin AudioClient example passed: ${status.durationMs} ms at ${status.rate}x")
    } finally {
        NvServiceRegistry.clear()
    }
}
