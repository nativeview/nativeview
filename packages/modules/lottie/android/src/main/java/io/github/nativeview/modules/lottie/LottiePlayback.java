package io.github.nativeview.modules.lottie;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;

import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/** Flat {@code nv.res.lottie} header decoder and zero-allocation playback state machine. */
public final class LottiePlayback {
    public static final class Header {
        public long contentHash;
        public float width;
        public float height;
        public float fps;
        public float inFrame;
        public float outFrame;
        public int layerCount;
        public int shapeCount;
        public int trackCount;
        public int keyframeCount;
        public int pathKfCount;
        public int floatCount;
        public int compCount;
        public int offComps;
        public int offLayers;
        public int offShapes;
        public int offTracks;
        public int offKeyframes;
        public int offPathKfs;
        public int offFloats;
    }

    public static int[] decodeWords(ByteBuffer buf) {
        if (buf == null) return null;
        final ByteBuffer dup = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = dup.remaining();
        if (rem < NvLottieFormatPolicy.LOTTIE_HEADER_WORDS * 4 || (rem & 3) != 0) return null;
        final int[] words = new int[rem >>> 2];
        dup.asIntBuffer().get(words);
        return words;
    }

    public static boolean parseHeader(int[] words, Header out) {
        if (words == null || words.length < NvLottieFormatPolicy.LOTTIE_HEADER_WORDS) return false;
        if (words[0] != NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC
                || words[1] != NvLottieFormatPolicy.LOTTIE_ASSET_VERSION) {
            return false;
        }
        out.contentHash = (words[2] & 0xFFFFFFFFL) | ((words[3] & 0xFFFFFFFFL) << 32);
        out.width = Float.intBitsToFloat(words[4]);
        out.height = Float.intBitsToFloat(words[5]);
        out.fps = Float.intBitsToFloat(words[6]);
        out.inFrame = Float.intBitsToFloat(words[7]);
        out.outFrame = Float.intBitsToFloat(words[8]);
        if (!Float.isFinite(out.width)
                || !Float.isFinite(out.height)
                || out.width <= 0f
                || out.height <= 0f
                || !Float.isFinite(out.fps)
                || out.fps <= 0f
                || !Float.isFinite(out.inFrame)
                || !Float.isFinite(out.outFrame)
                || out.outFrame < out.inFrame) {
            return false;
        }
        out.layerCount = words[9];
        out.shapeCount = words[10];
        out.trackCount = words[11];
        out.keyframeCount = words[12];
        out.pathKfCount = words[13];
        out.floatCount = words[14];
        out.compCount = words[15];
        if (out.compCount <= 0
                || out.layerCount < 0
                || out.layerCount > NvLottieFormatPolicy.LOTTIE_MAX_LAYERS
                || out.shapeCount < 0
                || out.shapeCount > NvLottieFormatPolicy.LOTTIE_MAX_SHAPES) {
            return false;
        }
        out.offComps = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS;
        out.offLayers = out.offComps + out.compCount * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        out.offShapes = out.offLayers + out.layerCount * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        out.offTracks = out.offShapes + out.shapeCount * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
        out.offKeyframes = out.offTracks + out.trackCount * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS;
        out.offPathKfs = out.offKeyframes + out.keyframeCount * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        out.offFloats = out.offPathKfs + out.pathKfCount * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
        return out.offFloats + out.floatCount == words.length;
    }

    public float frame = 0f;
    public boolean active = false;
    public boolean justCompleted = false;
    private float pingDir = 1f;
    private boolean initialized = false;
    private boolean completed = false;
    private int lastPlaySeq = 0;
    private long lastAssetHash = 0L;

