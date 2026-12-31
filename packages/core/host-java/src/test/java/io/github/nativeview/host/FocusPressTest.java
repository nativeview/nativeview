package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvPressPolicy;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.host.generated.PressFocusVectors;

/** The press that moves the focus, over the generated vectors of the Rust reference ([INV:press-focus-conformance]). */
final class FocusPressTest {
    private FocusPressTest() {}

    static void run(Check c) {
        for (PressFocusVectors.Target v : PressFocusVectors.targets()) goesWhereTheReferenceSays(c, v);
        for (PressFocusVectors.Gesture v : PressFocusVectors.gestures()) findsThePressOfTheReference(c, v);
        withoutATable(c);
        forgets(c);
    }

    private static SceneReader scene(PressFocusVectors.Target v) {
        final PackedSceneBuilder b = new PackedSceneBuilder(v.nodes.length + 1, 1L, 0);
        for (int slot = 1; slot <= v.nodes.length; slot++) {
            final PressFocusVectors.Node n = v.nodes[slot - 1];
            b.generation(slot, 0);
            if (slot > 1) b.node(slot, n.parent, 0f, 0f, 10f, 10f);
            if (n.isFocusable) b.focusable(slot);
        }
        final PackedTable interaction =
                b.table(NvTables.Interaction.KEY, 0, NvTables.Interaction.WORDS, false).withDefaults(NvTables.Interaction.defaults());
        for (int slot = 1; slot <= v.nodes.length; slot++) {
            if (v.nodes[slot - 1].keepsFocus) interaction.set(slot, NvTables.Interaction.KEEP_FOCUS_ON_PRESS, 1);
        }
        return b.attach(new SceneReader());
    }

    private static void goesWhereTheReferenceSays(Check c, PressFocusVectors.Target v) {
        final SceneReader s = scene(v);
        for (PressFocusVectors.Press p : v.presses) {
            c.eq(FocusPress.target(s, p.hit, p.focused), p.target, v.name + ": a press on " + p.hit + " while " + p.focused + " has the focus");
        }
    }

    private static void findsThePressOfTheReference(Check c, PressFocusVectors.Gesture v) {
        final FocusPress press = new FocusPress(v.slop, v.longPressMs);
        for (int i = 0; i < v.samples.length; i++) {
            final PressFocusVectors.Sample s = v.samples[i];
            c.that(press.before(s.event, s.id, s.pointerType, s.x, s.y, s.timestampUs) == s.before, v.name + ": before the app hears of sample " + i);
            c.that(press.after(s.event, s.pointerType, s.button, s.outcome) == s.after, v.name + ": after the app heard of sample " + i);
        }
    }

    private static void withoutATable(Check c) {
        final PackedSceneBuilder b = new PackedSceneBuilder(4, 1L, 0).node(2, 1, 0f, 0f, 10f, 10f).node(3, 2, 0f, 0f, 10f, 10f).focusable(2);
        final SceneReader s = b.attach(new SceneReader());
        c.eq(FocusPress.target(s, s.nodeId(3), 0), s.nodeId(2), "no interaction table: only the fact decides");
        c.eq(FocusPress.target(s, s.nodeId(1), s.nodeId(2)), 0, "no interaction table: the root blurs");
    }

    private static void forgets(Check c) {
        final FocusPress press = new FocusPress(0f, 0);
        final int touch = NvAbi.POINTER_TYPE_TOUCH;
        press.before(NvAbi.INTERACTION_EVENT_POINTER_DOWN, 1, touch, 0f, 0f, 0L);
        press.clear();
        c.that(!press.before(NvAbi.INTERACTION_EVENT_POINTER_UP, 1, touch, 0f, 0f, 1000L), "a cleared contact is no press");
        press.before(NvAbi.INTERACTION_EVENT_POINTER_DOWN, 2, touch, 0f, 0f, 2000L);
        c.that(press.before(NvAbi.INTERACTION_EVENT_POINTER_UP, 2, touch, 0f, 0f, 3000L), "the next one is");
        press.before(NvAbi.INTERACTION_EVENT_POINTER_DOWN, 3, touch, 0f, 0f, 0L);
        c.that(!press.before(NvAbi.INTERACTION_EVENT_POINTER_UP, 3, touch, 0f, 0f, NvPressPolicy.LONG_PRESS_MS * 1000L),
                "without a time of the OS, the default says what a long press is");
    }
}
