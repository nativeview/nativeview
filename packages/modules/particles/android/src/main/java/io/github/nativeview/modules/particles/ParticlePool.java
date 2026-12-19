package io.github.nativeview.modules.particles;

import io.github.nativeview.modules.particles.generated.NvParticlesPolicy;
import io.github.nativeview.modules.particles.generated.NvParticlesTables;

/**
 * Shared zero-allocation Structure-of-Arrays fixed-capacity ({@code 512}) particle pool used by
 * both Android Views ({@link NvParticlesView}) and Jetpack Compose ({@code NvParticlesComposeComponent}).
 */
public final class ParticlePool {
    public static final int CAPACITY = NvParticlesPolicy.PARTICLES_MAX_POOL_CAPACITY;
    private static final float MAX_DT_S = NvParticlesPolicy.PARTICLES_MAX_DT_MS * 0.001f;
    private static final float BASE_SIZE_PX = (float) NvParticlesPolicy.PARTICLES_BASE_SIZE_PX;
    private static final float TWO_PI = (float) (Math.PI * 2.0);

    public final float[] x = new float[CAPACITY];
    public final float[] y = new float[CAPACITY];
    public final float[] vx = new float[CAPACITY];
    public final float[] vy = new float[CAPACITY];
    public final float[] age = new float[CAPACITY];
    public final float[] maxAge = new float[CAPACITY];
    public final float[] rotation = new float[CAPACITY];
    public final float[] angularVel = new float[CAPACITY];
    public final float[] tumblePhase = new float[CAPACITY];
    public final float[] tumbleVel = new float[CAPACITY];
    public final float[] size = new float[CAPACITY];
    public final byte[] shape = new byte[CAPACITY];
    public final byte[] reduced = new byte[CAPACITY];
    public final int[] color = new int[CAPACITY];

    private final int salt;
    private int rng;
    private int active = 0;
    private int lastBurstSeq = 0;
    private float streamAcc = 0.0f;
    private boolean streaming = false;
    private boolean paused = false;

    public ParticlePool(int salt) {
        this.salt = salt;
        final int init = (salt ^ 0x9E3779B9) | 1;
        this.rng = init == 0 ? 1 : init;
    }

    public int activeCount() { return active; }
    public int lastBurstSeq() { return lastBurstSeq; }
    public boolean isActive() { return !paused && (active > 0 || streaming); }

    public void reset() {
        active = 0;
        lastBurstSeq = 0;
        streamAcc = 0.0f;
        streaming = false;
        paused = false;
    }

    public float progressAt(int i) {
        final float m = maxAge[i];
        if (m <= 0.0f) return 1.0f;
        final float t = age[i] / m;
        return t < 0.0f ? 0.0f : Math.min(1.0f, t);
    }

    public float alphaAt(int i) {
        final float t = progressAt(i);
        if (reduced[i] != 0) {
            final float s = (float) Math.sin(t * Math.PI);
            return Math.max(0.0f, Math.min(1.0f, s)) * 0.92f;
        }
        final float fadeIn = t < 0.08f ? t / 0.08f : 1.0f;
        float fadeOut = 1.0f;
        if (t > 0.65f) {
            final float u = Math.max(0.0f, Math.min(1.0f, (t - 0.65f) / 0.35f));
            final float inv = 1.0f - u;
            fadeOut = inv * inv;
        }
        return Math.max(0.0f, Math.min(1.0f, fadeIn * fadeOut));
    }

    public float lifeScaleAt(int i) {
        final float t = progressAt(i);
        if (reduced[i] != 0) {
            return 0.55f + 0.50f * Math.max(0.0f, (float) Math.sin(t * Math.PI));
        }
        final float pop = t < 0.10f ? t / 0.10f : 1.0f;
        return Math.max(0.1f, (0.5f + 0.5f * pop) * (1.0f - 0.25f * t * t));
    }

    public float tumbleScaleXAt(int i) {
        if (reduced[i] != 0 || shape[i] != NvParticlesTables.Values.ParticleShape.CONFETTI) {
            return 1.0f;
        }
        return Math.max(0.15f, Math.abs((float) Math.cos(tumblePhase[i])));
    }

    public boolean syncConfig(ParticlesProps props, float width, float height, boolean forceReduced) {
        paused = props.isPaused();
        streaming = props.mode == NvParticlesTables.Values.EmissionMode.STREAM && props.birthRate > 0.0f;
        boolean bursted = false;
        if (props.burstSeq != lastBurstSeq) {
            if (props.burstSeq > lastBurstSeq && props.burstSeq > 0) {
                spawnBurst(props, width, height, forceReduced);
                bursted = true;
            }
            lastBurstSeq = props.burstSeq;
        }
        return bursted;
    }

    public void spawnBurst(ParticlesProps props, float width, float height, boolean forceReduced) {
        if (!Float.isFinite(width) || !Float.isFinite(height) || width <= 0.0f || height <= 0.0f) return;
        final int seed = ((props.burstSeq * 0x45D9F3B) ^ salt ^ 0x9E3779B9) | 1;
        rng = seed == 0 ? 1 : seed;
        final boolean isReduced = props.isReducedMotion() || forceReduced;
        int target = props.count;
        if (isReduced && target > NvParticlesPolicy.PARTICLES_REDUCED_MOTION_MAX_COUNT) {
            target = NvParticlesPolicy.PARTICLES_REDUCED_MOTION_MAX_COUNT;
        }
        if (target > CAPACITY) target = CAPACITY;
        for (int i = 0; i < target; i++) {
            spawnOne(props, width, height, i, isReduced);
        }
    }

