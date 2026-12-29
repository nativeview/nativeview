package io.github.nativeview.host;

/** Exception raised by generated Kotlin/Java Direct-First FFI clients, transports, and wire codecs. */
public class DirectException extends RuntimeException {
    private static final long serialVersionUID = 1L;
    private final int statusCode;

    public DirectException(int statusCode, String message) {
        super(message);
        this.statusCode = statusCode;
    }

    public int statusCode() {
        return statusCode;
    }

    /** Canonical {@link WireCodec.ModStatus} for {@link #statusCode()}. */
    public WireCodec.ModStatus status() {
        return WireCodec.ModStatus.fromCode(statusCode);
    }
}
