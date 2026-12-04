package io.github.nativeview.host;

import static io.github.nativeview.host.CloseKeyPress.UP_CONSUMED;
import static io.github.nativeview.host.CloseKeyPress.UP_FORWARD;
import static io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_ESCAPE;
import static io.github.nativeview.host.generated.NvSceneFacts.CLOSE_KEY_GO_BACK;

/**
 * {@link CloseKeyPress}: consumption is decided on the first DOWN and kept for repeats and the UP;
 * an UP without a recorded DOWN is dropped (the same cases as the C++, Swift and Dart suites).
 */
final class CloseKeyPressTest {
    private CloseKeyPressTest() {}

    private static final int FORWARD = UP_FORWARD;
    private static final int CONSUMED = UP_FORWARD | UP_CONSUMED;
    private static final int DROPPED = 0;

    static void run(Check c) {
        final CloseKeyPress p = new CloseKeyPress();
        c.that(!p.down(CLOSE_KEY_ESCAPE, false, 0), "no close target: not consumed");
        c.eq(p.up(CLOSE_KEY_ESCAPE), FORWARD, "an unconsumed press's UP is still forwarded");
        c.that(p.down(CLOSE_KEY_ESCAPE, false, 7), "owned DOWN consumed");
        c.that(p.down(CLOSE_KEY_ESCAPE, true, 0), "repeat follows the first DOWN, not the current fact");
        c.eq(p.up(CLOSE_KEY_ESCAPE), CONSUMED, "UP follows the DOWN although the overlay closed");
        c.eq(p.up(CLOSE_KEY_ESCAPE), DROPPED, "a lone UP is dropped");
        final CloseKeyPress orphan = new CloseKeyPress();
        c.that(orphan.down(CLOSE_KEY_GO_BACK, true, 7), "an orphan repeat starts the press");
        c.that(orphan.down(CLOSE_KEY_GO_BACK, true, 0), "later repeats follow it");
        c.eq(orphan.up(CLOSE_KEY_GO_BACK), CONSUMED, "its UP is paired with it");
        c.that(!orphan.down(CLOSE_KEY_ESCAPE, true, 0), "an unowned orphan repeat");
        c.eq(orphan.up(CLOSE_KEY_ESCAPE), FORWARD, "its UP is forwarded");
        c.that(!p.down("Enter", false, 7), "Enter is no close key");
        c.eq(p.up("Enter"), FORWARD, "other keys pass through");
        c.that(p.down(CLOSE_KEY_GO_BACK, false, 7), "GoBack DOWN");
        c.eq(p.up(CLOSE_KEY_ESCAPE), DROPPED, "UP matches its own key");
        c.eq(p.up(CLOSE_KEY_GO_BACK), CONSUMED, "GoBack UP");
        c.that(!p.down(CLOSE_KEY_ESCAPE, false, 0) && p.down(CLOSE_KEY_GO_BACK, false, 7), "two keys in flight");
        c.eq(p.up(CLOSE_KEY_ESCAPE), FORWARD, "the unconsumed one");
        c.eq(p.up(CLOSE_KEY_GO_BACK), CONSUMED, "the consumed one");
        c.that(p.down(CLOSE_KEY_ESCAPE, false, 7) && !p.down(CLOSE_KEY_ESCAPE, false, 0), "re-decided per press");
        c.eq(p.up(CLOSE_KEY_ESCAPE), FORWARD, "re-decided UP");
    }
}