    public boolean step(ParticlesProps props, float dtS, float width, float height, boolean forceReduced) {
        paused = props.isPaused();
        streaming = props.mode == NvParticlesTables.Values.EmissionMode.STREAM && props.birthRate > 0.0f;
        if (paused) return false;
        final float dt = (Float.isFinite(dtS) && dtS > 0.0f) ? Math.min(dtS, MAX_DT_S) : 0.0f;
        final boolean isReduced = props.isReducedMotion() || forceReduced;

        if (dt > 0.0f) {
            if (streaming && width > 0.0f && height > 0.0f) {
                final float rate = isReduced ? Math.min(props.birthRate, 8.0f) : props.birthRate;
                streamAcc += rate * dt;
                final int n = Math.min((int) Math.floor(streamAcc), 32);
                if (n > 0) {
                    streamAcc -= n;
                    for (int i = 0; i < n; i++) spawnOne(props, width, height, i, isReduced);
                }
            } else {
                streamAcc = 0.0f;
            }

            final float damp = props.drag > 0.0f ? (float) Math.exp(-props.drag * dt) : 1.0f;
            final float gravDt = props.gravity * dt;
            int i = 0;
            while (i < active) {
                final float nextAge = age[i] + dt;
                age[i] = nextAge;
                if (nextAge >= maxAge[i]) {
                    active -= 1;
                    if (i < active) copySlot(active, i);
                    continue;
                }
                if (reduced[i] == 0) {
                    final float nvx = vx[i] * damp;
                    final float nvy = vy[i] * damp + gravDt;
                    vx[i] = nvx;
                    vy[i] = nvy;
                    x[i] += nvx * dt;
                    y[i] += nvy * dt;
                    rotation[i] += angularVel[i] * dt;
                    tumblePhase[i] += tumbleVel[i] * dt;
                } else {
                    rotation[i] += angularVel[i] * dt * 0.15f;
                }
                i += 1;
            }
        }
        return isActive();
    }

    private int nextU32() {
        int s = rng;
        s ^= (s << 13);
        s ^= (s >>> 17);
        s ^= (s << 5);
        rng = s == 0 ? 1 : s;
        return rng;
    }

    private float nextUnit() { return (nextU32() & 0xFFFFFF) / 16777216.0f; }
    private float nextSigned() { return nextUnit() * 2.0f - 1.0f; }

    private void copySlot(int from, int to) {
        x[to] = x[from];
        y[to] = y[from];
        vx[to] = vx[from];
        vy[to] = vy[from];
        age[to] = age[from];
        maxAge[to] = maxAge[from];
        rotation[to] = rotation[from];
        angularVel[to] = angularVel[from];
        tumblePhase[to] = tumblePhase[from];
        tumbleVel[to] = tumbleVel[from];
        size[to] = size[from];
        shape[to] = shape[from];
        reduced[to] = reduced[from];
        color[to] = color[from];
    }

    private void spawnOne(ParticlesProps props, float w, float h, int idx, boolean isReduced) {
        final int slot;
        if (active < CAPACITY) {
            slot = active++;
        } else {
            int oldest = 0;
            float maxP = -1.0f;
            for (int k = 0; k < active; k++) {
                final float p = progressAt(k);
                if (p > maxP) {
                    maxP = p;
                    oldest = k;
                }
            }
            slot = oldest;
        }

        float px = props.originX * w;
        float py = props.originY * h;
        if (isReduced) {
            px = (0.12f + nextUnit() * 0.76f) * w;
            py = (0.14f + nextUnit() * 0.72f) * h;
        } else if (props.emitterShape == NvParticlesTables.Values.EmitterShape.LINE) {
            px += nextSigned() * (w * 0.40f);
        } else if (props.emitterShape == NvParticlesTables.Values.EmitterShape.RECT) {
            px = nextUnit() * w;
            py = nextUnit() * h;
        } else if (props.emitterShape == NvParticlesTables.Values.EmitterShape.CIRCLE) {
            final float r = Math.min(w, h) * 0.35f * (float) Math.sqrt(nextUnit());
            final float th = nextUnit() * TWO_PI;
            px += (float) Math.cos(th) * r;
            py += (float) Math.sin(th) * r;
        }

        float pvx = 0.0f;
        float pvy = 0.0f;
        if (!isReduced) {
            final float angle = props.directionRad + nextSigned() * (props.spreadRad * 0.5f);
            final float speed = props.velocity * (0.55f + nextUnit() * 0.75f);
            pvx = (float) Math.cos(angle) * speed;
            pvy = (float) Math.sin(angle) * speed;
        }

        final float life = Math.max(0.12f, props.lifetimeS * (0.72f + nextUnit() * 0.56f));
        final float sz = BASE_SIZE_PX * props.scale * (0.70f + nextUnit() * 0.65f);
        final int colorIdx = Math.floorMod(idx + (nextU32() & 0x7FFFFFFF), props.paletteLen);

        x[slot] = px;
        y[slot] = py;
        vx[slot] = pvx;
        vy[slot] = pvy;
        age[slot] = 0.0f;
        maxAge[slot] = life;
        rotation[slot] = nextUnit() * TWO_PI;
        angularVel[slot] = nextSigned() * props.spinSpeedRad * 1.4f;
        tumblePhase[slot] = nextUnit() * TWO_PI;
        tumbleVel[slot] = (0.6f + nextUnit() * 1.2f) * Math.max(props.spinSpeedRad, 3.5f);
        size[slot] = sz;
        shape[slot] = (byte) (isReduced ? NvParticlesTables.Values.ParticleShape.SPARKLE : props.shape);
        reduced[slot] = (byte) (isReduced ? 1 : 0);
        color[slot] = props.palette[colorIdx];
    }
}
