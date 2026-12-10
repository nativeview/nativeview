package io.github.nativeview.notifications;

import android.content.Context;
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
import java.util.ArrayList;
import java.util.List;

/**
 * Persists scheduled notifications in {@code filesDir/nv_scheduled_notifications.bin} so
 * {@link NotificationBootReceiver} can restore their alarms after a reboot or app update.
 *
 * Compact versioned binary ({@link DataOutputStream}, zero JSON), written atomically through
 * {@link AtomicFile}, capped at {@code MAX_NOTIFICATION_PENDING_LIST} entries (the oldest is evicted,
 * matching {@code MemoryNotifications}). A corrupt or foreign file reads as empty, and every decoded
 * entry is re-validated before use.
 */
final class NotificationScheduleStore {
    private NotificationScheduleStore() {}

    static final String FILE_NAME = "nv_scheduled_notifications.bin";
    private static final int MAGIC = 0x4E56534E; // "NVSN"
    private static final int VERSION = 1;
    private static final Object LOCK = new Object();

    /** One scheduled notification and its next delivery time. */
    static final class Entry {
        final NotificationContent content;
        final long nextFireMs;

        Entry(NotificationContent content, long nextFireMs) {
            this.content = content;
            this.nextFireMs = nextFireMs;
        }
    }

    private static AtomicFile file(Context ctx) {
        return new AtomicFile(new File(ctx.getFilesDir(), FILE_NAME));
    }

    static List<Entry> load(Context ctx) {
        synchronized (LOCK) {
            return read(file(ctx));
        }
    }

    static Entry find(Context ctx, String id) {
        for (Entry e : load(ctx)) {
            if (e.content.id.equals(id)) return e;
        }
        return null;
    }

    /** Inserts or replaces {@code entry}; returns the entry evicted to stay within the cap, if any. */
    static Entry upsert(Context ctx, Entry entry) {
        synchronized (LOCK) {
            final AtomicFile f = file(ctx);
            final List<Entry> all = read(f);
            Entry evicted = null;
            boolean replaced = false;
            for (int i = 0; i < all.size(); i++) {
                if (all.get(i).content.id.equals(entry.content.id)) {
                    all.set(i, entry);
                    replaced = true;
                    break;
                }
            }
            if (!replaced) {
                if (all.size() >= NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST) {
                    evicted = all.remove(0);
                }
                all.add(entry);
            }
            write(f, all);
            return evicted;
        }
    }

    /** Removes {@code id}; returns {@code true} when it was stored. */
    static boolean remove(Context ctx, String id) {
        synchronized (LOCK) {
            final AtomicFile f = file(ctx);
            final List<Entry> all = read(f);
            for (int i = 0; i < all.size(); i++) {
                if (all.get(i).content.id.equals(id)) {
                    all.remove(i);
                    write(f, all);
                    return true;
                }
            }
            return false;
        }
    }

    /** Removes every entry and returns them (so their alarms can be cancelled). */
    static List<Entry> clear(Context ctx) {
        synchronized (LOCK) {
            final AtomicFile f = file(ctx);
            final List<Entry> all = read(f);
            f.delete();
            return all;
        }
    }

