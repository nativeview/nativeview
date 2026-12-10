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
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/**
 * Persists scheduled notifications in {@code filesDir/nv_scheduled_notifications.bin} so
 * {@link NotificationBootReceiver} can restore their alarms after a reboot or app update.
 *
 * Compact versioned binary ({@link DataOutputStream}, zero JSON) written atomically through
 * {@link AtomicFile}. Strings are length-prefixed UTF-8 checked against their policy cap before
 * allocation. A corrupt, foreign, truncated, or over-long file reads as empty, duplicate ids keep
 * their first entry, and every decoded entry is re-validated. {@link NotificationScheduler} owns
 * the read-modify-write cycles (and the {@code MAX_NOTIFICATION_PENDING_LIST} cap).
 */
final class NotificationScheduleStore {
    private NotificationScheduleStore() {}

    static final String FILE_NAME = "nv_scheduled_notifications.bin";
    private static final int MAGIC = 0x4E56534E; // "NVSN"
    private static final int VERSION = 2;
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

    /** Atomically replaces the whole store with {@code entries} (an empty list deletes the file). */
    static void save(Context ctx, List<Entry> entries) throws IOException {
        synchronized (LOCK) {
            final AtomicFile f = file(ctx);
            if (entries.isEmpty()) {
                f.delete();
            } else {
                write(f, entries);
            }
        }
    }

    private static List<Entry> read(AtomicFile f) {
        final List<Entry> out = new ArrayList<>();
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(f.openRead()))) {
            if (in.readInt() != MAGIC || in.readInt() != VERSION) return out;
            final int count = in.readInt();
            if (count < 0 || count > NvNotificationsPolicy.MAX_NOTIFICATION_PENDING_LIST) return out;
            final Set<String> ids = new HashSet<>();
            for (int i = 0; i < count; i++) {
                final long nextFire = in.readLong();
                final NotificationContent clean = NotificationValidator.sanitize(readContent(in));
                if (clean != null && clean.isScheduled() && ids.add(clean.id)) out.add(new Entry(clean, nextFire));
            }
            if (in.read() != -1) return new ArrayList<>();
            return out;
        } catch (FileNotFoundException e) {
            return out;
        } catch (IOException | RuntimeException e) {
            return new ArrayList<>();
        }
    }

    private static void write(AtomicFile f, List<Entry> entries) throws IOException {
        final FileOutputStream fos = f.startWrite();
        try {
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
        } catch (IOException | RuntimeException e) {
            f.failWrite(fos);
            throw e instanceof IOException ? (IOException) e : new IOException(e);
        }
    }

    private static void writeContent(DataOutputStream out, NotificationContent c) throws IOException {
        str(out, c.id);
        str(out, c.title);
        str(out, c.body);
        opt(out, c.subtitle);
        opt(out, c.tag);
        opt(out, c.channelId);
        out.writeByte(c.urgency);
        out.writeBoolean(c.silent);
        out.writeBoolean(c.badge != null);
        if (c.badge != null) out.writeInt(c.badge);
        opt(out, c.url);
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
            str(out, a.id);
            str(out, a.label);
            out.writeByte(a.kind);
            out.writeBoolean(a.destructive);
            out.writeBoolean(a.foreground);
            opt(out, a.inputPlaceholder);
            opt(out, a.submitLabel);
        }
        out.writeByte(c.attachments.size());
        for (NotificationContent.Attachment a : c.attachments) {
            str(out, a.uri);
            out.writeByte(a.kind);
            opt(out, a.mimeType);
        }
        out.writeByte(c.data.size());
        for (NotificationContent.DataEntry d : c.data) {
            str(out, d.key);
            str(out, d.value);
        }
        out.writeBoolean(c.isRemote);
    }

    private static NotificationContent readContent(DataInputStream in) throws IOException {
        final NotificationContent.Builder b = NotificationContent.builder(str(in, NvNotificationsPolicy.MAX_NOTIFICATION_ID_BYTES), str(in, NvNotificationsPolicy.MAX_NOTIFICATION_TITLE_BYTES))
                .body(str(in, NvNotificationsPolicy.MAX_NOTIFICATION_BODY_BYTES))
                .subtitle(opt(in, NvNotificationsPolicy.MAX_NOTIFICATION_SUBTITLE_BYTES))
                .tag(opt(in, NvNotificationsPolicy.MAX_NOTIFICATION_TAG_BYTES))
                .channelId(opt(in, NvNotificationsPolicy.MAX_NOTIFICATION_CHANNEL_ID_BYTES))
                .urgency(in.readUnsignedByte())
                .silent(in.readBoolean());
        if (in.readBoolean()) b.badge(in.readInt());
        b.url(opt(in, NvNotificationsPolicy.MAX_NOTIFICATION_URL_BYTES));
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
                    str(in, NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_ID_BYTES),
                    str(in, LABEL),
                    in.readUnsignedByte(),
                    in.readBoolean(),
                    in.readBoolean(),
                    opt(in, LABEL),
                    opt(in, LABEL)));
        }
        final int attachmentCount = boundedCount(in, NvNotificationsPolicy.MAX_NOTIFICATION_ATTACHMENTS);
        final List<NotificationContent.Attachment> attachments = new ArrayList<>(attachmentCount);
        for (int i = 0; i < attachmentCount; i++) {
            attachments.add(new NotificationContent.Attachment(
                    str(in, NvNotificationsPolicy.MAX_NOTIFICATION_ATTACHMENT_URI_BYTES),
                    in.readUnsignedByte(),
                    opt(in, NvNotificationsPolicy.MAX_NOTIFICATION_MIME_TYPE_BYTES)));
        }
        final int dataCount = boundedCount(in, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_ENTRIES);
        final List<NotificationContent.DataEntry> data = new ArrayList<>(dataCount);
        for (int i = 0; i < dataCount; i++) {
            data.add(new NotificationContent.DataEntry(
                    str(in, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_KEY_BYTES), str(in, NvNotificationsPolicy.MAX_NOTIFICATION_DATA_VALUE_BYTES)));
        }
        return b.actions(actions).attachments(attachments).data(data).remote(in.readBoolean()).build();
    }

    private static int boundedCount(DataInputStream in, int max) throws IOException {
        final int n = in.readUnsignedByte();
        if (n > max) throw new IOException("count " + n + " exceeds " + max);
        return n;
    }

    private static final int LABEL = NvNotificationsPolicy.MAX_NOTIFICATION_ACTION_LABEL_BYTES;

    /** UTF-8 with a 16-bit length prefix (every policy cap is far below 64 KiB). */
    private static void str(DataOutputStream out, String s) throws IOException {
        final byte[] bytes = s.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > 0xFFFF) throw new IOException("field too long");
        out.writeShort(bytes.length);
        out.write(bytes);
    }

    /** Reads a length-prefixed UTF-8 field, rejecting it before allocating when over {@code maxBytes}. */
    private static String str(DataInputStream in, int maxBytes) throws IOException {
        final int len = in.readUnsignedShort();
        if (len > maxBytes) throw new IOException("field of " + len + " bytes exceeds " + maxBytes);
        final byte[] bytes = new byte[len];
        in.readFully(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    private static void opt(DataOutputStream out, String s) throws IOException {
        out.writeBoolean(s != null);
        if (s != null) str(out, s);
    }

    private static String opt(DataInputStream in, int maxBytes) throws IOException {
        return in.readBoolean() ? str(in, maxBytes) : null;
    }
}
