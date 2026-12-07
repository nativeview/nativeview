package io.github.nativeview.modules.shader;

import io.github.nativeview.modules.shader.generated.NvShaderPolicy;

/** Bitflags carried by {@code nv.shader.shader_flags} (matching {@code packages/modules/shader/src/lib.rs}). */
public final class ShaderFlags {
    private ShaderFlags() {}

    /** Requests continuous {@code iTime} animation when not paused. */
    public static final int ANIMATE = NvShaderPolicy.SHADER_FLAG_ANIMATE;
    /** Clips shader output to the node's bounds and {@code Visual.border_radius}. */
    public static final int CLIP_TO_BOUNDS = NvShaderPolicy.SHADER_FLAG_CLIP_TO_BOUNDS;
    /** Freezes {@code iTime} animation while preserving the last rendered timestamp. */
    public static final int PAUSED = NvShaderPolicy.SHADER_FLAG_PAUSED;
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
