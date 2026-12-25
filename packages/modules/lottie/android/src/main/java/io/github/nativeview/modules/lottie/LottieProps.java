package io.github.nativeview.modules.lottie;

import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.lottie.generated.NvLottiePolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/** Immutable decoded {@code nv.lottie} table row using single-source generated constants. */
public final class LottieProps {
    public static final LottieProps DEFAULTS = new LottieProps(
            0,
            true,
            NvLottieTables.Values.LottieLoopMode.LOOP,
            NvLottieTables.Values.LottieFit.CONTAIN,
            0,
            1f,
            -1f,
            -1f,
            -1f,
            -1f,
            0,
            false,
            0,
            0);

    public final int assetId;
    public final boolean playing;
    public final int loopMode;
    public final int fit;
    public final int flags;
    public final float speed;
    public final float progress;
    public final float startFrame;
    public final float endFrame;
    public final float reducedMotionFrame;
    public final int playSeq;
    public final boolean hasTint;
    public final int tintRgba;
    public final int slotsId;

    public LottieProps(
            boolean playing,
            int loopMode,
            int fit,
            int flags,
            float speed,
            float progress,
            float startFrame,
            float endFrame,
            float reducedMotionFrame,
            int playSeq) {
        this(
                0,
                playing,
                loopMode,
                fit,
                flags,
                speed,
                progress,
                startFrame,
                endFrame,
                reducedMotionFrame,
                playSeq,
                false,
                0,
                0);
    }

    public LottieProps(
            boolean playing,
            int loopMode,
            int fit,
            int flags,
            float speed,
            float progress,
            float startFrame,
            float endFrame,
            float reducedMotionFrame,
            int playSeq,
            boolean hasTint,
            int tintRgba) {
        this(
                0,
                playing,
                loopMode,
                fit,
                flags,
                speed,
                progress,
                startFrame,
                endFrame,
                reducedMotionFrame,
                playSeq,
                hasTint,
                tintRgba,
                0);
    }

    public LottieProps(
            int assetId,
            boolean playing,
            int loopMode,
            int fit,
            int flags,
            float speed,
            float progress,
            float startFrame,
            float endFrame,
            float reducedMotionFrame,
            int playSeq) {
        this(
                assetId,
                playing,
                loopMode,
                fit,
                flags,
                speed,
                progress,
                startFrame,
                endFrame,
                reducedMotionFrame,
                playSeq,
                false,
                0,
                0);
    }

    public LottieProps(
            int assetId,
            boolean playing,
            int loopMode,
            int fit,
            int flags,
            float speed,
            float progress,
            float startFrame,
            float endFrame,
            float reducedMotionFrame,
            int playSeq,
            boolean hasTint,
            int tintRgba,
            int slotsId) {
        this.assetId = assetId;
        this.playing = playing;
        this.loopMode = loopMode;
        this.fit = fit;
        this.flags = flags;
        this.speed = Float.isFinite(speed) ? Math.max(-16f, Math.min(16f, speed)) : 1f;
        this.progress = Float.isFinite(progress) ? progress : -1f;
        this.startFrame = Float.isFinite(startFrame) ? startFrame : -1f;
        this.endFrame = Float.isFinite(endFrame) ? endFrame : -1f;
        this.reducedMotionFrame = Float.isFinite(reducedMotionFrame) ? reducedMotionFrame : -1f;
        this.playSeq = playSeq;
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
        this.slotsId = slotsId;
    }

    public boolean isReducedMotion() {
        return (flags & NvLottiePolicy.LOTTIE_FLAG_REDUCED_MOTION) != 0;
    }

    public boolean isMirrorDirectional() {
        return (flags & NvLottiePolicy.LOTTIE_FLAG_MIRROR_DIRECTIONAL) != 0;
    }

    public boolean isInheritTextColor() {
        return (flags & NvLottiePolicy.LOTTIE_FLAG_INHERIT_TEXT_COLOR) != 0;
    }

    public boolean hasScrub() {
        return Float.isFinite(progress) && progress >= 0f;
    }

    public LottieProps withSegment(float nextStartFrame, float nextEndFrame, boolean nextPlaying, int nextPlaySeq) {
        return new LottieProps(
                assetId,
                nextPlaying,
                loopMode,
                fit,
                flags,
                speed,
                -1f,
                nextStartFrame,
                nextEndFrame,
                reducedMotionFrame,
                nextPlaySeq,
                hasTint,
                tintRgba,
                slotsId);
    }

    public static LottieProps decode(TableReader table, int row) {
        final int assetId = table.u32(row, NvLottieTables.Lottie.ASSET);
        final boolean playing = table.bool(row, NvLottieTables.Lottie.PLAYING);
        final int loopMode = table.u32(row, NvLottieTables.Lottie.LOOP_MODE);
        final int fit = table.u32(row, NvLottieTables.Lottie.FIT);
        final int flags = table.u32(row, NvLottieTables.Lottie.LOTTIE_FLAGS);
        final float speed = table.f32(row, NvLottieTables.Lottie.SPEED);
        final float progress = table.f32(row, NvLottieTables.Lottie.PROGRESS);
        final float startFrame = table.f32(row, NvLottieTables.Lottie.START_FRAME);
        final float endFrame = table.f32(row, NvLottieTables.Lottie.END_FRAME);
        final float reducedMotionFrame = table.f32(row, NvLottieTables.Lottie.REDUCED_MOTION_FRAME);
        final int playSeq = table.u32(row, NvLottieTables.Lottie.PLAY_SEQ);
        final boolean hasTint = table.isPresent(row, NvLottieTables.Lottie.TINT);
        final int tintRgba = hasTint ? table.color(row, NvLottieTables.Lottie.TINT) : 0;
        final int slotsId = table.u32(row, NvLottieTables.Lottie.SLOTS);
        return new LottieProps(
                assetId,
                playing,
                loopMode,
                fit,
                flags,
                speed,
                progress,
                startFrame,
                endFrame,
                reducedMotionFrame,
                playSeq,
                hasTint,
                tintRgba,
                slotsId);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof LottieProps)) return false;
        final LottieProps p = (LottieProps) o;
        return assetId == p.assetId
                && playing == p.playing
                && loopMode == p.loopMode
                && fit == p.fit
                && flags == p.flags
                && Float.compare(speed, p.speed) == 0
                && Float.compare(progress, p.progress) == 0
                && Float.compare(startFrame, p.startFrame) == 0
                && Float.compare(endFrame, p.endFrame) == 0
                && Float.compare(reducedMotionFrame, p.reducedMotionFrame) == 0
                && playSeq == p.playSeq
                && hasTint == p.hasTint
                && tintRgba == p.tintRgba
                && slotsId == p.slotsId;
    }

    @Override
    public int hashCode() {
        int h = assetId;
        h = 31 * h + (playing ? 1 : 0);
        h = 31 * h + loopMode;
        h = 31 * h + fit;
        h = 31 * h + flags;
        h = 31 * h + Float.floatToIntBits(speed);
        h = 31 * h + Float.floatToIntBits(progress);
        h = 31 * h + Float.floatToIntBits(startFrame);
        h = 31 * h + Float.floatToIntBits(endFrame);
        h = 31 * h + Float.floatToIntBits(reducedMotionFrame);
        h = 31 * h + playSeq;
        h = 31 * h + (hasTint ? 1 : 0);
        h = 31 * h + tintRgba;
        h = 31 * h + slotsId;
        return h;
    }
}
