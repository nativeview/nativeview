package io.github.nativeview.modules.widgets;

import io.github.nativeview.host.WireCodec;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Set;

/**
 * Atomic binary persistence for active Android Live Updates ({@code live-updates.bin} inside the
 * widgets shared container directory) so {@code updateLiveActivity}, {@code endLiveActivity}, and
 * {@code activeLiveActivities} survive process death and cold background FCM wake-ups.
 */
final class LiveUpdateStore {
    private static final int MAGIC = 0x4E56_4C55; // "NVLU"
    private static final int VERSION = 1;
    private static final int MAX_RECORDS = 64;
    static final String FILENAME = "live-updates.bin";

    static final class PersistedRecord {
        final String activityId;
        final int notificationId;
        final String kind;
        final long lastRev;
        final WidgetTypes.LiveActivitySummary lastSummary;
        final boolean isPromoted;

        PersistedRecord(
                String activityId,
                int notificationId,
                String kind,
                long lastRev,
                WidgetTypes.LiveActivitySummary lastSummary,
                boolean isPromoted) {
            this.activityId = activityId;
            this.notificationId = notificationId;
            this.kind = kind;
            this.lastRev = lastRev;
            this.lastSummary = lastSummary;
            this.isPromoted = isPromoted;
        }
    }

    private static final Object STORE_IO_LOCK = new Object();
    private final File file;

    LiveUpdateStore(File directory) {
        this.file = directory != null ? new File(directory, FILENAME) : null;
    }

    List<PersistedRecord> load(Set<Integer> osActiveNotificationIds) {
        if (file == null || !file.isFile()) {
            return Collections.emptyList();
        }
        final byte[] raw;
        synchronized (STORE_IO_LOCK) {
            raw = readFileBytes(file);
        }
        if (raw == null || raw.length < 12) {
            return Collections.emptyList();
        }
        try {
            final List<PersistedRecord> decoded = decode(raw);
            if (osActiveNotificationIds == null) {
                return decoded;
            }
            final List<PersistedRecord> live = new ArrayList<>(decoded.size());
            boolean pruned = false;
            for (PersistedRecord rec : decoded) {
                if (osActiveNotificationIds.contains(rec.notificationId)) {
                    live.add(rec);
                } else {
                    pruned = true;
                }
            }
            if (pruned) {
                save(live);
            }
            return live;
        } catch (RuntimeException ignored) {
            // Corrupt or incompatible store file: reset cleanly without crashing startup.
            return Collections.emptyList();
        }
    }

    void save(List<PersistedRecord> records) {
        if (file == null) {
            return;
        }
        final byte[] encoded = encode(records);
        synchronized (STORE_IO_LOCK) {
            final File parent = file.getParentFile();
            if (parent != null && !parent.exists()) {
                //noinspection ResultOfMethodCallIgnored
                parent.mkdirs();
            }
            final File tmp = new File(parent, FILENAME + ".tmp");
            try (FileOutputStream fos = new FileOutputStream(tmp)) {
                fos.write(encoded);
                fos.getFD().sync();
            } catch (IOException ignored) {
                //noinspection ResultOfMethodCallIgnored
                tmp.delete();
                return;
            }
            if (!tmp.renameTo(file)) {
                // Fallback for filesystems where renameTo fails over an existing file.
                //noinspection ResultOfMethodCallIgnored
                file.delete();
                if (!tmp.renameTo(file)) {
                    //noinspection ResultOfMethodCallIgnored
                    tmp.delete();
                }
            }
        }
    }

    static byte[] encode(List<PersistedRecord> records) {
        final int count = Math.min(records.size(), MAX_RECORDS);
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU32(MAGIC);
        w.putU32(VERSION);
        w.putU32(count);
        for (int i = 0; i < count; i++) {
            final PersistedRecord rec = records.get(i);
            w.putStr(rec.activityId);
            w.putU32(rec.notificationId);
            w.putStr(rec.kind);
            w.putU64(rec.lastRev);
            w.putBool(rec.isPromoted);
            WidgetWireCodec.putOptLiveActivitySummary(w, rec.lastSummary);
        }
        return w.toByteArray();
    }

    static List<PersistedRecord> decode(byte[] bytes) {
        final WireCodec.Reader r = new WireCodec.Reader(bytes);
        final int magic = r.readU32();
        final int version = r.readU32();
        if (magic != MAGIC || version != VERSION) {
            return Collections.emptyList();
        }
        final int count = r.readU32();
        if (count < 0 || count > MAX_RECORDS) {
            return Collections.emptyList();
        }
        final List<PersistedRecord> out = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            final String activityId = r.readStr();
            final int notificationId = r.readU32();
            final String kind = r.readStr();
            final long lastRev = r.readU64();
            final boolean isPromoted = r.readBool();
            final WidgetTypes.LiveActivitySummary summary = WidgetWireCodec.readOptLiveActivitySummary(r);
            out.add(new PersistedRecord(activityId, notificationId, kind, lastRev, summary, isPromoted));
        }
        r.requireEnd();
        return out;
    }

    private static byte[] readFileBytes(File f) {
        try (FileInputStream fis = new FileInputStream(f);
             ByteArrayOutputStream bos = new ByteArrayOutputStream((int) Math.min(f.length(), 65_536))) {
            final byte[] buf = new byte[4096];
            int n;
            int total = 0;
            while ((n = fis.read(buf)) > 0) {
                total += n;
                if (total > 512 * 1024) {
                    return null;
                }
                bos.write(buf, 0, n);
            }
            return bos.toByteArray();
        } catch (IOException ignored) {
            return null;
        }
    }
}
