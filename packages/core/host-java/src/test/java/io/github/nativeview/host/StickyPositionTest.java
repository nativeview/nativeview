package io.github.nativeview.host;

final class StickyPositionTest {
    private StickyPositionTest() {}

    static void run(Check c) {
        final float nan = Float.NaN;
        // Top sticky: before, during, pushed out.
        c.that(Math.abs(StickyPosition.clampAxis(120f, 40f, 100f, 400f, 0f, 300f, 0f, 10f, nan, true)) < 1e-4f,
                "top before threshold");
        c.that(Math.abs(StickyPosition.clampAxis(120f, 40f, 100f, 400f, 0f, 300f, 200f, 10f, nan, true) - 90f) < 1e-4f,
                "top clamped mid-scroll");
        c.that(Math.abs(StickyPosition.clampAxis(120f, 40f, 100f, 400f, 0f, 300f, 480f, 10f, nan, true) - 340f) < 1e-4f,
                "top pushed out by containing block");

        // Simultaneous top + bottom.
        c.that(Math.abs(StickyPosition.clampAxis(500f, 40f, 0f, 1000f, 0f, 200f, 0f, 10f, 10f, true) + 350f) < 1e-4f,
                "both top+bottom pulls up at sy=0");
        c.that(Math.abs(StickyPosition.clampAxis(500f, 40f, 0f, 1000f, 0f, 200f, 400f, 10f, 10f, true)) < 1e-4f,
                "both top+bottom normal flow at sy=400");
        c.that(Math.abs(StickyPosition.clampAxis(500f, 40f, 0f, 1000f, 0f, 200f, 600f, 10f, 10f, true) - 110f) < 1e-4f,
                "both top+bottom pushes down at sy=600");

        // LTR vs RTL precedence (CSS Position 3 §3.5 oversized-box inset reduction) + one-sided oversized + RTL negative scroll_x.
        c.that(Math.abs(StickyPosition.clampAxis(500f, 300f, 0f, 1000f, 0f, 200f, 0f, 10f, 10f, true) + 490f) < 1e-4f,
                "LTR oversized pins start at sx=0");
        c.that(Math.abs(StickyPosition.clampAxis(500f, 300f, 0f, 1000f, 0f, 200f, 600f, 10f, 10f, true) - 110f) < 1e-4f,
                "LTR oversized sticks left at sx=600");
        c.that(Math.abs(StickyPosition.clampAxis(500f, 300f, 0f, 1000f, 0f, 200f, 0f, 10f, 10f, false) + 500f) < 1e-4f,
                "RTL oversized pins end and clamps at cb_min");
        c.that(Math.abs(StickyPosition.clampAxis(500f, 300f, 0f, 1000f, 0f, 200f, 400f, nan, 10f, true) + 100f) < 1e-4f,
                "one-sided oversized right inset reduces per CSS §3.5");
        c.that(Math.abs(StickyPosition.clampAxis(0f, 300f, 0f, 1000f, 0f, 200f, 200f, 10f, nan, false) - 100f) < 1e-4f,
                "one-sided oversized left inset in RTL reduces per CSS §3.5");
        c.that(Math.abs(StickyPosition.clampAxis(100f, 100f, -400f, 600f, 0f, 200f, -200f, nan, 10f, false) + 210f) < 1e-4f,
                "RTL negative scroll_x");

        // Negative inset & NaN safety.
        c.that(Math.abs(StickyPosition.clampAxis(100f, 40f, 0f, 500f, 0f, 300f, 120f, -10f, nan, true) - 10f) < 1e-4f,
                "negative top inset");
        c.that(StickyPosition.clampAxis(nan, 40f, 0f, 400f, 0f, 200f, Float.POSITIVE_INFINITY, nan, nan, true) == 0f,
                "NaN/Inf safe");

        // Constraint evaluation.
        final StickyPosition.Constraint con = new StickyPosition.Constraint(
                2, 0f, 120f, 300f, 40f, 0f, 100f, 300f, 400f, 0f, 0f, 300f, 300f,
                10f, nan, nan, nan, false);
        final float[] out = new float[2];
        StickyPosition.computeOffset(con, 0f, 200f, out);
        c.that(out[0] == 0f && Math.abs(out[1] - 90f) < 1e-4f, "Constraint computeOffset");
    }
}
