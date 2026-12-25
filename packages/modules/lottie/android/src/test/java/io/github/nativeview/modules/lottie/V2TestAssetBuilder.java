package io.github.nativeview.modules.lottie;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;

/** Minimal flat {@code NVLT} v2 binary builder for unit tests. */
final class V2TestAssetBuilder {
    final float width, height, fps, inFrame, outFrame;
    final List<int[]> comps = new ArrayList<>();
    final List<int[]> layers = new ArrayList<>();
    final List<int[]> shapes = new ArrayList<>();
    final List<int[]> tracks = new ArrayList<>();
    final List<int[]> keyframes = new ArrayList<>();
    final List<int[]> pathKfs = new ArrayList<>();
    final List<long[]> markers = new ArrayList<>(); // [key, timeBits, durBits]
    final List<long[]> slots = new ArrayList<>();   // [key, kind, defaultTrack]
    final List<int[]> gradients = new ArrayList<>();
    final List<int[]> dashes = new ArrayList<>();
    final List<Integer> floats = new ArrayList<>();

    V2TestAssetBuilder(float width, float height, float fps, float inFrame, float outFrame) {
        this.width = width;
        this.height = height;
        this.fps = fps;
        this.inFrame = inFrame;
        this.outFrame = outFrame;
    }

    int pushFloat(float v) {
        final int idx = floats.size();
        floats.add(Float.floatToRawIntBits(v));
        return idx;
    }

    int addStaticTrack(float... vals) {
        final int first = floats.size();
        for (float v : vals) pushFloat(v);
        final int idx = tracks.size();
        tracks.add(new int[] {vals.length, first, 0, NvLottieFormatPolicy.LOTTIE_NONE_INDEX});
        return idx;
    }

    int addKeyframedTrack(int dims, float[] times, float[][] values) {
        final int firstKf = keyframes.size();
        for (int i = 0; i < times.length; i++) {
            final int vo = floats.size();
            for (int c = 0; c < dims; c++) pushFloat(values[i][c]);
            keyframes.add(new int[] {
                    Float.floatToRawIntBits(times[i]),
                    vo,
                    Float.floatToRawIntBits(0f), Float.floatToRawIntBits(0f),
                    Float.floatToRawIntBits(1f), Float.floatToRawIntBits(1f),
                    0, 0
            });
        }
        final int idx = tracks.size();
        tracks.add(new int[] {dims, firstKf, times.length, NvLottieFormatPolicy.LOTTIE_NONE_INDEX});
        return idx;
    }

    void bindTrackSlot(int trackIdx, int preSortSlotIdx) {
        tracks.get(trackIdx)[3] = preSortSlotIdx;
    }

    void addMarker(String name, float time, float duration) {
        addMarker(Key64.of(name).value(), time, duration);
    }

    void addMarker(long key64, float time, float duration) {
        markers.add(new long[] {key64, Float.floatToRawIntBits(time), Float.floatToRawIntBits(duration)});
    }

    int addSlot(String name, int kind, int defaultTrack) {
        return addSlot(Key64.of(name).value(), kind, defaultTrack);
    }

    int addSlot(long key64, int kind, int defaultTrack) {
        final int idx = slots.size();
        slots.add(new long[] {key64, kind, defaultTrack});
        return idx;
    }

    /** Adds static gradient with stops as flat {@code [off, r, g, b, a, ...]}. */
    int addStaticGradient(float... stops5) {
        final int sc = stops5.length / 5;
        final int first = floats.size();
        for (float v : stops5) pushFloat(v);
        final int idx = gradients.size();
        gradients.add(new int[] {sc, first, 0, 0});
        return idx;
    }

    /** Adds keyframed gradient where each frame array has {@code sc * 5} floats. */
    int addKeyframedGradient(int sc, float[] times, float[][] frameStops) {
        final int firstKf = keyframes.size();
        for (int i = 0; i < times.length; i++) {
            final int vo = floats.size();
            for (float v : frameStops[i]) pushFloat(v);
            keyframes.add(new int[] {
                    Float.floatToRawIntBits(times[i]),
                    vo,
                    Float.floatToRawIntBits(0f), Float.floatToRawIntBits(0f),
                    Float.floatToRawIntBits(1f), Float.floatToRawIntBits(1f),
                    0, 0
            });
        }
        final int idx = gradients.size();
        gradients.add(new int[] {sc, firstKf, times.length, 0});
        return idx;
    }

