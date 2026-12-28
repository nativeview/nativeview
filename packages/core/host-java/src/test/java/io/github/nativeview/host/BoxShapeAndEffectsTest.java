package io.github.nativeview.host;

import java.nio.ByteBuffer;

/** Pure-JVM suite for {@link BoxShapeNative} and gradient {@link BackgroundFill}. */
final class BoxShapeAndEffectsTest {
    private BoxShapeAndEffectsTest() {}

    static void run(Check c) {
        resourceKinds(c);
        gradientBackgroundFillCodec(c);
        boxShapeScratchAndCopy(c);
    }

    private static void resourceKinds(Check c) {
        c.that(BoxShapeNative.RESOURCE_KIND.equals(Key64.of("nv.res.box_shape")), "BoxShapeNative.RESOURCE_KIND");
    }

    private static void gradientBackgroundFillCodec(Check c) {
        final BackgroundFill lin = BackgroundFill.linear(
                90f, new float[] { 1f, 0f }, new int[] { 0xFF0000FF, 0xFFFF0000 });
        c.that(lin.isLinear() && lin.isGradient() && lin.hasVisibleAlpha(), "linear flags");
        c.that(lin.stopOffset(0) == 0f, "stops sorted ascending (0)");
        c.that(lin.stopOffset(1) == 1f, "stops sorted ascending (1)");
        c.eq(lin.stopRgba(0), 0xFFFF0000, "sorted stop 0 color");
        final BackgroundFill linDec = BackgroundFill.decode(ByteBuffer.wrap(lin.encode()));
        c.that(lin.equals(linDec), "linear round-trip");

        final float[] ep = new float[4];
        lin.linearEndpoints(10f, 20f, 100f, 50f, ep);
        c.that(Math.abs(ep[0] - 10f) < 1e-4f && Math.abs(ep[2] - 110f) < 1e-4f, "90deg linear left->right");

        final BackgroundFill rad = BackgroundFill.radial(
                0.5f, 0.5f, 1f, new float[] { 0f, 1f }, new int[] { 0xFFFFFFFF, 0xFF000000 });
        c.that(rad.isRadial() && rad.isGradient(), "radial flags");
        c.that(rad.equals(BackgroundFill.decode(ByteBuffer.wrap(rad.encode()))), "radial round-trip");
        rad.radialGeometry(10f, 20f, 100f, 40f, ep);
        c.that(ep[0] == 60f, "radial cx");
        c.that(ep[1] == 40f, "radial cy");
        c.that(ep[2] == 50f, "radial rx");
        c.that(ep[3] == 20f, "radial ry");
    }

