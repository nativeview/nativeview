package io.github.nativeview.notifications;

import android.app.NotificationManager;
import android.content.Context;
import android.service.notification.StatusBarNotification;
import android.util.AtomicFile;

import io.github.nativeview.notifications.generated.NvNotificationsPolicy;

import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Set;

/**
 * Atomic binary persistence for active live notification revisions ({@code filesDir/nv-notifications-live.bin})
 * reconciled against {@link NotificationManager#getActiveNotifications()} so monotonic {@code rev}
 * checks and {@code setOnlyAlertOnce(isUpdate)} survive process death and cold FCM wake-ups.
 */
final class NotificationLiveStore {
    static final String FILE_NAME = "nv-notifications-live.bin";
    private static final int MAGIC = 0x4E56_4C4E; // "NVLN"
    private static final int VERSION = 1;
    private static final int MAX_RECORDS = NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST;

    enum RevCheck {
        /** No active live notification is currently tracked for this id. */
        NEW,
        /** An active live notification exists and {@code rev >= lastRev}. */
        UPDATE,
        /** An active live notification exists and {@code rev < lastRev} (unsigned). */
        STALE,
    }

    private static final Object LOCK = new Object();
    private static final LinkedHashMap<String, Long> CACHE = new LinkedHashMap<>();
    private static File loadedDir;

    private NotificationLiveStore() {}

    /** Checks {@code rev} against any tracked active live notification for {@code id}. */
    static RevCheck checkRev(Context ctx, NotificationManager nm, String id, long rev) {
        synchronized (LOCK) {
            ensureLoadedLocked(ctx, nm);
            final Long lastRev = CACHE.get(id);
            if (lastRev == null) return RevCheck.NEW;
            return Long.compareUnsigned(rev, lastRev) < 0 ? RevCheck.STALE : RevCheck.UPDATE;
        }
    }

    /** Records an active live notification's latest {@code rev} and persists atomically. */
    static void recordActive(Context ctx, NotificationManager nm, String id, long rev) {
        synchronized (LOCK) {
            ensureLoadedLocked(ctx, nm);
            CACHE.remove(id);
            CACHE.put(id, rev);
            while (CACHE.size() > MAX_RECORDS) {
                final Iterator<String> it = CACHE.keySet().iterator();
                if (it.hasNext()) {
                    it.next();
                    it.remove();
                } else {
                    break;
                }
            }
            saveLocked(ctx);
        }
    }

    /** Removes {@code id} from active live tracking (on {@code Ended}, {@code cancel}, etc.). */
    static void remove(Context ctx, String id) {
        synchronized (LOCK) {
            ensureLoadedLocked(ctx, null);
            if (CACHE.remove(id) != null) {
                saveLocked(ctx);
            }
        }
    }

    /** Clears all active live notification tracking (on {@code cancelAllPackage}). */
    static void clear(Context ctx) {
        synchronized (LOCK) {
            CACHE.clear();
            loadedDir = filesDir(ctx);
            if (loadedDir != null) {
                new AtomicFile(new File(loadedDir, FILE_NAME)).delete();
            }
        }
    }

    /**
     * Loads any persisted live notification ids, clears active live tracking, and returns the
     * previously tracked ids so owner-scoped {@code cancelAll} can dismiss them reliably.
     */
    static Set<String> clearAndReturnIds(Context ctx) {
        synchronized (LOCK) {
            ensureLoadedLocked(ctx, null);
            final Set<String> ids = new HashSet<>(CACHE.keySet());
            CACHE.clear();
            loadedDir = filesDir(ctx);
            if (loadedDir != null) {
                new AtomicFile(new File(loadedDir, FILE_NAME)).delete();
            }
            return ids;
        }
    }

    /** Drops the in-memory cache without deleting disk state (simulates process death in tests). */
    static void resetCacheForTest() {
        synchronized (LOCK) {
            CACHE.clear();
            loadedDir = null;
        }
    }

    private static File filesDir(Context ctx) {
        if (ctx == null) return null;
        final Context app = ctx.getApplicationContext();
        final Context target = app != null ? app : ctx;
        return target.getFilesDir();
    }

    private static void ensureLoadedLocked(Context ctx, NotificationManager nm) {
        final File dir = filesDir(ctx);
        if (dir == null) return;
        if (dir.equals(loadedDir)) return;
        CACHE.clear();
        loadedDir = dir;

        final AtomicFile file = new AtomicFile(new File(dir, FILE_NAME));
        final LinkedHashMap<String, Long> disk = read(file);
        if (disk.isEmpty()) return;

        final Set<String> osActiveIds = activeTags(nm);
        if (osActiveIds == null) {
            CACHE.putAll(disk);
            return;
        }
        boolean pruned = false;
        for (Map.Entry<String, Long> entry : disk.entrySet()) {
            if (osActiveIds.contains(entry.getKey())) {
                CACHE.put(entry.getKey(), entry.getValue());
            } else {
                pruned = true;
            }
        }
        if (pruned) {
            saveLocked(ctx);
        }
    }

    private static Set<String> activeTags(NotificationManager nm) {
        if (nm == null) return null;
        try {
            final StatusBarNotification[] active = nm.getActiveNotifications();
            if (active == null) return new HashSet<>();
            final Set<String> tags = new HashSet<>(active.length);
            for (StatusBarNotification sbn : active) {
                if (NativeNotificationsHost.isOwnedStatusBarNotification(sbn)) {
                    tags.add(sbn.getTag());
                }
            }
            return tags;
        } catch (RuntimeException ignored) {
            return null;
        }
    }

    private static LinkedHashMap<String, Long> read(AtomicFile f) {
        final LinkedHashMap<String, Long> out = new LinkedHashMap<>();
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(f.openRead()))) {
            if (in.readInt() != MAGIC || in.readInt() != VERSION) return out;
            final int count = in.readInt();
            if (count < 0 || count > MAX_RECORDS) return out;
            for (int i = 0; i < count; i++) {
                final int len = in.readUnsignedShort();
                if (len == 0 || len > NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES) {
                    return new LinkedHashMap<>();
                }
                final byte[] bytes = new byte[len];
                in.readFully(bytes);
                final String id = new String(bytes, StandardCharsets.UTF_8);
                final long rev = in.readLong();
                if (NotificationValidator.isValidId(id)) {
                    out.put(id, rev);
                }
            }
            if (in.read() != -1) return new LinkedHashMap<>();
            return out;
        } catch (FileNotFoundException e) {
            return out;
        } catch (IOException | RuntimeException e) {
            return new LinkedHashMap<>();
        }
    }

    private static void saveLocked(Context ctx) {
        final File dir = filesDir(ctx);
        if (dir == null) return;
        final AtomicFile f = new AtomicFile(new File(dir, FILE_NAME));
        if (CACHE.isEmpty()) {
            f.delete();
            return;
        }
        FileOutputStream fos = null;
        try {
            fos = f.startWrite();
            final DataOutputStream out = new DataOutputStream(new BufferedOutputStream(fos));
            out.writeInt(MAGIC);
            out.writeInt(VERSION);
            out.writeInt(CACHE.size());
            for (Map.Entry<String, Long> entry : CACHE.entrySet()) {
                final byte[] idBytes = entry.getKey().getBytes(StandardCharsets.UTF_8);
                out.writeShort(idBytes.length);
                out.write(idBytes);
                out.writeLong(entry.getValue());
            }
            out.flush();
            f.finishWrite(fos);
        } catch (IOException | RuntimeException ignored) {
            if (fos != null) f.failWrite(fos);
        }
    }
}
