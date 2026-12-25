package io.github.nativeview.modules.lottie;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/** Flat {@code nv.res.lottie} ({@code NVLT} v2) &amp; {@code NVLS} v1 decoder and playback clock. */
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
        public int markerCount;
        public int slotCount;
        public int gradientCount;
        public int dashCount;
        public int offComps;
        public int offLayers;
        public int offShapes;
        public int offTracks;
        public int offKeyframes;
        public int offPathKfs;
        public int offMarkers;
        public int offSlots;
        public int offGradients;
        public int offDashes;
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
        if (words == null || out == null || words.length < NvLottieFormatPolicy.LOTTIE_HEADER_WORDS) {
            return false;
        }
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
        out.markerCount = words[16];
        out.slotCount = words[17];
        out.gradientCount = words[18];
        out.dashCount = words[19];
        if (out.compCount <= 0
                || out.layerCount < 0
                || out.layerCount > NvLottieFormatPolicy.LOTTIE_MAX_LAYERS
                || out.shapeCount < 0
                || out.shapeCount > NvLottieFormatPolicy.LOTTIE_MAX_SHAPES
                || out.trackCount < 0
                || out.keyframeCount < 0
                || out.pathKfCount < 0
                || out.floatCount < 0
                || out.markerCount < 0
                || out.markerCount > NvLottieFormatPolicy.LOTTIE_MAX_MARKERS
                || out.slotCount < 0
                || out.slotCount > NvLottieFormatPolicy.LOTTIE_MAX_SLOTS
                || out.gradientCount < 0
                || out.gradientCount > NvLottieFormatPolicy.LOTTIE_MAX_GRADIENTS
                || out.dashCount < 0
                || out.dashCount > NvLottieFormatPolicy.LOTTIE_MAX_DASHES) {
            return false;
        }
        final long comps = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS;
        final long layers = comps + (long) out.compCount * NvLottieFormatPolicy.LOTTIE_COMP_WORDS;
        final long shapes = layers + (long) out.layerCount * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS;
        final long tracks = shapes + (long) out.shapeCount * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS;
        final long kfs = tracks + (long) out.trackCount * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS;
        final long pkfs = kfs + (long) out.keyframeCount * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS;
        final long markers = pkfs + (long) out.pathKfCount * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS;
        final long slots = markers + (long) out.markerCount * NvLottieFormatPolicy.LOTTIE_MARKER_WORDS;
        final long grads = slots + (long) out.slotCount * NvLottieFormatPolicy.LOTTIE_SLOT_WORDS;
        final long dashes = grads + (long) out.gradientCount * NvLottieFormatPolicy.LOTTIE_GRADIENT_WORDS;
        final long floats = dashes + (long) out.dashCount * NvLottieFormatPolicy.LOTTIE_DASH_WORDS;
        final long total = floats + out.floatCount;
        if (total != words.length) return false;
        out.offComps = (int) comps;
        out.offLayers = (int) layers;
        out.offShapes = (int) shapes;
        out.offTracks = (int) tracks;
        out.offKeyframes = (int) kfs;
        out.offPathKfs = (int) pkfs;
        out.offMarkers = (int) markers;
        out.offSlots = (int) slots;
        out.offGradients = (int) grads;
        out.offDashes = (int) dashes;
        out.offFloats = (int) floats;
        return LottieValidator.validate(words, out);
    }

    /** O(log M) unsigned binary search for a named marker, writing {@code [start, end]} into {@code out2}. */
    public static boolean findMarker(int[] words, Header h, long key64, float[] out2) {
        if (words == null || h == null || out2 == null || out2.length < 2 || h.markerCount <= 0) {
            return false;
        }
        int lo = 0;
        int hi = h.markerCount;
        while (lo < hi) {
            final int mid = lo + ((hi - lo) >>> 1);
            final int base = h.offMarkers + mid * NvLottieFormatPolicy.LOTTIE_MARKER_WORDS;
            final long k = (words[base] & 0xFFFFFFFFL) | ((words[base + 1] & 0xFFFFFFFFL) << 32);
            final int cmp = Long.compareUnsigned(k, key64);
            if (cmp == 0) {
                final float time = Float.intBitsToFloat(words[base + 2]);
                final float dur = Math.max(Float.intBitsToFloat(words[base + 3]), 0f);
                out2[0] = time;
                out2[1] = time + dur;
                return true;
            }
            if (cmp < 0) lo = mid + 1;
            else hi = mid;
        }
        return false;
    }

    /** Convenience O(log M) marker lookup returning {@code float[2] {start, end}} or {@code null}. */
    public static float[] findMarker(int[] words, Header h, long key64) {
        final float[] out = new float[2];
        return findMarker(words, h, key64, out) ? out : null;
    }

    /** Convenience O(log M) marker lookup by marker comment/name ({@code Key64.of(name)}). */
    public static float[] findMarker(int[] words, Header h, String name) {
        if (name == null) return null;
        return findMarker(words, h, Key64.of(name).value());
    }

    /** Decodes and validates an {@code nv.res.lottie_slots} ({@code NVLS} v1) binary buffer. */
    public static int[] decodeSlotWords(ByteBuffer buf) {
        if (buf == null) return null;
        final ByteBuffer dup = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = dup.remaining();
        if (rem < NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS * 4 || (rem & 3) != 0) return null;
        final int[] words = new int[rem >>> 2];
        dup.asIntBuffer().get(words);
        return validateSlotWords(words) ? words : null;
    }

    /** Strictly validates an {@code NVLS} v1 slot-overrides word array. */
    public static boolean validateSlotWords(int[] words) {
        if (words == null || words.length < NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS) {
            return false;
        }
        if (words[0] != NvLottieFormatPolicy.LOTTIE_SLOTS_MAGIC
                || words[1] != NvLottieFormatPolicy.LOTTIE_SLOTS_VERSION) {
            return false;
        }
        final int count = words[2];
        if (count < 0 || count > NvLottieFormatPolicy.LOTTIE_MAX_SLOT_OVERRIDES) return false;
        final long expected = (long) NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                + (long) count * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
        if (expected != words.length) return false;
        long prevKey = 0L;
        for (int i = 0; i < count; i++) {
            final int base = NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                    + i * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
            final long key = (words[base] & 0xFFFFFFFFL) | ((words[base + 1] & 0xFFFFFFFFL) << 32);
            if (i > 0 && Long.compareUnsigned(key, prevKey) <= 0) return false;
            prevKey = key;
            final int kind = words[base + 2];
            if (kind < 0 || kind > NvLottieFormatPolicy.LOTTIE_SLOT_VEC4) return false;
            for (int c = 0; c < 4; c++) {
                if (!Float.isFinite(Float.intBitsToFloat(words[base + 3 + c]))) return false;
            }
        }
        return true;
    }

    /** O(log N) unsigned binary search over validated {@code NVLS} v1 words, writing 4 floats into {@code out4}. */
    public static boolean findSlotOverride(int[] slotWords, long key64, float[] out4) {
        return findSlotOverride(slotWords, key64, out4, null);
    }

    /** O(log N) unsigned binary search over validated {@code NVLS} v1 words, writing 4 floats and optional kind. */
    public static boolean findSlotOverride(int[] slotWords, long key64, float[] out4, int[] outKind) {
        if (slotWords == null
                || out4 == null
                || out4.length < 4
                || slotWords.length < NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS) {
            return false;
        }
        final int count = slotWords[2];
        if (count <= 0) return false;
        final long needed = (long) NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                + (long) count * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
        if (needed > slotWords.length) return false;
        int lo = 0;
        int hi = count;
        while (lo < hi) {
            final int mid = lo + ((hi - lo) >>> 1);
            final int base = NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                    + mid * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
            final long k = (slotWords[base] & 0xFFFFFFFFL) | ((slotWords[base + 1] & 0xFFFFFFFFL) << 32);
            final int cmp = Long.compareUnsigned(k, key64);
            if (cmp == 0) {
                final int kindOff = base + 2;
                final int valOff = base + 3;
                if (outKind != null && outKind.length > 0) {
                    outKind[0] = slotWords[kindOff];
                }
                for (int c = 0; c < 4; c++) {
                    out4[c] = Float.intBitsToFloat(slotWords[valOff + c]);
                }
                return true;
            }
            if (cmp < 0) lo = mid + 1;
            else hi = mid;
        }
        return false;
    }

    /** Builder for canonical sorted {@code NVLS} v1 slot-override payloads for standalone usage. */
    public static final class SlotOverridesBuilder {
        private final long[] keys = new long[NvLottieFormatPolicy.LOTTIE_MAX_SLOT_OVERRIDES];
        private final int[] kinds = new int[NvLottieFormatPolicy.LOTTIE_MAX_SLOT_OVERRIDES];
        private final float[] vals = new float[NvLottieFormatPolicy.LOTTIE_MAX_SLOT_OVERRIDES * 4];
        private int count = 0;

        private SlotOverridesBuilder put(long key64, int kind, float v0, float v1, float v2, float v3) {
            final float s0 = Float.isFinite(v0) ? v0 : 0f;
            final float s1 = Float.isFinite(v1) ? v1 : 0f;
            final float s2 = Float.isFinite(v2) ? v2 : 0f;
            final float s3 = Float.isFinite(v3) ? v3 : 0f;
            int idx = -1;
            for (int i = 0; i < count; i++) {
                if (keys[i] == key64) {
                    idx = i;
                    break;
                }
            }
            if (idx < 0) {
                if (count >= NvLottieFormatPolicy.LOTTIE_MAX_SLOT_OVERRIDES) return this;
                idx = count++;
                keys[idx] = key64;
            }
            kinds[idx] = kind;
            final int o = idx * 4;
            vals[o] = s0;
            vals[o + 1] = s1;
            vals[o + 2] = s2;
            vals[o + 3] = s3;
            return this;
        }

        public SlotOverridesBuilder withColor(String name, int rgba) {
            return withColor(Key64.of(name).value(), rgba);
        }

        public SlotOverridesBuilder withColor(long key64, int rgba) {
            return put(
                    key64,
                    NvLottieFormatPolicy.LOTTIE_SLOT_COLOR,
                    Rgba.r(rgba) / 255f,
                    Rgba.g(rgba) / 255f,
                    Rgba.b(rgba) / 255f,
                    Rgba.a(rgba) / 255f);
        }

        public SlotOverridesBuilder withScalar(String name, float value) {
            return put(Key64.of(name).value(), NvLottieFormatPolicy.LOTTIE_SLOT_SCALAR, value, 0f, 0f, 0f);
        }

        public SlotOverridesBuilder withVec2(String name, float x, float y) {
            return put(Key64.of(name).value(), NvLottieFormatPolicy.LOTTIE_SLOT_VEC2, x, y, 0f, 0f);
        }

        public SlotOverridesBuilder withVec4(String name, float x, float y, float z, float w) {
            return put(Key64.of(name).value(), NvLottieFormatPolicy.LOTTIE_SLOT_VEC4, x, y, z, w);
        }

        public int[] buildWords() {
            final int n = count;
            final Integer[] order = new Integer[n];
            for (int i = 0; i < n; i++) order[i] = i;
            Arrays.sort(order, (a, b) -> Long.compareUnsigned(keys[a], keys[b]));
            final int[] words = new int[NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                    + n * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS];
            words[0] = NvLottieFormatPolicy.LOTTIE_SLOTS_MAGIC;
            words[1] = NvLottieFormatPolicy.LOTTIE_SLOTS_VERSION;
            words[2] = n;
            words[3] = 0;
            for (int i = 0; i < n; i++) {
                final int src = order[i];
                final int base = NvLottieFormatPolicy.LOTTIE_SLOTS_HEADER_WORDS
                        + i * NvLottieFormatPolicy.LOTTIE_SLOTS_ENTRY_WORDS;
                final long k = keys[src];
                final int vo = src * 4;
                words[base] = (int) k;
                words[base + 1] = (int) (k >>> 32);
                words[base + 2] = kinds[src];
                words[base + 3] = Float.floatToRawIntBits(vals[vo]);
                words[base + 4] = Float.floatToRawIntBits(vals[vo + 1]);
                words[base + 5] = Float.floatToRawIntBits(vals[vo + 2]);
                words[base + 6] = Float.floatToRawIntBits(vals[vo + 3]);
            }
            return words;
        }

        public byte[] buildBytes() {
            final int[] words = buildWords();
            final ByteBuffer buf = ByteBuffer.allocate(words.length * 4).order(ByteOrder.LITTLE_ENDIAN);
            buf.asIntBuffer().put(words);
            return buf.array();
        }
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
            frame = (Float.isFinite(p.reducedMotionFrame) && p.reducedMotionFrame >= 0f)
                    ? clamp(p.reducedMotionFrame, lo, hi)
                    : segS;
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
