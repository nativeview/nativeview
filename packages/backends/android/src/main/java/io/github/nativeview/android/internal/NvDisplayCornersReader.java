package io.github.nativeview.android.internal;

import android.annotation.TargetApi;
import android.os.Build;
import android.view.RoundedCorner;
import android.view.WindowInsets;

import io.github.nativeview.host.WindowEvents;

import java.util.Arrays;

/**
 * Pure Android SDK ({@code minSdk 24}) display-corner reader: isolates all API 31
 * {@code RoundedCorner} references inside {@link Api31} so ART on API 24–30 never triggers class
 * verification failures, masks radii to surface bounds in window coordinates, and publishes
 * deduplicated {@code NV_EVENT_WINDOW_DISPLAY_CORNERS} events with zero steady-state allocations.
 */
public final class NvDisplayCornersReader {
    private final float[] rawCornersPx = new float[4];
    private final float[] cornersDp = new float[4];
    private boolean active;

    /** Reads API 31+ hardware corner radii in px into {@code outTlTrBrBl} (0 on API &lt; 31). */
    public static void readRoundedCornersPx(WindowInsets insets, float[] outTlTrBrBl) {
        if (outTlTrBrBl == null || outTlTrBrBl.length < 4) return;
        if (Build.VERSION.SDK_INT >= 31 && insets != null) {
            Api31.readRoundedCornersPx(insets, outTlTrBrBl);
        } else {
            Arrays.fill(outTlTrBrBl, 0, 4, 0f);
        }
    }

    /** Updates latched hardware corner radii from {@code insets} and enables publishing. */
    public void updateFromInsets(WindowInsets insets) {
        active = true;
        readRoundedCornersPx(insets, rawCornersPx);
    }

    /** Clears latched corner radii when the observed view detaches from its window. */
    public void forget() {
        active = false;
        Arrays.fill(rawCornersPx, 0f);
    }

    /** Masks latched corners to {@code place} ({@code [winW, winH, sx, sy, sw, sh]} px) and publishes. */
    public void report(int[] place, float density, WindowEvents.InsetsPublisher publisher) {
        if (!active) return;
        final float d = density > 0f && Float.isFinite(density) ? density : 1f;
        for (int i = 0; i < 4; i++) cornersDp[i] = rawCornersPx[i] / d;
        WindowEvents.maskDisplayCornersForSurface(
                cornersDp,
                place[0] / d, place[1] / d,
                place[2] / d, place[3] / d, place[4] / d, place[5] / d,
                cornersDp);
        publisher.displayCorners(cornersDp[0], cornersDp[1], cornersDp[2], cornersDp[3], false);
    }

    /** Isolated API 31+ helper so older Android runtimes never load or verify {@link RoundedCorner}. */
    @TargetApi(31)
    private static final class Api31 {
        static void readRoundedCornersPx(WindowInsets insets, float[] outTlTrBrBl) {
            outTlTrBrBl[0] = radiusPx(insets.getRoundedCorner(RoundedCorner.POSITION_TOP_LEFT));
            outTlTrBrBl[1] = radiusPx(insets.getRoundedCorner(RoundedCorner.POSITION_TOP_RIGHT));
            outTlTrBrBl[2] = radiusPx(insets.getRoundedCorner(RoundedCorner.POSITION_BOTTOM_RIGHT));
            outTlTrBrBl[3] = radiusPx(insets.getRoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT));
        }

        private static float radiusPx(RoundedCorner rc) {
            return rc != null ? rc.getRadius() : 0f;
        }
    }
}
