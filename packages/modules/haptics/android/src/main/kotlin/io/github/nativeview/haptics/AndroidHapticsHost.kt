package io.github.nativeview.haptics

import android.app.Activity
import android.content.Context
import android.os.Build
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.HapticFeedbackConstants
import android.view.View
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.HapticsProvider
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.InteractionHaptic
import io.github.nativeview.hybrid.NotificationHaptic
import java.lang.ref.WeakReference
import java.util.concurrent.ConcurrentHashMap

/**
 * Optional toolkit performer (e.g. Jetpack Compose `LocalHapticFeedback` bridging `HapticStyle` to
 * `HapticFeedbackType`) checked ahead of `View.performHapticFeedback` and `Vibrator`.
 */
fun interface HapticStylePerformer {
    /** Returns `true` when the performer handled [style] for [surfaceToken]. */
    fun perform(surfaceToken: Long, style: HapticStyle): Boolean
}

/**
 * Native Android Direct-FFI haptics leaf.
 *
 * Dispatch priority:
 * 1. Attached toolkit [HapticStylePerformer] (e.g. Compose `LocalHapticFeedback` with
 *    `HapticFeedbackType.ToggleOn` / `ToggleOff` / `LongPress` / `Confirm` / `Reject` /
 *    `SegmentTick` / `VirtualKey` / `KeyboardTap`).
 * 2. Attached surface [View] (or attached [Activity]'s `window.decorView`) via
 *    [View.performHapticFeedback] — requires **no `VIBRATE` permission** and respects the user's
 *    system touch-feedback setting.
 * 3. `VibratorManager` / `Vibrator` (`VibrationEffect.createPredefined` / `createOneShot`) when no
 *    [View] is attached or on API < 30 for `Notification` styles (`CONFIRM` / `REJECT` were added
 *    in API 30). Honestly raises [WireCodec.ModStatus.UNSUPPORTED] when hardware has no vibrator.
 */
