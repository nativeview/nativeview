package io.github.nativeview.host;

/**
 * Android exposes two independent contrast controls. The window and system-env share their
 * effective value and subscription lifetime here, without linking the JVM host to the Android SDK.
 */
public abstract class AndroidContrast {
    // Readable in Settings.Secure, but the SDK does not expose a named key.
    protected static final String HIGH_TEXT_CONTRAST = "high_text_contrast_enabled";

    protected abstract boolean highContrastText();
    protected abstract float colorContrast();
    protected abstract Runnable observeText(Runnable changed);
    protected abstract Runnable observeColor(Runnable changed);

    public final boolean isHigh() {
        try {
            if (highContrastText()) return true;
        } catch (SecurityException unavailable) {
            // A restricted settings provider must not mask the separate color preference.
        }
        try {
            return colorContrast() >= 0.5f;
        } catch (SecurityException unavailable) {
            return false;
        }
    }

    /** Observe both sources independently. Closing also disarms callbacks already in the main queue. */
    public final Runnable observe(Runnable changed) {
        final class Subscription implements Runnable {
            private volatile boolean closed;
            private Runnable text, color;

            void refresh() {
                // Only the publisher knows the last value delivered, including configuration samples.
                if (!closed) changed.run();
            }

            @Override public void run() {
                if (closed) return;
                closed = true;
                try {
                    if (text != null) text.run();
                } finally {
                    if (color != null) color.run();
                }
            }
        }
        Subscription sub = new Subscription();
        Runnable refresh = sub::refresh;
        try {
            sub.text = observeText(refresh);
        } catch (SecurityException unavailable) {
            // Permission to observe a setting is independent of permission to read it.
        }
        try {
            sub.color = observeColor(refresh);
        } catch (SecurityException unavailable) {
            // Text observation remains active.
        }
        return sub;
    }
}
