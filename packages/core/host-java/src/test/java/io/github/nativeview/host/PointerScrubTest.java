package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.nio.ByteBuffer;

/** {@link PointerScrub} forwards samples and applies core's verdict, never one of its own. */
final class PointerScrubTest {
    private PointerScrubTest() {}

    /** Records the sample core would receive and answers with {@link #answer}. */
    private static final class Core implements EventSink {
        final EventRingWriter ring = new EventRingWriter(ByteBuffer.allocate(256), 1);
        final EventRingReader reader = new EventRingReader();
        int answer;
        int samples;

        @Override
        public int send(FrameHost.EventWriter writer) {
            ring.reset();
            writer.write(ring);
            samples++;
            return NvRuntimeAbi.STATUS_OK;
        }

        @Override
        public int sendEx(FrameHost.EventWriter writer, int[] out) {
            out[1] = answer;
            return send(writer);
        }

        String last() {
            reader.attach(ring.buffer(), ring.length());
            return reader.event(0) + ":" + reader.node(0) + ":" + reader.payloadU32(0, 4) + "@" + reader.payloadU32(0, 2);
        }
    }

    private static final class Menu implements PointerScrub.Menu {
        int node;
        int row;
        int highlighted;
        int activated;
        int ticks;
        int impacts;

        @Override
        public void hitTest(float x, float y, PointerScrub.Target out) {
            out.nodeId = node;
            out.row = row;
        }

        @Override
        public void highlightRow(int row) {
            highlighted = row;
        }

        @Override
        public void activateRow(int row) {
            activated = row;
        }

        @Override
        public void selectionHaptic() {
            ticks++;
        }

        @Override
        public void impactHaptic() {
            impacts++;
        }
    }

    static void run(Check c) {
        final int down = NvAbi.INTERACTION_EVENT_POINTER_DOWN;
        final int move = NvAbi.INTERACTION_EVENT_POINTER_MOVE;
        final int up = NvAbi.INTERACTION_EVENT_POINTER_UP;
        final int cancel = NvAbi.INTERACTION_EVENT_POINTER_CANCEL;
        final int entered = NvRuntimeAbi.POINTER_OUTCOME_TARGETED | NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_SELECTION;
        final int committed = NvRuntimeAbi.POINTER_OUTCOME_TARGETED | NvRuntimeAbi.POINTER_OUTCOME_HAPTIC_IMPACT;
        final int touch = NvAbi.POINTER_TYPE_TOUCH;
        final Core core = new Core();
        final Menu menu = new Menu();
        final PointerScrub scrub = new PointerScrub(menu);

        scrub.move(1L, 0f, 0f);
        scrub.up(1L, 0f, 0f);
        c.eq(core.samples, 0, "an idle scrub sends nothing");

        menu.row = 3;
        scrub.begin(core, 7, touch, 1L, 5f, 5f);
        c.eq(core.last(), down + ":0:0@7", "the start names no target");
        scrub.move(2L, 5f, 6f);
        c.eq(core.last(), move + ":0:3@7", "a row travels as a host token");
        c.eq(menu.highlighted, 0, "core has not accepted the row (below the threshold)");
        core.answer = entered;
        scrub.move(3L, 5f, 40f);
        c.that(menu.highlighted == 3 && menu.ticks == 1, "core accepted the row: highlight and one tick");

        menu.node = 12;
        scrub.move(4L, 5f, 60f);
        c.eq(core.last(), move + ":12:0@7", "a node wins over the row under it");
        c.eq(menu.highlighted, 0, "the row highlight leaves for the node");
        core.answer = committed;
        scrub.up(5L, 5f, 60f);
        c.eq(core.last(), up + ":12:0@7", "release over the node");
        c.that(menu.activated == 0 && menu.impacts == 1 && !scrub.isActive(), "core presses nodes, not the menu");

        menu.node = 0;
        core.answer = entered;
        scrub.begin(core, 7, touch, 6L, 5f, 5f);
        scrub.move(7L, 5f, 40f);
        core.answer = committed;
        scrub.up(8L, 5f, 40f);
        c.that(menu.activated == 3 && menu.highlighted == 0 && menu.impacts == 2, "an accepted row release activates the row");

        menu.activated = 0;
        core.answer = 0;
        scrub.begin(core, 7, touch, 9L, 5f, 5f);
        scrub.up(10L, 5f, 5f);
        c.eq(menu.activated, 0, "a refused release activates nothing");

        core.answer = entered;
        scrub.begin(core, 7, touch, 11L, 5f, 5f);
        scrub.move(12L, 5f, 40f);
        scrub.cancel();
        c.eq(core.last(), cancel + ":0:0@7", "cancel reaches core without a target");
        c.eq(menu.highlighted, 0, "cancel clears the row");

        scrub.begin(core, 7, touch, 13L, 5f, 5f);
        scrub.move(14L, 5f, 40f);
        scrub.secondPointer(8, 15L);
        c.eq(core.last(), down + ":0:0@8", "core sees the second pointer");
        c.that(menu.highlighted == 0 && !scrub.isActive() && menu.activated == 0, "a second pointer ends the scrub");
    }
}
