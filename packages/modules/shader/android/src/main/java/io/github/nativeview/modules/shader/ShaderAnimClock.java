package io.github.nativeview.modules.shader;

/**
 * Monotonic per-node animation clock matching Rust/C++ {@code ShaderPaintState} and Apple
 * {@code NvShaderSwiftUIPaintComponent}:
 * <ul>
 *   <li>When {@code SHADER_FLAG_ANIMATE} is clear, returns sanitized {@code baseTimeS}.</li>
 *   <li>When {@code SHADER_FLAG_PAUSED} toggles on, accumulates elapsed monotonic time and freezes.</li>
 *   <li>When {@code baseTimeS} changes, resets accumulated elapsed time to {@code 0}.</li>
 * </ul>
 */
public final class ShaderAnimClock {
    private boolean reduced;
    private int authoredFlags;

    /** Reconcile an OS change immediately, without a new row or a draw pass. */
    public boolean setReducedMotion(boolean value, long nowMs) {
        if (value == reduced) return startedAtMs >= 0L;
        reduced = value;
        return initialized && sync(baseTimeS, authoredFlags, nowMs);
    }

    private boolean initialized;
    private int baseTimeBits;
    private float baseTimeS;
    private double accumulatedS;
    private long startedAtMs = -1L;

    /**
     * Synchronizes clock state from table fields at monotonic timestamp {@code nowMs}.
     *
     * @return {@code true} when the shader is actively running ({@code animate && !paused}).
     */
    public boolean sync(float rowTimeS, int shaderFlags, long nowMs) {
        authoredFlags = shaderFlags;
        final float base = ShaderUniforms.sanitizeF32(rowTimeS);
        final int baseBits = Float.floatToRawIntBits(base);
        if (!ShaderFlags.isAnimate(shaderFlags)) {
            initialized = true;
            baseTimeBits = baseBits;
            baseTimeS = base;
            accumulatedS = 0.0;
            startedAtMs = -1L;
            return false;
        }
        final boolean paused = reduced || ShaderFlags.isPaused(shaderFlags);
        if (!initialized || baseTimeBits != baseBits) {
            initialized = true;
            baseTimeBits = baseBits;
            baseTimeS = base;
            accumulatedS = 0.0;
            startedAtMs = paused ? -1L : nowMs;
        } else if (paused) {
            if (startedAtMs >= 0L) {
                if (nowMs >= startedAtMs) {
                    accumulatedS += (nowMs - startedAtMs) * 0.001;
                }
                startedAtMs = -1L;
            }
        } else if (startedAtMs < 0L) {
            startedAtMs = nowMs;
        }
        return !paused;
    }

    /** Resolves effective {@code iTime} in seconds at monotonic timestamp {@code nowMs}. */
    public float resolveTimeS(int shaderFlags, long nowMs) {
        if (!ShaderFlags.isAnimate(shaderFlags)) {
            return baseTimeS;
        }
        double elapsed = accumulatedS;
        if (!ShaderFlags.isPaused(shaderFlags) && startedAtMs >= 0L && nowMs >= startedAtMs) {
            elapsed += (nowMs - startedAtMs) * 0.001;
        }
        return ShaderUniforms.sanitizeF32(baseTimeS + (float) elapsed);
    }

    public void reset() {
        authoredFlags = 0;
        initialized = false;
        baseTimeBits = 0;
        baseTimeS = 0f;
        accumulatedS = 0.0;
        startedAtMs = -1L;
    }
}
