package io.github.nativeview.modules.particles;

import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.particles.generated.NvParticlesPolicy;
import io.github.nativeview.modules.particles.generated.NvParticlesTables;

/**
 * Decoded {@code nv.particles} row backed by single-source {@link NvParticlesPolicy} defaults.
 */
public final class ParticlesProps {
    public final int shape;
    public final int emitterShape;
    public final int mode;
    public final int flags;
    public final int burstSeq;
    public final int count;
    public final float birthRate;
    public final float lifetimeS;
    public final float velocity;
    public final float spreadRad;
    public final float directionRad;
    public final float gravity;
    public final float drag;
    public final float spinSpeedRad;
    public final float scale;
    public final float originX;
    public final float originY;
    public final int paletteLen;
    public final int[] palette;

    private static float clampFinite(float v, float lo, float hi, float fallback) {
        if (!Float.isFinite(v)) return fallback;
        return Math.max(lo, Math.min(hi, v));
    }

    public ParticlesProps(
            int shape,
            int emitterShape,
            int mode,
            int flags,
            int burstSeq,
            int count,
            float birthRate,
            int lifetimeMs,
            float velocity,
            float spreadDeg,
            float directionDeg,
            float gravity,
            float drag,
            float spinSpeedDeg,
            float scale,
            float originX,
            float originY,
            int paletteLen,
            int[] palette) {
        this.shape = shape;
        this.emitterShape = emitterShape;
        this.mode = mode;
        this.flags = flags;
        this.burstSeq = burstSeq;
        this.count = Math.max(1, Math.min(NvParticlesPolicy.PARTICLES_MAX_POOL_CAPACITY,
                count > 0 ? count : NvParticlesPolicy.PARTICLES_DEFAULT_COUNT));
        this.birthRate = clampFinite(birthRate, 0.0f, 512.0f, (float) NvParticlesPolicy.PARTICLES_DEFAULT_BIRTH_RATE);
        final int clampedLife = Math.max(100, Math.min(15000,
                lifetimeMs > 0 ? lifetimeMs : NvParticlesPolicy.PARTICLES_DEFAULT_LIFETIME_MS));
        this.lifetimeS = clampedLife * 0.001f;
        this.velocity = clampFinite(velocity, 0.0f, 2400.0f, (float) NvParticlesPolicy.PARTICLES_DEFAULT_VELOCITY_PX);
        final float sDeg = clampFinite(spreadDeg, 0.0f, 360.0f, (float) NvParticlesPolicy.PARTICLES_DEFAULT_SPREAD_DEG);
        final float dDeg = Float.isFinite(directionDeg) ? directionDeg : -90.0f;
        this.spreadRad = (float) (sDeg * (Math.PI / 180.0));
        this.directionRad = (float) (dDeg * (Math.PI / 180.0));
        this.gravity = clampFinite(gravity, -2000.0f, 4000.0f, (float) NvParticlesPolicy.PARTICLES_DEFAULT_GRAVITY_PX);
        this.drag = clampFinite(drag, 0.0f, 12.0f, NvParticlesPolicy.PARTICLES_DEFAULT_DRAG_PCT / 100.0f);
        final float spDeg = clampFinite(spinSpeedDeg, 0.0f, 2160.0f, (float) NvParticlesPolicy.PARTICLES_DEFAULT_SPIN_DEG);
        this.spinSpeedRad = (float) (spDeg * (Math.PI / 180.0));
        this.scale = clampFinite(scale, 0.2f, 6.0f, NvParticlesPolicy.PARTICLES_DEFAULT_SCALE_PCT / 100.0f);
        this.originX = clampFinite(originX, 0.0f, 1.0f, 0.5f);
        this.originY = clampFinite(originY, 0.0f, 1.0f, 0.5f);
        this.paletteLen = Math.max(1, Math.min(NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS, paletteLen));
        this.palette = palette != null && palette.length >= NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS
                ? palette
                : defaultPalette();
    }

    public boolean isReducedMotion() {
        return (flags & NvParticlesPolicy.PARTICLES_FLAG_REDUCED_MOTION) != 0;
    }

    public boolean isPaused() {
        return (flags & NvParticlesPolicy.PARTICLES_FLAG_PAUSED) != 0;
    }

    public boolean isStream() {
        return mode == NvParticlesTables.Values.EmissionMode.STREAM;
    }

    public boolean clipsToBounds() {
        return (flags & NvParticlesPolicy.PARTICLES_FLAG_CLIP_TO_BOUNDS) != 0;
    }

    public static int[] confettiPalette() {
        final int n = NvParticlesPolicy.PARTICLES_CONFETTI_PALETTE_RGBA_COUNT;
        final int[] out = new int[n];
        for (int i = 0; i < n; i++) {
            out[i] = (int) NvParticlesPolicy.particlesConfettiPaletteRgba(i);
        }
        return out;
    }

    public static int[] sparklePalette() {
        final int n = NvParticlesPolicy.PARTICLES_SPARKLE_PALETTE_RGBA_COUNT;
        final int[] out = new int[n];
        for (int i = 0; i < n; i++) {
            out[i] = (int) NvParticlesPolicy.particlesSparklePaletteRgba(i);
        }
        return out;
    }

    public static int[] coinPalette() {
        final int n = NvParticlesPolicy.PARTICLES_COIN_PALETTE_RGBA_COUNT;
        final int[] out = new int[n];
        for (int i = 0; i < n; i++) {
            out[i] = (int) NvParticlesPolicy.particlesCoinPaletteRgba(i);
        }
        return out;
    }

    public static int[] defaultPalette() {
        return confettiPalette();
    }

