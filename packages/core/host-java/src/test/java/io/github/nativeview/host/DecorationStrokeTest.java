package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables.Values.TextDecoration;
import io.github.nativeview.host.generated.NvTables.Values.TextDecorationStyle;

/** Where lines of text stand, in pixels, and how runs carry their color, thickness and offset. */
final class DecorationStrokeTest {
    private static final float AUTO = Float.NaN;

    private DecorationStrokeTest() {}

    static void run(Check c) {
        final int all = TextDecoration.UNDERLINE | TextDecoration.OVERLINE | TextDecoration.LINE_THROUGH;
        c.that(DecorationStroke.custom(all, TextDecorationStyle.SOLID, 0) == TextDecoration.OVERLINE, "solid: only the overline");
        c.that(DecorationStroke.custom(all, TextDecorationStyle.SOLID, NvRuntimeAbi.TEXT_DECORATION_SET_COLOR) == all,
                "own color: every line");
        c.that(DecorationStroke.custom(all, TextDecorationStyle.SOLID, NvRuntimeAbi.TEXT_DECORATION_SET_THICKNESS) == all,
                "own thickness: every line");
        c.that(DecorationStroke.custom(all, TextDecorationStyle.WAVY, 0) == all, "another style: every line");
        c.that(DecorationStroke.custom(0, TextDecorationStyle.WAVY, NvRuntimeAbi.TEXT_DECORATION_SET_COLOR) == 0,
                "no line stays no line");
        c.that(DecorationStroke.custom(TextDecoration.LINE_THROUGH, TextDecorationStyle.SOLID,
                NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) == 0, "underline offset alone does not claim line-through");
        c.that(DecorationStroke.custom(TextDecoration.UNDERLINE | TextDecoration.LINE_THROUGH, TextDecorationStyle.SOLID,
                NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) == TextDecoration.UNDERLINE,
                "underline offset claims only underline, leaving line-through on native path");
        c.that(DecorationStroke.custom(TextDecoration.UNDERLINE, TextDecorationStyle.SOLID,
                NvRuntimeAbi.TEXT_DECORATION_SET_OFFSET) == TextDecoration.UNDERLINE, "underline offset claims underline");

        final DecorationStroke.Intervals iv = new DecorationStroke.Intervals();
        iv.add(50f, 58f);
        iv.add(0f, 18f);
        iv.add(18.2f, 38f);
        iv.add(58f, 50f);
        iv.add(10f, 10f);
        iv.add(Float.NaN, 5f);
        iv.sortAndMerge(0.5f);
        c.that(iv.size() == 2, "two disjoint visual intervals");
        near(c, iv.start(0), 0f, "first start");
        near(c, iv.end(0), 38f, "first end");
        near(c, iv.start(1), 50f, "second start");
        near(c, iv.end(1), 58f, "second end");

        final DecorationStroke s = new DecorationStroke();
        final int under = TextDecoration.UNDERLINE, solid = TextDecorationStyle.SOLID;
        s.place(under, solid, 2f, 4f, 3f, 48f, -45f, 12f);
        near(c, s.thickness, 6f, "thickness in pixels");
        near(c, s.center - s.thickness / 2f, 12f, "the offset is the upper edge");
        s.place(under, solid, 2f, -4f, 3f, 48f, -45f, 12f);
        near(c, s.center - s.thickness / 2f, -12f, "a negative offset lifts the line");
        s.place(under, solid, 0f, 4f, 3f, 48f, -45f, 12f);
        near(c, s.thickness, 1f, "zero is one pixel");
        s.place(under, solid, AUTO, AUTO, 3f, 48f, -45f, 12f);
        final float top = s.center - s.thickness / 2f;
        s.place(under, solid, 4f, AUTO, 3f, 48f, -45f, 12f);
        near(c, s.center - s.thickness / 2f, top, "a thicker underline grows down");
        s.place(under, TextDecorationStyle.DOUBLE, 2f, 4f, 3f, 48f, -45f, 12f);
        near(c, s.center - s.pitch / 2f - s.thickness / 2f, 12f, "the first of two lines stands at the offset");
        near(c, s.pitch, 9f, "one point between two lines");
        s.place(TextDecoration.LINE_THROUGH, solid, AUTO, AUTO, 3f, 48f, -45f, 12f);
        final float middle = s.center;
        s.place(TextDecoration.LINE_THROUGH, solid, 5f, 9f, 3f, 48f, -45f, 12f);
        near(c, s.center, middle, "a thicker line-through keeps its middle, and ignores the offset");
        s.place(TextDecoration.LINE_THROUGH, TextDecorationStyle.DOUBLE, AUTO, AUTO, 3f, 48f, -45f, 12f);
        final float dblCenter = s.center, dblPitch = s.pitch, dblThick = s.thickness;
        s.place(TextDecoration.LINE_THROUGH, TextDecorationStyle.DOUBLE, AUTO, 3f, 3f, 48f, -45f, 12f);
        near(c, s.center, dblCenter, "double line-through center ignores underline offset");
        near(c, s.pitch, dblPitch, "double line-through pitch ignores underline offset");
        near(c, s.thickness, dblThick, "double line-through thickness ignores underline offset");
        s.place(TextDecoration.OVERLINE, solid, 1f, AUTO, 3f, 48f, -45f, 12f);
        final float lower = s.center + s.thickness / 2f;
        s.place(TextDecoration.OVERLINE, solid, 5f, AUTO, 3f, 48f, -45f, 12f);
        near(c, s.center + s.thickness / 2f, lower, "a thicker overline grows up");

        final PackedSceneBuilder b = new PackedSceneBuilder(4, 1L, 1);
        b.node(1, 0, 0f, 0f, 100f, 40f);
        b.node(2, 1, 0f, 0f, 100f, 40f);
        final PackedSceneBuilder.RunSpec run = PackedSceneBuilder.RunSpec.simple("ab", 2, 0xFF0000FF, 16f, 400);
        b.paragraph(2, run.withDecoration(under, TextDecorationStyle.DASHED, 0x80112233, 2.5f, -1f), run.withDecoration(under, solid, null, AUTO, AUTO));
        final SceneReader scene = new SceneReader().attach(b.header(), b.slabs());
        final ParagraphSlabs p = scene.paragraphs();
        final int at = p.runOffset(scene.paragraphSlot(2));
        c.that(p.runTextDecorationStyle(at) == TextDecorationStyle.DASHED, "style");
        c.that(p.runDecorationSet(at) == 7 && p.runDecorationColor(at) == 0x80112233, "color");
        c.that(p.runDecorationThickness(at) == 2.5f && p.runUnderlineOffset(at) == -1f, "thickness and offset");
        c.that(p.runDecorationSet(at + 1) == 0 && p.runDecorationColor(at + 1) == 0xFF0000FF, "no color: the text's");
        c.that(Float.isNaN(p.runDecorationThickness(at + 1)) && Float.isNaN(p.runUnderlineOffset(at + 1)), "none: NaN");
    }

    private static void near(Check c, float actual, float expected, String what) {
        c.that(Math.abs(actual - expected) < 1e-3f, what + ": " + actual + " != " + expected);
    }
}