    int addDash(int dashKind, int trackIdx) {
        final int idx = dashes.size();
        dashes.add(new int[] {dashKind, trackIdx});
        return idx;
    }

    int addShapeRect(int posTrack, int sizeTrack, int radiusTrack) {
        final int idx = shapes.size();
        shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_RECT,
                posTrack, sizeTrack, radiusTrack,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                0, 0, 1, 0
        });
        return idx;
    }

    int addShapeFill(int colorTrack, int opTrack, int fillRule) {
        final int idx = shapes.size();
        shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_FILL,
                colorTrack, opTrack,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                0, 0, fillRule, 0
        });
        return idx;
    }

    int addShapeStroke(int colorTrack, int opTrack, int widthTrack, int dashOffTrack, int firstDash, int dashCount) {
        final int idx = shapes.size();
        final int style = 1 | (1 << 4) | (40 << 8); // round cap, round join, miter 4.0
        shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_STROKE,
                colorTrack, opTrack, widthTrack, dashOffTrack,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                firstDash, dashCount, style, 0
        });
        return idx;
    }

    int addShapeGradFill(
            int startTrack, int endTrack, int opTrack, int hlLenTrack, int hlAngleTrack,
            int gradIdx, int gradType, int fillRule) {
        final int idx = shapes.size();
        shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_FILL,
                startTrack, endTrack, opTrack, hlLenTrack, hlAngleTrack,
                NvLottieFormatPolicy.LOTTIE_NONE_INDEX, NvLottieFormatPolicy.LOTTIE_NONE_INDEX,
                gradIdx, gradType, fillRule, 0
        });
        return idx;
    }

    int addShapeGradStroke(
            int startTrack, int endTrack, int opTrack, int widthTrack, int dashOffTrack,
            int hlLenTrack, int hlAngleTrack, int gradIdx, int firstDash, int dashCount, boolean radial) {
        final int idx = shapes.size();
        final int style = 1 | (1 << 4) | (40 << 8);
        final int flags = (radial ? 2 : 0) | ((dashCount & 0xFF) << 8);
        shapes.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_SHAPE_GRADIENT_STROKE,
                startTrack, endTrack, opTrack, widthTrack, dashOffTrack, hlLenTrack, hlAngleTrack,
                gradIdx, firstDash, style, flags
        });
        return idx;
    }

    int addSolidLayer(int rgba, float w, float h, int flags, int matteMode, int matteLayer) {
        final int idx = layers.size();
        final int none = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        layers.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_LAYER_SOLID, none,
                Float.floatToRawIntBits(inFrame), Float.floatToRawIntBits(outFrame), Float.floatToRawIntBits(0f),
                none, none, none, none, none,
                0, rgba, Float.floatToRawIntBits(w), Float.floatToRawIntBits(h), Float.floatToRawIntBits(1f),
                flags, matteMode, matteLayer
        });
        return idx;
    }

    int addShapeLayer(int firstShape, int shapeCount, int posTrack, int opTrack, int flags, int matteMode, int matteLayer) {
        final int idx = layers.size();
        final int none = NvLottieFormatPolicy.LOTTIE_NONE_INDEX;
        layers.add(new int[] {
                NvLottieFormatPolicy.LOTTIE_LAYER_SHAPE, none,
                Float.floatToRawIntBits(inFrame), Float.floatToRawIntBits(outFrame), Float.floatToRawIntBits(0f),
                none, posTrack, none, none, opTrack,
                firstShape, shapeCount, 0, 0, Float.floatToRawIntBits(1f),
                flags, matteMode, matteLayer
        });
        return idx;
    }

    int[] buildWords() {
        if (comps.isEmpty()) {
            comps.add(new int[] {0, layers.size()});
        }
        markers.sort((a, b) -> Long.compareUnsigned(a[0], b[0]));

        final int sc = slots.size();
        final Integer[] slotOrder = new Integer[sc];
        for (int i = 0; i < sc; i++) slotOrder[i] = i;
        Arrays.sort(slotOrder, (a, b) -> Long.compareUnsigned(slots.get(a)[0], slots.get(b)[0]));
        final int[] slotRemap = new int[sc];
        for (int i = 0; i < sc; i++) slotRemap[slotOrder[i]] = i;

        final int total = NvLottieFormatPolicy.LOTTIE_HEADER_WORDS
                + comps.size() * NvLottieFormatPolicy.LOTTIE_COMP_WORDS
                + layers.size() * NvLottieFormatPolicy.LOTTIE_LAYER_WORDS
                + shapes.size() * NvLottieFormatPolicy.LOTTIE_SHAPE_WORDS
                + tracks.size() * NvLottieFormatPolicy.LOTTIE_TRACK_WORDS
                + keyframes.size() * NvLottieFormatPolicy.LOTTIE_KEYFRAME_WORDS
                + pathKfs.size() * NvLottieFormatPolicy.LOTTIE_PATH_KF_WORDS
                + markers.size() * NvLottieFormatPolicy.LOTTIE_MARKER_WORDS
                + sc * NvLottieFormatPolicy.LOTTIE_SLOT_WORDS
                + gradients.size() * NvLottieFormatPolicy.LOTTIE_GRADIENT_WORDS
                + dashes.size() * NvLottieFormatPolicy.LOTTIE_DASH_WORDS
                + floats.size();
        final int[] out = new int[total];
        int p = 0;
        out[p++] = NvLottieFormatPolicy.LOTTIE_ASSET_MAGIC;
        out[p++] = NvLottieFormatPolicy.LOTTIE_ASSET_VERSION;
        out[p++] = 0x12345678;
        out[p++] = 0;
        out[p++] = Float.floatToRawIntBits(width);
        out[p++] = Float.floatToRawIntBits(height);
        out[p++] = Float.floatToRawIntBits(fps);
        out[p++] = Float.floatToRawIntBits(inFrame);
        out[p++] = Float.floatToRawIntBits(outFrame);
        out[p++] = layers.size();
        out[p++] = shapes.size();
        out[p++] = tracks.size();
        out[p++] = keyframes.size();
        out[p++] = pathKfs.size();
        out[p++] = floats.size();
        out[p++] = comps.size();
        out[p++] = markers.size();
        out[p++] = sc;
        out[p++] = gradients.size();
        out[p++] = dashes.size();

        for (int[] c : comps) { System.arraycopy(c, 0, out, p, c.length); p += c.length; }
        for (int[] l : layers) { System.arraycopy(l, 0, out, p, l.length); p += l.length; }
        for (int[] s : shapes) { System.arraycopy(s, 0, out, p, s.length); p += s.length; }
        for (int[] t : tracks) {
            out[p++] = t[0];
            out[p++] = t[1];
            out[p++] = t[2];
            out[p++] = (t[3] != NvLottieFormatPolicy.LOTTIE_NONE_INDEX) ? slotRemap[t[3]] : t[3];
        }
        for (int[] k : keyframes) { System.arraycopy(k, 0, out, p, k.length); p += k.length; }
        for (int[] pk : pathKfs) { System.arraycopy(pk, 0, out, p, pk.length); p += pk.length; }
        for (long[] m : markers) {
            out[p++] = (int) m[0];
            out[p++] = (int) (m[0] >>> 32);
            out[p++] = (int) m[1];
            out[p++] = (int) m[2];
        }
        for (int i = 0; i < sc; i++) {
            final long[] sl = slots.get(slotOrder[i]);
            out[p++] = (int) sl[0];
            out[p++] = (int) (sl[0] >>> 32);
            out[p++] = (int) sl[1];
            out[p++] = (int) sl[2];
        }
        for (int[] g : gradients) { System.arraycopy(g, 0, out, p, g.length); p += g.length; }
        for (int[] d : dashes) { System.arraycopy(d, 0, out, p, d.length); p += d.length; }
        for (int f : floats) out[p++] = f;
        return out;
    }

    byte[] buildBytes() {
        final int[] words = buildWords();
        final ByteBuffer buf = ByteBuffer.allocate(words.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        buf.asIntBuffer().put(words);
        return buf.array();
    }
}
