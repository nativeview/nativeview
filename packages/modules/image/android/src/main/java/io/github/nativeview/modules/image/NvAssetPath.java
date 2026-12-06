package io.github.nativeview.modules.image;

import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;

/**
 * Java mirror of the {@code asset://<rel>} policy of {@code nativeview_resources}
 * ({@code decode_relative_asset_path}, {@code DEFAULT_MAX_ASSET_BYTES}) and of
 * {@code packages/modules/assets/cxx/include/nv/assets/nv_asset_path.h}, so an Android
 * {@code AssetManager} read accepts exactly the paths every other platform accepts. Parity is
 * enforced by replaying {@code packages/modules/assets/tests/fixtures/relative_paths.tsv}.
 */
final class NvAssetPath {
    /** Mirrors {@code nativeview_resources::DEFAULT_MAX_ASSET_BYTES} (32 MiB). */
    static final long MAX_BYTES = 32L * 1024L * 1024L;

    enum Status { OK, INVALID_URI, INVALID_ENCODING, PATH_TRAVERSAL }

    /** A decoded relative path ({@link Status#OK}) or the policy violation. */
    static final class Decoded {
        final Status status;
        final String path;

        private Decoded(Status status, String path) {
            this.status = status;
            this.path = path;
        }
    }

    private static final String SCHEME = "asset://";

    private NvAssetPath() {}

    private static boolean isSpace(char c) {
        return c == ' ' || c == '\t' || c == '\n' || c == 0x0B || c == '\f' || c == '\r';
    }

    /**
     * {@code nativeview_resources::strip_uri_scheme(uri, "asset://")}: the percent-encoded payload
     * after trimming exactly space, \t, \n, \v, \f, \r (never Unicode spaces), scheme
     * case-insensitive; else {@code null}.
     */
    static String stripScheme(String uri) {
        if (uri == null) return null;
        int start = 0;
        int end = uri.length();
        while (start < end && isSpace(uri.charAt(start))) start++;
        while (end > start && isSpace(uri.charAt(end - 1))) end--;
        if (end - start < SCHEME.length() || !uri.regionMatches(true, start, SCHEME, 0, SCHEME.length())) return null;
        return uri.substring(start + SCHEME.length(), end);
    }

    private static int hex(char c) {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    }

    private static Decoded fail(Status status) {
        return new Decoded(status, null);
    }

    private static boolean ieq3(String s, String lower) {
        return s.regionMatches(true, 0, lower, 0, 3);
    }

    /**
     * {@code nativeview_resources::is_windows_device_name}: CON, PRN, AUX, NUL, COM0-9, LPT0-9,
     * COM/LPT ¹²³ (ASCII case-insensitive), judged on the stem before the first {@code .} minus
     * trailing spaces.
     */
    static boolean isWindowsDeviceName(String segment) {
        final int dot = segment.indexOf('.');
        int n = dot < 0 ? segment.length() : dot;
        while (n > 0 && segment.charAt(n - 1) == ' ') n--;
        if (n < 3) return false;
        final String stem = segment.substring(0, n);
        if (n == 3) return ieq3(stem, "con") || ieq3(stem, "prn") || ieq3(stem, "aux") || ieq3(stem, "nul");
        if (n != 4 || !(ieq3(stem, "com") || ieq3(stem, "lpt"))) return false;
        final char t = stem.charAt(3);
        return (t >= '0' && t <= '9') || t == '\u00B9' || t == '\u00B2' || t == '\u00B3';
    }

    /** Percent-decodes then validates {@code rel} exactly like {@code decode_relative_asset_path}. */
    static Decoded decodeRelative(String rel) {
        final byte[] raw = rel.getBytes(StandardCharsets.UTF_8);
        final byte[] out = new byte[raw.length];
        int n = 0;
        for (int i = 0; i < raw.length;) {
            int b;
            if (raw[i] == '%') {
                if (raw.length - i < 3) return fail(Status.INVALID_URI);
                final int h = hex((char) (raw[i + 1] & 0xFF));
                final int l = hex((char) (raw[i + 2] & 0xFF));
                if (h < 0 || l < 0) return fail(Status.INVALID_URI);
                b = (h << 4) | l;
                i += 3;
            } else {
                b = raw[i++] & 0xFF;
            }
            if (b == 0) return fail(Status.PATH_TRAVERSAL);
            out[n++] = (byte) b;
        }
        final String path;
        try {
            path = StandardCharsets.UTF_8.newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                    .decode(ByteBuffer.wrap(out, 0, n))
                    .toString();
        } catch (CharacterCodingException e) {
            return fail(Status.INVALID_ENCODING);
        }
        if (path.isEmpty()) return fail(Status.INVALID_URI);
        if (path.charAt(0) == '/' || path.indexOf('\\') >= 0 || path.indexOf(':') >= 0) return fail(Status.PATH_TRAVERSAL);
        int start = 0;
        while (start <= path.length()) {
            int end = path.indexOf('/', start);
            if (end < 0) end = path.length();
            final String seg = path.substring(start, end);
            if (seg.isEmpty()) return fail(Status.INVALID_URI);
            if (seg.equals(".") || seg.equals("..") || isWindowsDeviceName(seg)) return fail(Status.PATH_TRAVERSAL);
            start = end + 1;
        }
        return new Decoded(Status.OK, path);
    }
}