    public static ParticlesProps confetti() {
        return confetti(0);
    }

    public static ParticlesProps confetti(int burstSeq) {
        return new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.CONFETTI,
                NvParticlesTables.Values.EmitterShape.LINE,
                NvParticlesTables.Values.EmissionMode.BURST,
                0,
                burstSeq,
                72,
                28.0f,
                1700,
                380.0f,
                72.0f,
                -90.0f,
                460.0f,
                1.35f,
                300.0f,
                1.05f,
                0.5f,
                0.72f,
                NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS,
                confettiPalette());
    }

    public static ParticlesProps sparkles() {
        return sparkles(0);
    }

    public static ParticlesProps sparkles(int burstSeq) {
        return new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.SPARKLE,
                NvParticlesTables.Values.EmitterShape.CIRCLE,
                NvParticlesTables.Values.EmissionMode.BURST,
                0,
                burstSeq,
                48,
                20.0f,
                1250,
                110.0f,
                360.0f,
                -90.0f,
                -25.0f,
                1.8f,
                140.0f,
                1.15f,
                0.5f,
                0.5f,
                NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS,
                sparklePalette());
    }

    public static ParticlesProps celebrationBurst() {
        return celebrationBurst(0);
    }

    public static ParticlesProps celebrationBurst(int burstSeq) {
        return new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.STAR,
                NvParticlesTables.Values.EmitterShape.POINT,
                NvParticlesTables.Values.EmissionMode.BURST,
                0,
                burstSeq,
                96,
                36.0f,
                1600,
                340.0f,
                360.0f,
                -90.0f,
                300.0f,
                1.1f,
                260.0f,
                1.1f,
                0.5f,
                0.48f,
                NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS,
                confettiPalette());
    }

    public static ParticlesProps coinBurst() {
        return coinBurst(0);
    }

    public static ParticlesProps coinBurst(int burstSeq) {
        return new ParticlesProps(
                NvParticlesTables.Values.ParticleShape.CIRCLE,
                NvParticlesTables.Values.EmitterShape.POINT,
                NvParticlesTables.Values.EmissionMode.BURST,
                0,
                burstSeq,
                40,
                18.0f,
                1450,
                420.0f,
                56.0f,
                -90.0f,
                680.0f,
                0.65f,
                220.0f,
                1.15f,
                0.5f,
                0.75f,
                NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS,
                coinPalette());
    }

    public ParticlesProps withBurstSeq(int nextBurstSeq) {
        return copyWith(this.mode, this.flags, nextBurstSeq);
    }

    public ParticlesProps withFlags(int nextFlags) {
        return copyWith(this.mode, nextFlags, this.burstSeq);
    }

    public ParticlesProps withMode(int nextMode) {
        return copyWith(nextMode, this.flags, this.burstSeq);
    }

    private ParticlesProps copyWith(int nextMode, int nextFlags, int nextBurstSeq) {
        final float radToDeg = (float) (180.0 / Math.PI);
        return new ParticlesProps(
                this.shape,
                this.emitterShape,
                nextMode,
                nextFlags,
                nextBurstSeq,
                this.count,
                this.birthRate,
                Math.round(this.lifetimeS * 1000.0f),
                this.velocity,
                this.spreadRad * radToDeg,
                this.directionRad * radToDeg,
                this.gravity,
                this.drag,
                this.spinSpeedRad * radToDeg,
                this.scale,
                this.originX,
                this.originY,
                this.paletteLen,
                this.palette);
    }

    public static ParticlesProps decode(TableReader table, int row) {
        final int[] pal = new int[NvParticlesPolicy.PARTICLES_MAX_PALETTE_COLORS];
        pal[0] = table.color(row, NvParticlesTables.Particles.COLOR0);
        pal[1] = table.color(row, NvParticlesTables.Particles.COLOR1);
        pal[2] = table.color(row, NvParticlesTables.Particles.COLOR2);
        pal[3] = table.color(row, NvParticlesTables.Particles.COLOR3);
        pal[4] = table.color(row, NvParticlesTables.Particles.COLOR4);
        pal[5] = table.color(row, NvParticlesTables.Particles.COLOR5);
        return new ParticlesProps(
                table.u32(row, NvParticlesTables.Particles.SHAPE),
                table.u32(row, NvParticlesTables.Particles.EMITTER_SHAPE),
                table.u32(row, NvParticlesTables.Particles.MODE),
                table.u32(row, NvParticlesTables.Particles.PARTICLE_FLAGS),
                table.u32(row, NvParticlesTables.Particles.BURST_SEQ),
                table.u32(row, NvParticlesTables.Particles.COUNT),
                table.f32(row, NvParticlesTables.Particles.BIRTH_RATE),
                table.u32(row, NvParticlesTables.Particles.LIFETIME_MS),
                table.f32(row, NvParticlesTables.Particles.VELOCITY),
                table.f32(row, NvParticlesTables.Particles.SPREAD_DEG),
                table.f32(row, NvParticlesTables.Particles.DIRECTION_DEG),
                table.f32(row, NvParticlesTables.Particles.GRAVITY),
                table.f32(row, NvParticlesTables.Particles.DRAG),
                table.f32(row, NvParticlesTables.Particles.SPIN_SPEED),
                table.f32(row, NvParticlesTables.Particles.SCALE),
                table.f32(row, NvParticlesTables.Particles.ORIGIN_X),
                table.f32(row, NvParticlesTables.Particles.ORIGIN_Y),
                table.u32(row, NvParticlesTables.Particles.PALETTE_LEN),
                pal);
    }
}
