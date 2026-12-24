package io.github.nativeview.android;

import android.view.HapticFeedbackConstants;
import android.view.View;

import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * The haptics of a press-drag-release over a menu, native or drawn from scene nodes: core asks for
 * them in the {@code POINTER_OUTCOME_*} bits of a dispatched sample.
 */
public final class NvScrubHaptics {
    private NvScrubHaptics() {}

    public static void perform(View view, int outcome) {
        if ((outcome & NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_SELECTION) != 0) selection(view);
        if ((outcome & NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_IMPACT) != 0) impact(view);
    }

    /** The contact entered a target. */
    public static void selection(View view) {
        view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK);
    }

    /** The release activated a target. */
    public static void impact(View view) {
        view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK);
    }
}