    private static void boxShapeScratchAndCopy(Check c) {
        // BoxShape::None (tag = 0) and misaligned buffers are treated as inactive (null).
        c.that(BoxShapeNative.copyActiveBytes(ByteBuffer.wrap(new byte[] { 0, 0, 0, 0 })) == null, "None returns null");
        c.that(BoxShapeNative.copyActiveBytes(ByteBuffer.wrap(new byte[] { 3, 0, 0 })) == null, "misaligned returns null");
        final byte[] capsule = new byte[] { 3, 0, 0, 0 };
        final byte[] copied = BoxShapeNative.copyActiveBytes(ByteBuffer.wrap(capsule));
        c.that(copied != null && copied.length == 4 && copied[0] == 3, "active bytes copied");

        // Exercise truncation growth + scaled coordinate transform via test backend.
        final int[] calls = { 0 };
        BoxShapeNative.setTestBackend(new BoxShapeNative.Backend() {
            @Override
            public int resolveBoxShape(
                    byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
                    byte[] outVerbs, float[] outCoords, int[] outCounts) {
                calls[0]++;
                // Require 140 verbs (> initial 128) on first call to exercise scratch growth.
                final int needV = 140;
                final int needC = 2 + 138 * 2;
                outCounts[0] = needV;
                outCounts[1] = needC;
                if (outVerbs == null || outVerbs.length < needV || outCoords == null || outCoords.length < needC) {
                    return BoxShapeNative.STATUS_TRUNCATED;
                }
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO;
                outCoords[0] = x;
                outCoords[1] = y;
                int ci = 2;
                for (int i = 1; i < needV - 1; i++) {
                    outVerbs[i] = BoxShapeNative.VERB_LINE_TO;
                    outCoords[ci++] = x + w;
                    outCoords[ci++] = y + h;
                }
                outVerbs[needV - 1] = BoxShapeNative.VERB_CLOSE;
                return BoxShapeNative.STATUS_OK;
            }

            @Override
            public boolean boxShapeContainsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
                return px >= 10f && py >= 10f && px <= w && py <= h;
            }
        });
        try {
            final BoxShapeNative.Scratch scratch = new BoxShapeNative.Scratch();
            final int[] verbHits = { 0 };
            final float[] lastPt = { 0f, 0f };
            final BoxShapeNative.PathSink sink = new BoxShapeNative.PathSink() {
                @Override public void moveTo(float x, float y) { verbHits[0]++; }
                @Override public void lineTo(float x, float y) { verbHits[0]++; lastPt[0] = x; lastPt[1] = y; }
                @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { verbHits[0]++; }
                @Override public void close() { verbHits[0]++; }
            };
            c.that(scratch.resolveScaled(capsule, 5f, 10f, 200f, 100f, 4f, 2f, sink), "scaled resolve grows scratch");
            c.eq(calls[0], 2, "first call truncated and retried once");
            c.eq(verbHits[0], 140, "emitted all 140 verbs");
            c.that(lastPt[0] == 205f, "scaled X = ox + wDp * density");
            c.that(lastPt[1] == 110f, "scaled Y = oy + hDp * density");

            // Second call reuses grown scratch in a single JNI call (zero allocations).
            calls[0] = 0;
            verbHits[0] = 0;
            c.that(scratch.resolveScaled(capsule, 0f, 0f, 200f, 100f, 0f, 2f, sink), "steady resolve succeeds");
            c.eq(calls[0], 1, "steady resolve needs 1 call");
            c.eq(verbHits[0], 140, "steady resolve emitted 140 verbs");

            c.that(!BoxShapeNative.containsPointScaled(capsule, 10f, 10f, 200f, 100f, 2f), "5dp < 10dp misses");
            c.that(BoxShapeNative.containsPointScaled(capsule, 30f, 30f, 200f, 100f, 2f), "15dp >= 10dp hits");
        } finally {
            BoxShapeNative.setTestBackend(null);
        }

