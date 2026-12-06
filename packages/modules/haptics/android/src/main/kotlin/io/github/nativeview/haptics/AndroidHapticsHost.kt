package io.github.nativeview.haptics

import android.content.Context
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HybridHapticsHost
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic

/**
 * Native Android Direct-FFI haptics leaf (`VibratorManager` / `Vibrator` + `VibrationEffect`).
 * Honestly raises [WireCodec.ModStatus.UNSUPPORTED] when hardware has no vibrator.
 */
class AndroidHapticsHost(context: Context) : HybridHapticsHost {
    private val appContext: Context = context.applicationContext ?: context

    @Suppress("DEPRECATION")
    private fun requireVibrator(): Vibrator {
        val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            (appContext.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager)?.defaultVibrator
                ?: (appContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator)
        } else {
            appContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
        if (vibrator == null || !vibrator.hasVibrator()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "device has no vibrator",
            )
        }
        return vibrator
    }

    @Suppress("DEPRECATION")
    private fun playPredefinedOrOneShot(predefinedId: Int, durationMs: Long, amplitude: Int) {
        val vibrator = requireVibrator()
        try {
            when {
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q -> {
                    vibrator.vibrate(VibrationEffect.createPredefined(predefinedId))
                }
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.O -> {
                    vibrator.vibrate(VibrationEffect.createOneShot(durationMs, amplitude))
                }
                else -> {
                    vibrator.vibrate(durationMs)
                }
            }
        } catch (e: SecurityException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "VIBRATE permission denied: ${e.message}",
            )
        }
    }

    override fun impact(surfaceToken: Long, style: ImpactStyle) {
        when (style) {
            ImpactStyle.Light -> playPredefinedOrOneShot(VibrationEffect.EFFECT_TICK, 10L, 64)
            ImpactStyle.Soft -> playPredefinedOrOneShot(VibrationEffect.EFFECT_TICK, 12L, 80)
            ImpactStyle.Medium -> playPredefinedOrOneShot(VibrationEffect.EFFECT_CLICK, 18L, 140)
            ImpactStyle.Heavy -> playPredefinedOrOneShot(VibrationEffect.EFFECT_HEAVY_CLICK, 28L, 220)
            ImpactStyle.Rigid -> playPredefinedOrOneShot(VibrationEffect.EFFECT_HEAVY_CLICK, 22L, 255)
        }
    }

    override fun notification(surfaceToken: Long, kind: NotificationHaptic) {
        when (kind) {
            NotificationHaptic.Success -> playPredefinedOrOneShot(VibrationEffect.EFFECT_CLICK, 18L, 160)
            NotificationHaptic.Warning -> playPredefinedOrOneShot(VibrationEffect.EFFECT_DOUBLE_CLICK, 25L, 190)
            NotificationHaptic.Error -> playPredefinedOrOneShot(VibrationEffect.EFFECT_HEAVY_CLICK, 35L, 255)
        }
    }

    override fun selection(surfaceToken: Long) {
        playPredefinedOrOneShot(VibrationEffect.EFFECT_TICK, 8L, 64)
    }

    override fun interaction(surfaceToken: Long, kind: InteractionHaptic) {
        when (kind) {
            InteractionHaptic.ToggleOn -> playPredefinedOrOneShot(VibrationEffect.EFFECT_CLICK, 14L, 128)
            InteractionHaptic.ToggleOff -> playPredefinedOrOneShot(VibrationEffect.EFFECT_TICK, 10L, 80)
            InteractionHaptic.LongPress -> playPredefinedOrOneShot(VibrationEffect.EFFECT_HEAVY_CLICK, 30L, 220)
        }
    }

    override fun prepare(surfaceToken: Long, style: HapticStyle) {
        requireVibrator()
    }
}
