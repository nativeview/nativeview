package io.github.nativeview.host;

/**
 * Sizes a leaf realized by a real toolkit control (a {@code Spinner}, a segmented button row):
 * the control's own natural size when its toolkit can measure it, else the shared content measure
 * at the last native height the control reported (the policy height until it has reported one).
 * One instance per component; mirrors the Apple {@code probe_native_*} measurers.
 *
 * <p>The probe runs on the layout (owner) thread and must return {@code false} wherever its
 * toolkit cannot measure (off the UI thread, without a {@code Context}); the cached height is
 * thread-safe so a later off-thread fallback still matches the control the toolkit draws.
 */
public final class NativeLeafMeasurer {
    /** Measures the real control for {@code in}. */
    public interface Probe {
        /**
         * Writes the control's natural border-box {@code [width, height, minWidth]} in logical dp to
         * {@code outBox}; returns {@code false} when the toolkit cannot measure it here.
         */
        boolean measure(LeafMeasure.Input in, float[] outBox);
    }

    /** The shared content measure, at least {@code minHeight} tall. */
    public interface Fallback {
        boolean measure(LeafMeasure.Input in, float minHeight, float[] outWh);
    }

    private static final ThreadLocal<float[]> PROBE_BOX = ThreadLocal.withInitial(() -> new float[3]);

    private final float defaultHeight;
    private volatile float lastHeight;

    /** {@code defaultHeight}: the fallback height before any probe succeeded (the policy height). */
    public NativeLeafMeasurer(float defaultHeight) {
        this.defaultHeight = defaultHeight;
    }

    /** Last native height a probe reported, else the default height. */
    public float fallbackHeight() {
        final float h = lastHeight;
        return h > 0f ? h : defaultHeight;
    }

    /**
     * Measures {@code in} into {@code outWh} (content box, logical dp). Visual children defer
     * ({@code false}) without probing.
     */
    public boolean measure(LeafMeasure.Input in, Probe probe, Fallback fallback, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final float[] box = PROBE_BOX.get();
        box[0] = 0f;
        box[1] = 0f;
        box[2] = 0f;
        if (probe.measure(in, box) && Float.isFinite(box[0]) && Float.isFinite(box[1])
                && box[0] > 0f && box[1] > 0f) {
            final float w = (float) Math.ceil(box[0]);
            final float h = (float) Math.ceil(box[1]);
            lastHeight = h;
            return LeafMeasure.clampedBox(in, w, h, Math.min(w, LeafMeasure.clampNonNeg(box[2])), outWh);
        }
        return fallback.measure(in, fallbackHeight(), outWh);
    }
}
