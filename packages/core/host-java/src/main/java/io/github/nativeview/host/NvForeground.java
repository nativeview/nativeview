package io.github.nativeview.host;

import java.lang.ref.WeakReference;
import java.util.function.Predicate;

/**
 * The screen in front (an Android {@code Activity}), as the lifecycle callbacks of the application
 * report it. Holds it weakly, so a missed callback never keeps a closed screen alive, and a screen
 * that is closing is never the one in front.
 */
public final class NvForeground<S> {
    private final Predicate<S> isClosing;
    private WeakReference<S> front = new WeakReference<>(null);

    /** {@code isClosing} tells whether a screen is about to go or is gone. */
    public NvForeground(Predicate<S> isClosing) {
        this.isClosing = isClosing;
    }

    /** {@code screen} came to the front; returns whether it counts, which one that is closing does not. */
    public synchronized boolean enter(S screen) {
        if (isClosing.test(screen)) return false;
        front = new WeakReference<>(screen);
        return true;
    }

    /** {@code screen} is gone; returns whether it was the one in front. */
    public synchronized boolean leave(S screen) {
        if (front.get() != screen) return false;
        front = new WeakReference<>(null);
        return true;
    }

    /** The screen in front, or {@code null}. */
    public synchronized S get() {
        final S screen = front.get();
        return screen == null || isClosing.test(screen) ? null : screen;
    }
}