        // Hostile truncation counts beyond MAX_OUT_* are rejected without allocating.
        final int[] hostileCalls = { 0 };
        final int[][] hostile = { { BoxShapeNative.MAX_OUT_VERBS + 1, 8 }, { 8, BoxShapeNative.MAX_OUT_COORDS + 1 },
                { Integer.MAX_VALUE, Integer.MAX_VALUE } };
        for (final int[] need : hostile) {
            BoxShapeNative.setTestBackend(new BoxShapeNative.Backend() {
                @Override
                public int resolveBoxShape(
                        byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
                        byte[] outVerbs, float[] outCoords, int[] outCounts) {
                    hostileCalls[0]++;
                    outCounts[0] = need[0];
                    outCounts[1] = need[1];
                    return BoxShapeNative.STATUS_TRUNCATED;
                }

                @Override
                public boolean boxShapeContainsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
                    return false;
                }
            });
            try {
                hostileCalls[0] = 0;
                c.that(!new BoxShapeNative.Scratch().resolve(capsule, 0f, 0f, 10f, 10f, 0f, noopSink()),
                        "over-cap truncation rejected");
                c.eq(hostileCalls[0], 1, "over-cap truncation never retries");
            } finally {
                BoxShapeNative.setTestBackend(null);
            }
        }
        c.eq(BoxShapeNative.grownCapacity(128, 140, 1 << 20), 256, "grow doubles");
        c.eq(BoxShapeNative.grownCapacity(128, 1000, 1 << 20), 1000, "grow to need");
        c.eq(BoxShapeNative.grownCapacity(1 << 30, 1 << 20, 1 << 20), 1 << 20, "grow clamps without overflow");

        // P1 #8: Re-entrant Scratch.resolve inside PathSink must not corrupt the outer resolve's scratch buffers.
        BoxShapeNative.setTestBackend(new BoxShapeNative.Backend() {
            @Override
            public int resolveBoxShape(
                    byte[] shapeBytes, float x, float y, float w, float h, float insetPx,
                    byte[] outVerbs, float[] outCoords, int[] outCounts) {
                final float tag = shapeBytes[0];
                outVerbs[0] = BoxShapeNative.VERB_MOVE_TO;
                outCoords[0] = tag; outCoords[1] = 1f;
                outVerbs[1] = BoxShapeNative.VERB_LINE_TO;
                outCoords[2] = tag; outCoords[3] = 2f;
                outVerbs[2] = BoxShapeNative.VERB_CLOSE;
                outCounts[0] = 3; outCounts[1] = 4;
                return BoxShapeNative.STATUS_OK;
            }

            @Override
            public boolean boxShapeContainsPoint(byte[] shapeBytes, float px, float py, float w, float h) {
                return true;
            }
        });
        try {
            final BoxShapeNative.Scratch reentrant = new BoxShapeNative.Scratch();
            final byte[] outerShape = new byte[] { 11, 0, 0, 0 };
            final byte[] innerShape = new byte[] { 22, 0, 0, 0 };
            final float[] outerLineX = { -1f };
            final float[] innerLineX = { -1f };
            c.that(reentrant.resolve(outerShape, 0f, 0f, 10f, 10f, 0f, new BoxShapeNative.PathSink() {
                @Override public void moveTo(float x, float y) {
                    reentrant.resolve(innerShape, 0f, 0f, 10f, 10f, 0f, new BoxShapeNative.PathSink() {
                        @Override public void moveTo(float ix, float iy) {}
                        @Override public void lineTo(float ix, float iy) { innerLineX[0] = ix; }
                        @Override public void cubicTo(float a, float b, float d, float e, float f, float g) {}
                        @Override public void close() {}
                    });
                }
                @Override public void lineTo(float x, float y) { outerLineX[0] = x; }
                @Override public void cubicTo(float a, float b, float d, float e, float f, float g) {}
                @Override public void close() {}
            }), "re-entrant resolve succeeds");
            c.that(innerLineX[0] == 22f, "inner re-entrant resolve saw inner tag 22");
            c.that(outerLineX[0] == 11f, "outer resolve preserved tag 11 without scratch corruption");
        } finally {
            BoxShapeNative.setTestBackend(null);
        }

        // NativeLeafMeasurer & LeafMeasure steady-state 0-byte allocation guards (#24).
        if (Alloc.supported()) {
            final NativeLeafMeasurer nlm = new NativeLeafMeasurer(36f);
            final LeafMeasure.Input in = new LeafMeasure.Input();
            final float[] outWh = new float[2];
            final NativeLeafMeasurer.Probe probe = (inp, box) -> { box[0] = 80f; box[1] = 32f; box[2] = 40f; return true; };
            final NativeLeafMeasurer.Fallback fb = (inp, minH, wh) -> { wh[0] = 40f; wh[1] = minH; return true; };
            final Runnable probeLoop = () -> {
                for (int i = 0; i < 200; i++) nlm.measure(in, probe, fb, outWh);
            };
            for (int w = 0; w < 50; w++) probeLoop.run();
            c.eq(Alloc.bytes(probeLoop), 0L, "NativeLeafMeasurer.measure allocates 0 bytes in steady state");

            final float[] lineOut = new float[4];
            final NativeRuntime.TextMeasurer tm = (text, sz, wt, maxW, wh) -> { wh[0] = text.length() * 8f; wh[1] = sz; };
            final Runnable linesLoop = () -> {
                for (int i = 0; i < 200; i++) LeafMeasure.measureLines(tm, "SingleLabel", 14f, 400, lineOut);
            };
            for (int w = 0; w < 50; w++) linesLoop.run();
            c.eq(Alloc.bytes(linesLoop), 0L, "LeafMeasure.measureLines single-line allocates 0 bytes");
        }
    }

    private static BoxShapeNative.PathSink noopSink() {
        return new BoxShapeNative.PathSink() {
            @Override public void moveTo(float x, float y) {}
            @Override public void lineTo(float x, float y) {}
            @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {}
            @Override public void close() {}
        };
    }
}
