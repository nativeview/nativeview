package io.github.nativeview.host;

import java.lang.ref.WeakReference;

/**
 * The screen in front (an Android {@code Activity}), as the lifecycle callbacks of the application
 * report it. Holds it weakly, so a missed callback never keeps a closed screen alive.
 */
public final class NvForeground<S> {
    private WeakReference<S> front = new WeakReference<>(null);

    /** {@code screen} came to the front. */
    public synchronized void enter(S screen) {
        front = new WeakReference<>(screen);
    }

    /** {@code screen} is gone; returns whether it was the one in front. */
    public synchronized boolean leave(S screen) {
        if (front.get() != screen) return false;
        front = new WeakReference<>(null);
        return true;
    }

    /** The screen in front, or {@code null}. */
    public synchronized S get() {
        return front.get();
    }
}
