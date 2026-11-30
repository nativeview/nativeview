package dev.nve.host;

import static dev.nve.host.generated.NveSceneFacts.CLOSE_KEY_ESCAPE;
import static dev.nve.host.generated.NveSceneFacts.CLOSE_KEY_GO_BACK;

/** {@link CloseKeyPress}: consumption is decided on the first DOWN and kept for repeats and the UP. */
final class CloseKeyPressTest {
    private CloseKeyPressTest() {}

    static void run(Check c) {
        final CloseKeyPress p = new CloseKeyPress();
        // No overlay owns the request: forwarded, never consumed.
        c.that(!p.down(CLOSE_KEY_ESCAPE, false, 0) && !p.up(CLOSE_KEY_ESCAPE), "no close target: not consumed");
        // An owned press: DOWN, its repeats and its UP are consumed even after the overlay closed.
        c.that(p.down(CLOSE_KEY_ESCAPE, false, 7), "owned DOWN consumed");
        c.that(p.down(CLOSE_KEY_ESCAPE, true, 0), "repeat follows the first DOWN, not the current fact");
        c.that(p.up(CLOSE_KEY_ESCAPE), "UP follows the DOWN although the overlay closed");
        c.that(!p.up(CLOSE_KEY_ESCAPE), "a lone UP is never consumed");
        // A repeat without a first DOWN (focus entered mid-press) is not consumed.
        c.that(!new CloseKeyPress().down(CLOSE_KEY_GO_BACK, true, 7), "orphan repeat not consumed");
        // Only close-request keys; another key's UP never steals a pending close key's answer.
        c.that(!p.down("Enter", false, 7) && !p.up("Enter"), "Enter is no close key");
        c.that(p.down(CLOSE_KEY_GO_BACK, false, 7) && !p.up(CLOSE_KEY_ESCAPE) && p.up(CLOSE_KEY_GO_BACK), "UP matches its own key");
        // A new first DOWN re-decides from the current fact.
        c.that(p.down(CLOSE_KEY_ESCAPE, false, 7) && !p.down(CLOSE_KEY_ESCAPE, false, 0) && !p.up(CLOSE_KEY_ESCAPE), "re-decided per press");
    }
}
