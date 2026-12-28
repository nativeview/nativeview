package io.github.nativeview.audio

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioFormat as AndroidAudioFormat
import android.media.AudioRecord
import android.media.MediaMetadata
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.media.PlaybackParams
import android.media.session.MediaSession
import android.media.session.PlaybackState as AndroidPlaybackState
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs
import kotlin.math.sqrt

class AndroidAudioHost(
    private val context: Context,
    private val onRemote: (RemoteCommandEvent) -> Unit = {},
    private val onMeter: (MeterReading) -> Unit = {},
    private val onSpeech: (SpeechResult) -> Unit = {},
) : AudioProvider, AutoCloseable {
    private data class Clip(val player: MediaPlayer, val file: File, var rate: Float = 1f, var volume: Float = 1f, var looping: Boolean = false, var state: PlaybackState = PlaybackState.Idle)
    private val main = Handler(Looper.getMainLooper())
    private val clips = ConcurrentHashMap<Int, Clip>()
    private val nextId = AtomicInteger(1)
    private var mediaSession: MediaSession? = null
    private val capturing = AtomicBoolean(false)
    private val recordLock = Any()
    @Volatile private var activeRecord: AudioRecord? = null
    private var captureThread: Thread? = null
    private var captureOut = ByteArrayOutputStream()
    private var captureRate = 16_000
    private var captureChannels = 1
    private var speechRecognizer: SpeechRecognizer? = null

    private fun fail(status: ModStatus, msg: String): Nothing = throw DirectException(status.code, msg)
    private fun clipOf(id: Int) = clips[id] ?: fail(ModStatus.NOT_FOUND, "clip not found")
    private fun hasMicPermission() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private fun ensureSession(): MediaSession = mediaSession ?: MediaSession(context, "nativeview-audio").also { s ->
        s.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = onRemote(RemoteCommandEvent(0, RemoteCommand.Play, false, 0))
            override fun onPause() = onRemote(RemoteCommandEvent(0, RemoteCommand.Pause, false, 0))
            override fun onStop() = onRemote(RemoteCommandEvent(0, RemoteCommand.Stop, false, 0))
            override fun onSkipToNext() = onRemote(RemoteCommandEvent(0, RemoteCommand.NextTrack, false, 0))
            override fun onSkipToPrevious() = onRemote(RemoteCommandEvent(0, RemoteCommand.PreviousTrack, false, 0))
            override fun onSeekTo(pos: Long) = onRemote(RemoteCommandEvent(pos.coerceAtLeast(0L).toInt(), RemoteCommand.SeekTo, true, 0))
        })
        s.isActive = true; mediaSession = s
    }

    override fun capabilities(surfaceToken: Long) = AudioCapabilities(true, true, true, true, SpeechRecognizer.isRecognitionAvailable(context))

    override fun loadClip(surfaceToken: Long, data: ByteArray, format: AudioFormat): Int {
        if (data.isEmpty()) fail(ModStatus.INVALID_ARG, "empty clip")
        val file = File.createTempFile("nv-audio-", ".dat", context.cacheDir).apply { writeBytes(data) }
        val player = MediaPlayer()
        try { player.setDataSource(file.absolutePath); player.prepare() }
        catch (e: Exception) { player.release(); file.delete(); fail(ModStatus.CODEC, e.message ?: "decode failed") }
        val id = nextId.getAndIncrement()
        val clip = Clip(player, file)
        player.setOnCompletionListener { if (!clip.looping) clip.state = PlaybackState.Ended }
        clips[id] = clip; return id
    }

    override fun unloadClip(surfaceToken: Long, clipId: Int) {
        val c = clips.remove(clipId) ?: fail(ModStatus.NOT_FOUND, "clip not found")
        c.player.release(); c.file.delete()
    }

    override fun play(surfaceToken: Long, clipId: Int, volume: Float, rate: Float, looping: Boolean) {
        if (!volume.isFinite() || volume !in 0f..1f || !rate.isFinite() || rate !in 0.25f..4f) fail(ModStatus.INVALID_ARG, "bad gain/rate")
        val c = clipOf(clipId)
        c.volume = volume; c.rate = rate; c.looping = looping
        c.player.isLooping = looping; c.player.setVolume(volume, volume)
        c.player.playbackParams = PlaybackParams().setSpeed(rate); c.player.start(); c.state = PlaybackState.Playing
    }

    override fun pause(surfaceToken: Long, clipId: Int) { val c = clipOf(clipId); if (c.player.isPlaying) c.player.pause(); c.state = PlaybackState.Paused }
    override fun stop(surfaceToken: Long, clipId: Int) { val c = clipOf(clipId); if (c.player.isPlaying) c.player.pause(); c.player.seekTo(0); c.state = PlaybackState.Stopped }
    override fun seek(surfaceToken: Long, clipId: Int, positionMs: Int) { val c = clipOf(clipId); c.player.seekTo(positionMs.coerceIn(0, c.player.duration.coerceAtLeast(0))) }
    override fun setRate(surfaceToken: Long, clipId: Int, rate: Float) {
        if (!rate.isFinite() || rate !in 0.25f..4f) fail(ModStatus.INVALID_ARG, "bad rate")
        val c = clipOf(clipId); c.rate = rate; c.player.playbackParams = PlaybackParams().setSpeed(rate)
    }
    override fun setVolume(surfaceToken: Long, clipId: Int, volume: Float) {
        if (!volume.isFinite() || volume !in 0f..1f) fail(ModStatus.INVALID_ARG, "bad volume")
        val c = clipOf(clipId); c.volume = volume; c.player.setVolume(volume, volume)
    }
    override fun playbackStatus(surfaceToken: Long, clipId: Int): PlaybackStatus {
        val c = clipOf(clipId)
        return PlaybackStatus(clipId, c.player.currentPosition.coerceAtLeast(0), c.player.duration.coerceAtLeast(0), c.rate, c.volume, c.state, c.looping, 0)
    }

    override fun setNowPlaying(surfaceToken: Long, metadata: NowPlayingMetadata) {
        if (metadata.title.isBlank()) fail(ModStatus.INVALID_ARG, "empty title")
        val s = ensureSession()
        s.setMetadata(MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, metadata.title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, metadata.artist).putString(MediaMetadata.METADATA_KEY_ALBUM, metadata.album)
            .putLong(MediaMetadata.METADATA_KEY_DURATION, metadata.durationMs.toLong()).build())
        val st = if (metadata.playing) AndroidPlaybackState.STATE_PLAYING else AndroidPlaybackState.STATE_PAUSED
        s.setPlaybackState(AndroidPlaybackState.Builder().setState(st, metadata.elapsedMs.toLong(), metadata.rate)
            .setActions(AndroidPlaybackState.ACTION_PLAY or AndroidPlaybackState.ACTION_PAUSE or AndroidPlaybackState.ACTION_SEEK_TO).build())
    }
    override fun clearNowPlaying(surfaceToken: Long) { mediaSession?.release(); mediaSession = null }

    override fun startCapture(surfaceToken: Long, requestId: Long, config: CaptureConfig, onDone: (Int) -> Unit) {
        if (!hasMicPermission()) { onDone(ModStatus.PERMISSION_DENIED.code); return }
        if (config.channels !in 1..2 || !capturing.compareAndSet(false, true)) { onDone(ModStatus.INVALID_ARG.code); return }
        val sr = if (config.sampleRate == 0) 16_000 else config.sampleRate
        val chMask = if (config.channels == 2) AndroidAudioFormat.CHANNEL_IN_STEREO else AndroidAudioFormat.CHANNEL_IN_MONO
        val minBuf = AudioRecord.getMinBufferSize(sr, chMask, AndroidAudioFormat.ENCODING_PCM_16BIT).coerceAtLeast(2048)
        val rec = try { AudioRecord(MediaRecorder.AudioSource.MIC, sr, chMask, AndroidAudioFormat.ENCODING_PCM_16BIT, minBuf) }
            catch (_: SecurityException) { capturing.set(false); onDone(ModStatus.PERMISSION_DENIED.code); return }
        if (rec.state != AudioRecord.STATE_INITIALIZED) { rec.release(); capturing.set(false); onDone(ModStatus.IO_ERROR.code); return }
        captureRate = sr; captureChannels = config.channels; captureOut = ByteArrayOutputStream(); activeRecord = rec
        val intervalMs = config.meterIntervalMs.coerceAtLeast(16).toLong()
        captureThread = Thread({
            val buf = ShortArray(minBuf / 2); var lastMeter = 0L; rec.startRecording()
            try {
                while (capturing.get()) {
                    val n = rec.read(buf, 0, buf.size); if (n <= 0) continue
                    var sumSq = 0.0; var peak = 0f; var clipped = false
                    synchronized(captureOut) {
                        for (i in 0 until n) {
                            val v = buf[i].toInt(); if (v == Short.MAX_VALUE.toInt() || v == Short.MIN_VALUE.toInt()) clipped = true
                            captureOut.write(v and 0xFF); captureOut.write((v ushr 8) and 0xFF)
                            val f = (v / 32768f).coerceIn(-1f, 1f); val a = abs(f); if (a > peak) peak = a; sumSq += (f * f).toDouble()
                        }
                    }
                    val now = System.currentTimeMillis()
                    if (now - lastMeter >= intervalMs) {
                        lastMeter = now
                        val dur = ((captureOut.size().toLong() / (2L * captureChannels)) * 1000L / captureRate).toInt()
                        onMeter(MeterReading(sqrt(sumSq / n).toFloat().coerceIn(0f, 1f), peak.coerceIn(0f, 1f), dur, clipped, 0, 0))
                    }
                }
            } finally { stopAndReleaseRecord(rec) }
        }, "nv-audio-capture").apply { start() }
        onDone(ModStatus.OK.code)
    }

    private fun stopAndReleaseRecord(rec: AudioRecord) = synchronized(recordLock) {
        if (activeRecord === rec) activeRecord = null
        runCatching { if (rec.recordingState == AudioRecord.RECORDSTATE_RECORDING) rec.stop() }
        runCatching { rec.release() }
    }

    override fun stopCapture(surfaceToken: Long, requestId: Long, onDone: (Int, CapturedAudio?) -> Unit) {
        if (!capturing.compareAndSet(true, false)) { onDone(ModStatus.INVALID_ARG.code, null); return }
        activeRecord?.let { runCatching { it.stop() } }
        captureThread?.join(2000); captureThread = null
        activeRecord?.let { stopAndReleaseRecord(it) }
        val bytes = synchronized(captureOut) { captureOut.toByteArray() }
        val dur = ((bytes.size.toLong() / (2L * captureChannels)) * 1000L / captureRate).toInt()
        onDone(ModStatus.OK.code, CapturedAudio(AudioFormat.PcmI16, captureRate, captureChannels, dur, bytes))
    }

    override fun startSpeech(surfaceToken: Long, requestId: Long, config: SpeechConfig, onDone: (Int) -> Unit) {
        if (!SpeechRecognizer.isRecognitionAvailable(context)) { onDone(ModStatus.UNSUPPORTED.code); return }
        if (!hasMicPermission()) { onDone(ModStatus.PERMISSION_DENIED.code); return }
        main.post {
            speechRecognizer?.destroy()
            val sr = SpeechRecognizer.createSpeechRecognizer(context)
            sr.setRecognitionListener(object : RecognitionListener {
                override fun onReadyForSpeech(p: Bundle?) = Unit; override fun onBeginningOfSpeech() = Unit
                override fun onRmsChanged(r: Float) = Unit; override fun onBufferReceived(b: ByteArray?) = Unit
                override fun onEndOfSpeech() = Unit; override fun onEvent(t: Int, p: Bundle?) = Unit
                override fun onError(e: Int) {
                    val st = if (e == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) SpeechStatus.Denied else SpeechStatus.Unavailable
                    onSpeech(SpeechResult("", 0f, true, st))
                }
                override fun onResults(b: Bundle?) = emitSpeech(b, true)
                override fun onPartialResults(b: Bundle?) = emitSpeech(b, false)
            })
            val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
                putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, config.interimResults)
                putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, config.onDeviceOnly)
                if (config.locale.isNotEmpty()) putExtra(RecognizerIntent.EXTRA_LANGUAGE, config.locale)
            }
            speechRecognizer = sr; sr.startListening(intent); onDone(ModStatus.OK.code)
        }
    }
    private fun emitSpeech(b: Bundle?, isFinal: Boolean) {
        val text = b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull() ?: return
        onSpeech(SpeechResult(text, b.getFloatArray(SpeechRecognizer.CONFIDENCE_SCORES)?.firstOrNull() ?: 0f, isFinal, if (isFinal) SpeechStatus.Final else SpeechStatus.Listening))
    }
    override fun stopSpeech(surfaceToken: Long) { main.post { speechRecognizer?.stopListening(); speechRecognizer?.destroy(); speechRecognizer = null } }
    override fun close() {
        capturing.set(false); activeRecord?.let { runCatching { it.stop() } }
        captureThread?.join(500); activeRecord?.let { stopAndReleaseRecord(it) }
        if (Looper.myLooper() == Looper.getMainLooper()) { speechRecognizer?.destroy(); speechRecognizer = null }
        else { main.post { speechRecognizer?.destroy(); speechRecognizer = null } }
        clips.values.forEach { it.player.release(); it.file.delete() }; clips.clear(); clearNowPlaying(0)
    }
}