class AndroidHapticsHost(
    context: Context,
    activity: Activity? = null,
) : HapticsProvider {
    private val appContext: Context = context.applicationContext ?: context
    private val surfaceViews = ConcurrentHashMap<Long, WeakReference<View>>()

    @Volatile
    private var activityRef: WeakReference<Activity>? = activity?.let(::WeakReference)

    @Volatile
    private var performer: HapticStylePerformer? = null

    /** Binds or clears the active [Activity] whose `window.decorView` serves as default haptic view. */
    fun attachActivity(activity: Activity?) {
        activityRef = activity?.let(::WeakReference)
    }

    /** Binds a per-surface [View] for [View.performHapticFeedback] dispatch. */
    fun attachView(surfaceToken: Long, view: View) {
        surfaceViews[surfaceToken] = WeakReference(view)
    }

    /** Detaches a previously bound surface [View]. */
    fun detachView(surfaceToken: Long) {
        surfaceViews.remove(surfaceToken)
    }

    /** Binds or clears a toolkit-level [HapticStylePerformer] (e.g. Compose `LocalHapticFeedback`). */
    fun attachPerformer(performer: HapticStylePerformer?) {
        this.performer = performer
    }

    @Suppress("DEPRECATION")
    private fun findVibrator(): Vibrator? {
        val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            (appContext.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager)?.defaultVibrator
                ?: (appContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator)
        } else {
            appContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
        return vibrator?.takeIf { it.hasVibrator() }
    }

    private fun requireVibrator(): Vibrator {
        return findVibrator() ?: throw DirectException(
            WireCodec.ModStatus.UNSUPPORTED.code,
            "device has no vibrator",
        )
    }

    private fun resolveView(surfaceToken: Long): View? {
        val ref = surfaceViews[surfaceToken]
        val bound = ref?.get()
        if (bound != null) return bound
        if (ref != null) surfaceViews.remove(surfaceToken, ref)
        return activityRef?.get()?.window?.peekDecorView()
            ?: activityRef?.get()?.window?.decorView
    }

    private fun tryPerformOnView(surfaceToken: Long, style: HapticStyle): Boolean {
        val constant = viewFeedbackConstant(style, Build.VERSION.SDK_INT) ?: return false
        val view = resolveView(surfaceToken) ?: return false
        val mainLooper = Looper.getMainLooper()
        if (mainLooper != null && Looper.myLooper() != mainLooper) {
            // Off-main-thread Direct-FFI call: dispatch onto the view's UI thread safely.
            view.post { view.performHapticFeedback(constant) }
            return true
        }
        val performed = view.performHapticFeedback(constant)
        if (!performed && findVibrator() == null) {
            throw DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "device has no vibrator",
            )
        }
        // When hardware has a vibrator and `performHapticFeedback` returns false, the user disabled
        // system touch haptics — honor their preference instead of bypassing via `Vibrator`.
        return true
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
            throw DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "VIBRATE permission denied: ${e.message}",
            )
        }
    }

    private fun dispatch(
        surfaceToken: Long,
        style: HapticStyle,
        predefinedId: Int,
        durationMs: Long,
        amplitude: Int,
    ) {
        if (performer?.perform(surfaceToken, style) == true) return
        if (tryPerformOnView(surfaceToken, style)) return
        playPredefinedOrOneShot(predefinedId, durationMs, amplitude)
    }

    override fun impact(surfaceToken: Long, style: ImpactStyle) {
        when (style) {
            ImpactStyle.Light -> dispatch(surfaceToken, HapticStyle.ImpactLight, VibrationEffect.EFFECT_TICK, 10L, 64)
            ImpactStyle.Soft -> dispatch(surfaceToken, HapticStyle.ImpactSoft, VibrationEffect.EFFECT_TICK, 12L, 80)
            ImpactStyle.Medium -> dispatch(surfaceToken, HapticStyle.ImpactMedium, VibrationEffect.EFFECT_CLICK, 18L, 140)
            ImpactStyle.Heavy -> dispatch(surfaceToken, HapticStyle.ImpactHeavy, VibrationEffect.EFFECT_HEAVY_CLICK, 28L, 220)
            ImpactStyle.Rigid -> dispatch(surfaceToken, HapticStyle.ImpactRigid, VibrationEffect.EFFECT_HEAVY_CLICK, 22L, 255)
        }
    }

    override fun notification(surfaceToken: Long, kind: NotificationHaptic) {
        when (kind) {
            NotificationHaptic.Success ->
                dispatch(surfaceToken, HapticStyle.NotificationSuccess, VibrationEffect.EFFECT_CLICK, 18L, 160)
            NotificationHaptic.Warning ->
                dispatch(surfaceToken, HapticStyle.NotificationWarning, VibrationEffect.EFFECT_DOUBLE_CLICK, 25L, 190)
            NotificationHaptic.Error ->
                dispatch(surfaceToken, HapticStyle.NotificationError, VibrationEffect.EFFECT_HEAVY_CLICK, 35L, 255)
        }
    }

    override fun selection(surfaceToken: Long) {
        dispatch(surfaceToken, HapticStyle.Selection, VibrationEffect.EFFECT_TICK, 8L, 64)
    }

    override fun interaction(surfaceToken: Long, kind: InteractionHaptic) {
        when (kind) {
            InteractionHaptic.ToggleOn ->
                dispatch(surfaceToken, HapticStyle.ToggleOn, VibrationEffect.EFFECT_CLICK, 14L, 128)
            InteractionHaptic.ToggleOff ->
                dispatch(surfaceToken, HapticStyle.ToggleOff, VibrationEffect.EFFECT_TICK, 10L, 80)
            InteractionHaptic.LongPress ->
                dispatch(surfaceToken, HapticStyle.LongPress, VibrationEffect.EFFECT_HEAVY_CLICK, 30L, 220)
        }
    }

    override fun prepare(surfaceToken: Long, style: HapticStyle) {
        // Android has no motor pre-warm API; succeed as a no-op whenever a performer, view, or
        // vibrator exists, and honestly report UNSUPPORTED on non-vibrating headless devices.
        if (performer != null || resolveView(surfaceToken) != null) return
        requireVibrator()
    }

    companion object {
        // Numeric constants from `android.view.HapticFeedbackConstants` for API 30/34 so mapping
        // stays testable across compile/runtime SDK versions.
        const val HAPTIC_CONFIRM = 16
        const val HAPTIC_REJECT = 17
        const val HAPTIC_TOGGLE_ON = 21
        const val HAPTIC_TOGGLE_OFF = 22
        const val HAPTIC_SEGMENT_TICK = 26

        /**
         * Maps [style] to its `View.performHapticFeedback` constant for [sdkInt], or `null` when
         * `Notification` styles on API < 30 should fall back to `Vibrator`.
         */
        @JvmStatic
        fun viewFeedbackConstant(style: HapticStyle, sdkInt: Int): Int? = when (style) {
            HapticStyle.Selection ->
                if (sdkInt >= 34) HAPTIC_SEGMENT_TICK else HapticFeedbackConstants.CLOCK_TICK
            HapticStyle.ImpactLight, HapticStyle.ImpactSoft ->
                HapticFeedbackConstants.KEYBOARD_TAP
            HapticStyle.ImpactMedium ->
                HapticFeedbackConstants.VIRTUAL_KEY
            HapticStyle.ImpactHeavy, HapticStyle.ImpactRigid, HapticStyle.LongPress ->
                HapticFeedbackConstants.LONG_PRESS
            HapticStyle.NotificationSuccess ->
                if (sdkInt >= 30) HAPTIC_CONFIRM else null
            HapticStyle.NotificationWarning, HapticStyle.NotificationError ->
                if (sdkInt >= 30) HAPTIC_REJECT else null
            HapticStyle.ToggleOn ->
                if (sdkInt >= 34) HAPTIC_TOGGLE_ON else HapticFeedbackConstants.VIRTUAL_KEY
            HapticStyle.ToggleOff ->
                if (sdkInt >= 34) HAPTIC_TOGGLE_OFF else HapticFeedbackConstants.CLOCK_TICK
        }
    }
}
