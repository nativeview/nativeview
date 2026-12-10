package io.github.nativeview.notifications;

import android.content.Context;
import android.content.SharedPreferences;
import android.text.TextUtils;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Bounded, insertion-ordered set of keys persisted in private preferences, so membership survives
 * process death and Activity recreation. The oldest key is evicted once {@code capacity} is
 * exceeded. Keys must be valid notification identifiers, which never contain the separator.
 */
final class KeyRing {
    private static final String SEPARATOR = "\n";

    private final String prefsName;
    private final String prefKey;
    private final int capacity;
    private final Object lock = new Object();

    KeyRing(String prefsName, String prefKey, int capacity) {
        this.prefsName = prefsName;
        this.prefKey = prefKey;
        this.capacity = capacity;
    }

    /** Adds {@code key}; returns {@code false} when it is invalid or already present. */
    boolean add(Context ctx, String key) {
        if (!NotificationValidator.isValidId(key)) return false;
        synchronized (lock) {
            final List<String> keys = load(ctx);
            if (keys.contains(key)) return false;
            keys.add(key);
            while (keys.size() > capacity) keys.remove(0);
            store(ctx, keys);
            return true;
        }
    }

    /** Removes {@code key}; returns {@code true} when it was present. */
    boolean remove(Context ctx, String key) {
        if (!NotificationValidator.isValidId(key)) return false;
        synchronized (lock) {
            final List<String> keys = load(ctx);
            if (!keys.remove(key)) return false;
            store(ctx, keys);
            return true;
        }
    }

    private SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(prefsName, Context.MODE_PRIVATE);
    }

    private List<String> load(Context ctx) {
        final String joined = prefs(ctx).getString(prefKey, "");
        final List<String> keys = new ArrayList<>();
        if (joined.isEmpty()) return keys;
        keys.addAll(Arrays.asList(joined.split(SEPARATOR)));
        return keys;
    }

    private void store(Context ctx, List<String> keys) {
        // Synchronous: the next launch (possibly in a new process) must observe this write.
        prefs(ctx).edit().putString(prefKey, TextUtils.join(SEPARATOR, keys)).commit();
    }
}