    private static List<Entry> read(AtomicFile f) {
        final List<Entry> out = new ArrayList<>();
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(f.openRead()))) {
            if (in.readInt() != MAGIC || in.readInt() != VERSION) return out;
            final int count = in.readInt();
            if (count < 0 || count > NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST) return out;
            for (int i = 0; i < count; i++) {
                final long nextFire = in.readLong();
                final NotificationContent clean = NotificationValidator.sanitize(readContent(in));
                if (clean != null && clean.isScheduled()) out.add(new Entry(clean, nextFire));
            }
            return out;
        } catch (FileNotFoundException e) {
            return out;
        } catch (IOException | RuntimeException e) {
            return new ArrayList<>();
        }
    }

    private static void write(AtomicFile f, List<Entry> entries) {
        FileOutputStream fos = null;
        try {
            fos = f.startWrite();
            final DataOutputStream out = new DataOutputStream(new BufferedOutputStream(fos));
            out.writeInt(MAGIC);
            out.writeInt(VERSION);
            out.writeInt(entries.size());
            for (Entry e : entries) {
                out.writeLong(e.nextFireMs);
                writeContent(out, e.content);
            }
            out.flush();
            f.finishWrite(fos);
        } catch (IOException e) {
            if (fos != null) f.failWrite(fos);
        }
    }

    private static void writeContent(DataOutputStream out, NotificationContent c) throws IOException {
        out.writeUTF(c.id);
        out.writeUTF(c.title);
        out.writeUTF(c.body);
        writeOpt(out, c.subtitle);
        writeOpt(out, c.tag);
        writeOpt(out, c.channelId);
        out.writeByte(c.urgency);
        out.writeBoolean(c.silent);
        out.writeBoolean(c.badge != null);
        if (c.badge != null) out.writeInt(c.badge);
        writeOpt(out, c.url);
        final NotificationContent.Trigger t = c.trigger;
        out.writeByte(t.kind);
        out.writeLong(t.valueI64);
        out.writeByte(t.hour);
        out.writeByte(t.minute);
        out.writeByte(t.weekday);
        out.writeBoolean(t.repeats);
        out.writeBoolean(t.exact);
        out.writeByte(c.actions.size());
        for (NotificationContent.Action a : c.actions) {
            out.writeUTF(a.id);
            out.writeUTF(a.label);
            out.writeByte(a.kind);
            out.writeBoolean(a.destructive);
            out.writeBoolean(a.foreground);
            writeOpt(out, a.inputPlaceholder);
            writeOpt(out, a.submitLabel);
        }
        out.writeByte(c.attachments.size());
        for (NotificationContent.Attachment a : c.attachments) {
            out.writeUTF(a.uri);
            out.writeByte(a.kind);
            writeOpt(out, a.mimeType);
        }
        out.writeByte(c.data.size());
        for (NotificationContent.DataEntry d : c.data) {
            out.writeUTF(d.key);
            out.writeUTF(d.value);
        }
        out.writeBoolean(c.isRemote);
    }

    private static NotificationContent readContent(DataInputStream in) throws IOException {
        final NotificationContent.Builder b = NotificationContent.builder(in.readUTF(), in.readUTF())
                .body(in.readUTF())
                .subtitle(readOpt(in))
                .tag(readOpt(in))
                .channelId(readOpt(in))
                .urgency(in.readUnsignedByte())
                .silent(in.readBoolean());
        if (in.readBoolean()) b.badge(in.readInt());
        b.url(readOpt(in));
        b.trigger(new NotificationContent.Trigger(
                in.readUnsignedByte(),
                in.readLong(),
                in.readUnsignedByte(),
                in.readUnsignedByte(),
                in.readUnsignedByte(),
                in.readBoolean(),
                in.readBoolean()));
        final int actionCount = boundedCount(in, NvNotificationsPolicy.MAX_NOTIFICATION_ACTIONS);
        final List<NotificationContent.Action> actions = new ArrayList<>(actionCount);
        for (int i = 0; i < actionCount; i++) {
            actions.add(new NotificationContent.Action(
                    in.readUTF(),
                    in.readUTF(),
                    in.readUnsignedByte(),
                    in.readBoolean(),
                    in.readBoolean(),
                    readOpt(in),
                    readOpt(in)));
        }
        final int attachmentCount = boundedCount(in, NvNotificationsPolicy.MAX_NOTIFICATION_ATTACHMENTS);
        final List<NotificationContent.Attachment> attachments = new ArrayList<>(attachmentCount);
        for (int i = 0; i < attachmentCount; i++) {
            attachments.add(new NotificationContent.Attachment(in.readUTF(), in.readUnsignedByte(), readOpt(in)));
        }
        final int dataCount = boundedCount(in, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES);
        final List<NotificationContent.DataEntry> data = new ArrayList<>(dataCount);
        for (int i = 0; i < dataCount; i++) {
            data.add(new NotificationContent.DataEntry(in.readUTF(), in.readUTF()));
        }
        return b.actions(actions).attachments(attachments).data(data).remote(in.readBoolean()).build();
    }

    private static int boundedCount(DataInputStream in, int max) throws IOException {
        final int n = in.readUnsignedByte();
        if (n > max) throw new IOException("count " + n + " exceeds " + max);
        return n;
    }

    private static void writeOpt(DataOutputStream out, String s) throws IOException {
        out.writeBoolean(s != null);
        if (s != null) out.writeUTF(s);
    }

    private static String readOpt(DataInputStream in) throws IOException {
        return in.readBoolean() ? in.readUTF() : null;
    }
}
