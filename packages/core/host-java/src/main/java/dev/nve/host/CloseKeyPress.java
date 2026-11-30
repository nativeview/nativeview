package dev.nve.host;

import dev.nve.host.generated.NveSceneFacts;

/**
 * Whether a host consumes the press of a close-request key ({@link NveSceneFacts#isCloseRequestKey},
 * [INV:close-request-single-path]). The answer is decided once, on the press's first DOWN, from
 * the {@code close_target} scene fact, and kept for its repeats and its UP: the overlay is closed
 * by the time the UP arrives, so the UP of a consumed press is still consumed and a lone UP (its
 * DOWN went elsewhere) never is. The host forwards every DOWN and UP as a plain key itself.
 */
public final class CloseKeyPress {
    /** The close key whose in-flight press is consumed, else {@code null}. */
    private String consumed;

    /** A DOWN of {@code key}; {@code closeTarget} is the last frame's fact. Returns whether it is consumed. */
    public boolean down(String key, boolean repeat, int closeTarget) {
        if (!repeat) consumed = closeTarget != 0 && NveSceneFacts.isCloseRequestKey(key) ? key : null;
        return key.equals(consumed);
    }

    /** The UP of {@code key}: consumed iff its DOWN was. */
    public boolean up(String key) {
        if (!key.equals(consumed)) return false;
        consumed = null;
        return true;
    }
}
