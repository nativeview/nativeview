package io.github.nativeview.host;

/**
 * A reusable writer of one plain key event, so a host forwarding keys allocates no capturing
 * lambda per key: {@link #send} stores the fields and passes itself to {@link EventSink#send}.
 */
public final class KeySend implements FrameHost.EventWriter {
    private boolean isPaste;
    private int kind;
    private int nodeId;
    private long timestampUs;
    private String key = "";
    private String code = "";
    private String pasteText;
    private String pasteHtml;
    private int flags;
    private int keyCode;

    /** Sends one {@code kind} ({@code INTERACTION_EVENT_KEY_DOWN / _UP}) key event; a {@code STATUS_*} code. */
    public int send(EventSink host, int kind, int nodeId, long timestampUs, String key, String code, int flags, int keyCode) {
        return sendEx(host, kind, nodeId, timestampUs, key, code, flags, keyCode, null);
    }

    /** Sends one key event through {@link EventSink#sendEx} (or {@link EventSink#send} when {@code outDisposition == null}). */
    public int sendEx(EventSink host, int kind, int nodeId, long timestampUs, String key, String code, int flags, int keyCode, int[] outDisposition) {
        this.isPaste = false;
        this.kind = kind;
        this.nodeId = nodeId;
        this.timestampUs = timestampUs;
        this.key = key;
        this.code = code;
        this.flags = flags;
        this.keyCode = keyCode;
        return outDisposition == null ? host.send(this) : host.sendEx(this, outDisposition);
    }

    /** Sends one clipboard paste event through {@link EventSink#sendEx} without per-paste allocation. */
    public int sendPasteEx(EventSink host, int nodeId, long timestampUs, String text, String html, int flags, int[] outDisposition) {
        this.isPaste = true;
        this.nodeId = nodeId;
        this.timestampUs = timestampUs;
        this.pasteText = text;
        this.pasteHtml = html;
        this.flags = flags;
        return outDisposition == null ? host.send(this) : host.sendEx(this, outDisposition);
    }

    @Override
    public void write(EventRingWriter ring) {
        if (isPaste) {
            ring.paste(nodeId, timestampUs, pasteText, pasteHtml, flags);
        } else {
            ring.key(kind, nodeId, timestampUs, key, code, flags, keyCode);
        }
    }
}