    public boolean wantsTick(LottieProps p, Header h, boolean forceReducedMotion) {
        if (forceReducedMotion || p.isReducedMotion() || p.hasScrub() || !p.playing || p.speed == 0f) {
            return false;
        }
        final float lo = Math.min(h.inFrame, h.outFrame);
        final float hi = Math.max(h.inFrame, h.outFrame);
        final float s = p.startFrame >= 0f ? clamp(p.startFrame, lo, hi) : lo;
        final float e = p.endFrame >= 0f ? clamp(p.endFrame, lo, hi) : hi;
        if (Math.abs(e - s) <= 1e-4f) return false;
        if (p.loopMode == NvLottieTables.Values.LottieLoopMode.ONCE
                && initialized
                && completed
                && lastPlaySeq == p.playSeq
                && lastAssetHash == h.contentHash) {
            return false;
        }
        return true;
    }

    public void step(LottieProps p, Header h, float dtSec, boolean forceReducedMotion) {
        justCompleted = false;
        final float lo = Math.min(h.inFrame, h.outFrame);
        final float hi = Math.max(h.inFrame, h.outFrame);
        final float rs = p.startFrame >= 0f ? clamp(p.startFrame, lo, hi) : lo;
        final float re = p.endFrame >= 0f ? clamp(p.endFrame, lo, hi) : hi;
        final float segS = Math.min(rs, re);
        final float segE = Math.max(rs, re);
        final float span = Math.max(segE - segS, 0f);

        if (!initialized || lastAssetHash != h.contentHash || lastPlaySeq != p.playSeq) {
            initialized = true;
            lastAssetHash = h.contentHash;
            lastPlaySeq = p.playSeq;
            completed = false;
            pingDir = 1f;
            frame = p.speed < 0f ? segE : segS;
        }

        if (forceReducedMotion || p.isReducedMotion()) {
            frame = p.reducedMotionFrame >= 0f ? clamp(p.reducedMotionFrame, segS, segE) : segS;
            active = false;
            return;
        }

        if (p.hasScrub()) {
            frame = segS + clamp(p.progress, 0f, 1f) * span;
            completed = false;
            active = false;
            return;
        }

        frame = clamp(frame, segS, segE);
        if (!p.playing || p.speed == 0f || span <= 1e-4f) {
            active = false;
            return;
        }
        if (p.loopMode == NvLottieTables.Values.LottieLoopMode.ONCE && completed) {
            active = false;
            return;
        }

        final float maxDt = NvLottieFormatPolicy.LOTTIE_MAX_DT_MS * 0.001f;
        final float dt = (Float.isFinite(dtSec) && dtSec > 0f) ? Math.min(dtSec, maxDt) : 0f;
        final float dir = (p.loopMode == NvLottieTables.Values.LottieLoopMode.PING_PONG) ? pingDir : 1f;
        float next = frame + dt * h.fps * p.speed * dir;

        if (p.loopMode == NvLottieTables.Values.LottieLoopMode.ONCE) {
            if (p.speed > 0f && next >= segE) {
                next = segE;
                completed = true;
                justCompleted = true;
            } else if (p.speed < 0f && next <= segS) {
                next = segS;
                completed = true;
                justCompleted = true;
            }
        } else if (p.loopMode == NvLottieTables.Values.LottieLoopMode.LOOP) {
            completed = false;
            next = segS + posMod(next - segS, span);
        } else {
            completed = false;
            final float period = span * 2f;
            float rel = next - segS;
            if (rel > span || rel < 0f) {
                final float phase = posMod(rel, period);
                if (phase > span) {
                    rel = period - phase;
                    pingDir = -pingDir;
                } else {
                    rel = phase;
                    if (next < segS) pingDir = -pingDir;
                }
            }
            next = segS + clamp(rel, 0f, span);
        }
        frame = clamp(next, segS, segE);
        active = !(p.loopMode == NvLottieTables.Values.LottieLoopMode.ONCE && completed);
    }

    static float clamp(float v, float lo, float hi) {
        return Math.max(lo, Math.min(hi, v));
    }

    static float posMod(float x, float m) {
        final float r = x % m;
        return r < 0f ? (r + m) : r;
    }
}
