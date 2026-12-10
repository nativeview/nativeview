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
 *
 * Removals and non-durable additions are written with {@code apply()} (in-process readers see them
 * at once; launch handling runs on the main thread, where {@code commit()} stalls on disk I/O).
 * Durable additions use {@code commit()} so they survive the process being killed right after.
 */
final class KeyRing {
    private static final String SEPARATOR = "\n";

    private final String prefsName;
    private final String prefKey;
    private final int capacity;
    private final boolean durableAdds;
    private final Object lock = new Object();

    KeyRing(String prefsName, String prefKey, int capacity, boolean durableAdds) {
        this.prefsName = prefsName;
        this.prefKey = prefKey;
        this.capacity = capacity;
        this.durableAdds = durableAdds;
    }

    /** Adds {@code key}; returns {@code false} when it is invalid or already present. */
    boolean add(Context ctx, String key) {
        if (!NotificationValidator.isValidId(key)) return false;
        synchronized (lock) {
            final List<String> keys = load(ctx);
            if (keys.contains(key)) return false;
            keys.add(key);
            while (keys.size() > capacity) keys.remove(0);
            store(ctx, keys, durableAdds);
            return true;
        }
    }

    /** Removes {@code key}; returns {@code true} when it was present. */
    boolean remove(Context ctx, String key) {
        if (!NotificationValidator.isValidId(key)) return false;
        synchronized (lock) {
            final List<String> keys = load(ctx);
            if (!keys.remove(key)) return false;
            store(ctx, keys, false);
            return true;
        }
    }

    private SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(prefsName, Context.MODE_PRIVATE);
    }

    private List<String> load(Context ctx) {
        final String joined = prefs(ctx).getString(prefKey, "");
        final List<String> keys = new ArrayList<>();
        if (joined == null || joined.isEmpty()) return keys;
        keys.addAll(Arrays.asList(joined.split(SEPARATOR)));
        return keys;
    }

    private void store(Context ctx, List<String> keys, boolean durable) {
        final SharedPreferences.Editor edit = prefs(ctx).edit().putString(prefKey, TextUtils.join(SEPARATOR, keys));
        if (durable) {
            edit.commit();
        } else {
            edit.apply();
        }
    }
}
