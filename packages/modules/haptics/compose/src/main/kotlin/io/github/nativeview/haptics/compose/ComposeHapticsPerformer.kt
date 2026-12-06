package io.github.nativeview.haptics.compose

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.haptics.HapticStylePerformer
import io.github.nativeview.hybrid.HapticStyle

/** Maps a `HapticsSpec` [HapticStyle] onto Jetpack Compose's [HapticFeedbackType]. */
fun composeHapticType(style: HapticStyle): HapticFeedbackType = when (style) {
    HapticStyle.Selection -> HapticFeedbackType.SegmentTick
    HapticStyle.ImpactLight, HapticStyle.ImpactSoft -> HapticFeedbackType.TextHandleMove
    HapticStyle.ImpactMedium -> HapticFeedbackType.VirtualKey
    HapticStyle.ImpactHeavy, HapticStyle.ImpactRigid, HapticStyle.LongPress -> HapticFeedbackType.LongPress
    HapticStyle.NotificationSuccess -> HapticFeedbackType.Confirm
    HapticStyle.NotificationWarning, HapticStyle.NotificationError -> HapticFeedbackType.Reject
    HapticStyle.ToggleOn -> HapticFeedbackType.ToggleOn
    HapticStyle.ToggleOff -> HapticFeedbackType.ToggleOff
}

/** Wraps Compose [HapticFeedback] as a [HapticStylePerformer] for [AndroidHapticsHost]. */
fun composeHapticPerformer(feedback: HapticFeedback): HapticStylePerformer =
    HapticStylePerformer { _, style ->
        feedback.performHapticFeedback(composeHapticType(style))
        true
    }

/** Binds [LocalHapticFeedback] onto [host] while this composable is in the composition. */
@Composable
fun BindComposeHaptics(host: AndroidHapticsHost?) {
    val feedback = LocalHapticFeedback.current
    DisposableEffect(host, feedback) {
        host?.attachPerformer(composeHapticPerformer(feedback))
        onDispose { host?.attachPerformer(null) }
    }
}
