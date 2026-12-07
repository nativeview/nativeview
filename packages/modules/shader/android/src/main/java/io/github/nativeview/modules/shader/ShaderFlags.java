package io.github.nativeview.modules.shader;

/** Bitflags carried by {@code nv.shader.shader_flags} (matching {@code packages/modules/shader/src/lib.rs}). */
public final class ShaderFlags {
    private ShaderFlags() {}

    /** Requests continuous {@code iTime} animation when not paused. */
    public static final int ANIMATE = 1 << 0;
    /** Clips shader output to the node's bounds and {@code Visual.border_radius}. */
    public static final int CLIP_TO_BOUNDS = 1 << 1;
    /** Freezes {@code iTime} animation while preserving the last rendered timestamp. */
    public static final int PAUSED = 1 << 2;
    /** Default {@code Shader.shader_flags}: clipped to bounds, static. */
    public static final int DEFAULT = CLIP_TO_BOUNDS;

    public static boolean isAnimate(int flags) {
        return (flags & ANIMATE) != 0;
    }

    public static boolean isClipToBounds(int flags) {
        return (flags & CLIP_TO_BOUNDS) != 0;
    }

    public static boolean isPaused(int flags) {
        return (flags & PAUSED) != 0;
    }

    public static boolean isRunning(int flags) {
        return isAnimate(flags) && !isPaused(flags);
    }
}
