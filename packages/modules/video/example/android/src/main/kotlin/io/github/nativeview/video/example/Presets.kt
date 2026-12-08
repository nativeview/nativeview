package io.github.nativeview.video.example

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvVideoPolicy
import io.github.nativeview.video.UriPolicy
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import java.util.Locale

enum class DriverMode(val tagKey: String, val label: String) {
    Offline("offline", "Offline Driver"),
    MediaPlayer("mediaplayer", "Android MediaPlayer"),
}

data class SourcePreset(
    val tagKey: String,
    val label: String,
    val uri: String,
    val summary: String,
)

data class ResizeOption(
    val tagKey: String,
    val label: String,
    val mode: Int,
)

data class RateOption(
    val tagKey: String,
    val label: String,
    val rate: Float,
)

data class VolumeOption(
    val tagKey: String,
    val label: String,
    val volume: Float,
)

enum class PolicyProbe(val tagKey: String, val label: String) {
    JavascriptScheme("javascript", "Probe: javascript:"),
    BareFileScheme("file", "Probe: file:"),
    DataScheme("data", "Probe: data:"),
    BlobScheme("blob", "Probe: blob:"),
    MissingAuthority("missing_host", "Probe: Empty Host"),
    EmbeddedNul("embedded_nul", "Probe: Embedded NUL"),
    ControlChars("control_chars", "Probe: CRLF URI"),
    OversizedUri("oversized_uri", "Probe: Oversized URI"),
    ZeroRate("rate_zero", "Probe: Rate 0.0x"),
    NegativeRate("rate_neg", "Probe: Rate -1.0x"),
    NanRate("rate_nan", "Probe: Rate NaN"),
    InfiniteRate("rate_inf", "Probe: Rate +Inf"),
    NanVolume("vol_nan", "Probe: Vol NaN"),
    PositiveInfinityVolume("vol_pos_inf", "Probe: Vol +Inf"),
    NegativeInfinityVolume("vol_neg_inf", "Probe: Vol -Inf"),
}

enum class ClampProbe(val tagKey: String, val label: String) {
    LowVolume("clamp_vol_low", "Clamp: Vol -0.1 -> 0.0"),
    HighVolume("clamp_vol_high", "Clamp: Vol 1.5 -> 1.0"),
    LowRate("clamp_rate_low", "Clamp: Rate 0.01x -> min"),
    HighRate("clamp_rate_high", "Clamp: Rate 32.0x -> max"),
}

object Presets {
    const val DEFAULT_SEEK_TARGET_MS: Long = 15_000L
    const val DEFAULT_VOLUME: Float = 0.8f
    const val DEFAULT_RATE: Float = 1.0f
    const val DEFAULT_PROGRESS_INTERVAL_MS: Int = 500

    val safeSources: List<SourcePreset> = listOf(
        SourcePreset(
            tagKey = "https_mp4",
            label = "HTTPS MP4",
            uri = "https://cdn.nativeview.org/demo/intro.mp4",
            summary = "Safe HTTPS MP4 source accepted by UriPolicy.",
        ),
        SourcePreset(
            tagKey = "https_hls",
            label = "HTTPS HLS",
            uri = "https://cdn.nativeview.org/demo/live.m3u8",
            summary = "Safe HTTPS HLS playlist URL accepted by UriPolicy.",
        ),
        SourcePreset(
            tagKey = "file_local",
            label = "file:// Local",
            uri = "file:///tmp/nativeview-demo.mp4",
            summary = "Safe native file:// path allowed on Android.",
        ),
        SourcePreset(
            tagKey = "empty_idle",
            label = "Idle (Empty)",
            uri = "",
            summary = "Empty source creates an idle session with zero network I/O.",
        ),
    )

    val resizeOptions: List<ResizeOption> = listOf(
        ResizeOption("contain", "Contain", VideoResizeMode.CONTAIN),
        ResizeOption("cover", "Cover", VideoResizeMode.COVER),
        ResizeOption("fill", "Fill", VideoResizeMode.FILL),
    )

    val rateOptions: List<RateOption> = listOf(
        RateOption("0_5", "0.5x", 0.5f),
        RateOption("1_0", "1.0x", 1.0f),
        RateOption("1_5", "1.5x", 1.5f),
        RateOption("2_0", "2.0x", 2.0f),
    )

    val volumeOptions: List<VolumeOption> = listOf(
        VolumeOption("0", "Vol 0%", 0.0f),
        VolumeOption("50", "Vol 50%", 0.5f),
        VolumeOption("100", "Vol 100%", 1.0f),
    )

    fun policySummary(): String {
        val maxUriBytes = NvVideoPolicy.VIDEO_MAX_URI_BYTES
        val maxUriKib = maxUriBytes / 1024
        val minRate = UriPolicy.minPlaybackRate
        val maxRate = UriPolicy.maxPlaybackRate
        return String.format(
            Locale.US,
            "Policy (NvVideoPolicy): maxUri=%d KiB (%d B) | rate=[%.4fx..%.1fx] | vol=[0.0..1.0]",
            maxUriKib,
            maxUriBytes,
            minRate,
            maxRate,
        )
    }

    fun oversizedUri(fillChar: Char = 'a'): String =
        "https://example.com/" + fillChar.toString().repeat(NvVideoPolicy.VIDEO_MAX_URI_BYTES)

    fun resizeModeLabel(mode: Int): String = when (mode) {
        VideoResizeMode.CONTAIN -> "CONTAIN"
        VideoResizeMode.COVER -> "COVER"
        VideoResizeMode.FILL -> "FILL"
        else -> "UNKNOWN($mode)"
    }

    fun statusName(code: Int): String =
        WireCodec.ModStatus.entries.firstOrNull { it.code == code }?.name ?: "STATUS_$code"

    fun formatError(error: Exception): String {
        if (error is WireCodec.DirectException) {
            val status = statusName(error.statusCode())
            val detail = error.message?.takeIf { it.isNotBlank() }
            return if (detail != null) "$status: $detail" else status
        }
        return error.message ?: error.javaClass.simpleName
    }
}
