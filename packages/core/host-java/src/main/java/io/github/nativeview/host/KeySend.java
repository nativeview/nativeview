package io.github.nativeview.host;

/**
 * A reusable writer of one plain key event, so a host forwarding keys allocates no capturing
 * lambda per key: {@link #send} stores the fields and passes itself to {@link EventSink#send}.
 */
public final class KeySend implements FrameHost.EventWriter {
    private int kind;
    private int nodeId;
    private long timestampUs;
    private String key = "";
    private String code = "";
    private int flags;
    private int keyCode;

    /** Sends one {@code kind} ({@code INTERACTION_EVENT_KEY_DOWN / _UP}) key event; a {@code STATUS_*} code. */
    public int send(EventSink host, int kind, int nodeId, long timestampUs, String key, String code, int flags, int keyCode) {
        return sendEx(host, kind, nodeId, timestampUs, key, code, flags, keyCode, null);
    }

    /** Sends one key event through {@link EventSink#sendEx} (or {@link EventSink#send} when {@code outDisposition == null}). */
    public int sendEx(EventSink host, int kind, int nodeId, long timestampUs, String key, String code, int flags, int keyCode, int[] outDisposition) {
        this.kind = kind;
        this.nodeId = nodeId;
        this.timestampUs = timestampUs;
        this.key = key;
        this.code = code;
        this.flags = flags;
        this.keyCode = keyCode;
        return outDisposition == null ? host.send(this) : host.sendEx(this, outDisposition);
    }

    @Override
    public void write(EventRingWriter ring) {
        ring.key(kind, nodeId, timestampUs, key, code, flags, keyCode);
    }
}
