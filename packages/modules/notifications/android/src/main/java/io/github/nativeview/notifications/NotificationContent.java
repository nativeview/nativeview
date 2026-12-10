package io.github.nativeview.notifications;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Immutable Java mirror of {@code NotificationRequest} shared by {@link NativeNotificationsHost},
 * the scheduled-notification store, {@code AndroidNotificationsHost}, and the Flutter plugin.
 *
 * Build one with {@link #builder(String, String)}; {@link NotificationValidator#sanitize} returns
 * the validated, control-character-free copy that is posted or persisted.
 */
public final class NotificationContent {
    /** {@code NotificationActionKind.Button} raw value. */
    public static final int ACTION_KIND_BUTTON = 0;
    /** {@code NotificationActionKind.TextInput} raw value. */
    public static final int ACTION_KIND_TEXT_INPUT = 1;

    /** {@code NotificationAttachmentKind.Image} raw value. */
    public static final int ATTACHMENT_IMAGE = 0;
    /** {@code NotificationAttachmentKind.Audio} raw value. */
    public static final int ATTACHMENT_AUDIO = 1;
    /** {@code NotificationAttachmentKind.Video} raw value. */
    public static final int ATTACHMENT_VIDEO = 2;

    /** {@code NotificationTriggerKind} raw values. */
    public static final int TRIGGER_IMMEDIATE = 0;
    public static final int TRIGGER_DELAY_SECONDS = 1;
    public static final int TRIGGER_UNIX_TIMESTAMP_MS = 2;
    public static final int TRIGGER_CALENDAR_DAILY = 3;
    public static final int TRIGGER_CALENDAR_WEEKLY = 4;

    /** One interactive notification action mirroring {@code NotificationAction}. */
    public static final class Action {
        public final String id;
        public final String label;
        public final int kind;
        public final boolean destructive;
        public final boolean foreground;
        public final String inputPlaceholder;
        public final String submitLabel;

        public Action(
                String id,
                String label,
                int kind,
                boolean destructive,
                boolean foreground,
                String inputPlaceholder,
                String submitLabel) {
            this.id = id;
            this.label = label;
            this.kind = kind;
            this.destructive = destructive;
            this.foreground = foreground;
            this.inputPlaceholder = inputPlaceholder;
            this.submitLabel = submitLabel;
        }

        /** Plain background tap button. */
        public static Action button(String id, String label) {
            return new Action(id, label, ACTION_KIND_BUTTON, false, false, null, null);
        }

        /** Inline text-reply action rendered with {@code android.app.RemoteInput}. */
        public static Action textInput(String id, String label, String placeholder) {
            return new Action(id, label, ACTION_KIND_TEXT_INPUT, false, false, placeholder, null);
        }

        public boolean isTextInput() {
            return kind == ACTION_KIND_TEXT_INPUT;
        }
    }

    /** Media attachment mirroring {@code NotificationAttachment}. */
    public static final class Attachment {
        public final String uri;
        public final int kind;
        public final String mimeType;

        public Attachment(String uri, int kind, String mimeType) {
            this.uri = uri;
            this.kind = kind;
            this.mimeType = mimeType;
        }
    }

    /** Delivery schedule mirroring {@code NotificationTrigger}. */
    public static final class Trigger {
        public final int kind;
        public final long valueI64;
        public final int hour;
        public final int minute;
        public final int weekday;
        public final boolean repeats;
        public final boolean exact;

        public Trigger(int kind, long valueI64, int hour, int minute, int weekday, boolean repeats, boolean exact) {
            this.kind = kind;
            this.valueI64 = valueI64;
            this.hour = hour;
            this.minute = minute;
            this.weekday = weekday;
            this.repeats = repeats;
            this.exact = exact;
        }

        /** {@code true} unless the trigger delivers immediately. */
        public boolean isScheduled() {
            return kind != TRIGGER_IMMEDIATE;
        }
    }

    /** Key/value metadata entry mirroring {@code NotificationDataEntry}. */
    public static final class DataEntry {
        public final String key;
        public final String value;

        public DataEntry(String key, String value) {
            this.key = key;
            this.value = value;
        }

        @Override
        public boolean equals(Object o) {
            if (!(o instanceof DataEntry)) return false;
            final DataEntry other = (DataEntry) o;
            return Objects.equals(key, other.key) && Objects.equals(value, other.value);
        }

        @Override
        public int hashCode() {
            return Objects.hash(key, value);
        }
    }

    public final String id;
    public final String title;
    public final String body;
    public final String subtitle;
    public final String tag;
    public final String channelId;
    public final int urgency;
    public final boolean silent;
    /** Badge number shown with this notification ({@code null} keeps the tracked app badge). */
    public final Integer badge;
    public final String url;
    /** Delivery trigger ({@code null} delivers immediately). */
    public final Trigger trigger;
    public final List<Action> actions;
    public final List<Attachment> attachments;
    public final List<DataEntry> data;
    /** {@code true} when this notification displays a remote push payload. */
    public final boolean isRemote;

    private NotificationContent(Builder b) {
        this.id = b.id;
        this.title = b.title;
        this.body = b.body != null ? b.body : "";
        this.subtitle = b.subtitle;
        this.tag = b.tag;
        this.channelId = b.channelId;
        this.urgency = b.urgency;
        this.silent = b.silent;
        this.badge = b.badge;
        this.url = b.url;
        this.trigger = b.trigger;
        this.actions = freeze(b.actions);
        this.attachments = freeze(b.attachments);
        this.data = freeze(b.data);
        this.isRemote = b.isRemote;
    }

    private static <T> List<T> freeze(List<T> list) {
        if (list == null || list.isEmpty()) return Collections.emptyList();
        return Collections.unmodifiableList(new ArrayList<>(list));
    }

    /** {@code true} when {@link #trigger} defers delivery through {@code AlarmManager}. */
    public boolean isScheduled() {
        return trigger != null && trigger.isScheduled();
    }

    /** Returns the value of the metadata entry {@code key}, or {@code null}. */
    public String dataValue(String key) {
        for (DataEntry e : data) {
            if (e.key.equals(key)) return e.value;
        }
        return null;
    }

    public static Builder builder(String id, String title) {
        return new Builder(id, title);
    }

    /** Copies every field into a new builder. */
    public Builder toBuilder() {
        return new Builder(id, title)
                .body(body)
                .subtitle(subtitle)
                .tag(tag)
                .channelId(channelId)
                .urgency(urgency)
                .silent(silent)
                .badge(badge)
                .url(url)
                .trigger(trigger)
                .actions(actions)
                .attachments(attachments)
                .data(data)
                .remote(isRemote);
    }

    /** Fluent builder for {@link NotificationContent}. */
    public static final class Builder {
        private String id;
        private String title;
        private String body = "";
        private String subtitle;
        private String tag;
        private String channelId;
        private int urgency = NativeNotificationsHost.URGENCY_NORMAL;
        private boolean silent;
        private Integer badge;
        private String url;
        private Trigger trigger;
        private List<Action> actions;
        private List<Attachment> attachments;
        private List<DataEntry> data;
        private boolean isRemote;

        Builder(String id, String title) {
            this.id = id;
            this.title = title;
        }

        public Builder id(String v) { this.id = v; return this; }
        public Builder title(String v) { this.title = v; return this; }
        public Builder body(String v) { this.body = v; return this; }
        public Builder subtitle(String v) { this.subtitle = v; return this; }
        public Builder tag(String v) { this.tag = v; return this; }
        public Builder channelId(String v) { this.channelId = v; return this; }
        public Builder urgency(int v) { this.urgency = v; return this; }
        public Builder silent(boolean v) { this.silent = v; return this; }
        public Builder badge(Integer v) { this.badge = v; return this; }
        public Builder url(String v) { this.url = v; return this; }
        public Builder trigger(Trigger v) { this.trigger = v; return this; }
        public Builder actions(List<Action> v) { this.actions = v; return this; }
        public Builder attachments(List<Attachment> v) { this.attachments = v; return this; }
        public Builder data(List<DataEntry> v) { this.data = v; return this; }
        public Builder remote(boolean v) { this.isRemote = v; return this; }

        public NotificationContent build() {
            return new NotificationContent(this);
        }
    }
}
