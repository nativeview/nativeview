package io.github.nativeview.linking;

import io.github.nativeview.host.WireCodec;
import io.github.nativeview.linking.generated.NvDeepLinkPolicy;

import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;

/**
 * Single-source URL validation matching {@code nativeview_linking::contract} and generated
 * {@link NvDeepLinkPolicy} caps.
 */
public final class UrlValidator {
    private static final Set<String> DENIED_SCHEMES = Collections.unmodifiableSet(new HashSet<>(Arrays.asList(
            "file",
            "javascript",
            "vbscript",
            "data",
            "cmd",
            "shell",
            "ms-msdt",
            "search-ms",
            "ms-cxh",
            "mhtml",
            "jscript",
            "wsh",
            "powershell"
    )));

    private UrlValidator() {}

    /** Maximum number of queued deep links per single-source {@link NvDeepLinkPolicy}. */
    public static int maxPendingUrls() {
        return NvDeepLinkPolicy.MAX_PENDING_URLS;
    }

    /** Maximum UTF-8 URL length in bytes per single-source {@link NvDeepLinkPolicy}. */
    public static int maxUrlBytes() {
        return NvDeepLinkPolicy.MAX_URL_BYTES;
    }

    private static boolean isTrimByte(int b) {
        return b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0C || b == 0x0D;
    }

    private static boolean isAsciiAlpha(int b) {
        return (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z');
    }

    private static boolean hasLoneSurrogate(String s) {
        for (int i = 0; i < s.length(); i++) {
            final char c = s.charAt(i);
            if (Character.isHighSurrogate(c)) {
                if (i + 1 >= s.length() || !Character.isLowSurrogate(s.charAt(i + 1))) {
                    return true;
                }
                i++;
            } else if (Character.isLowSurrogate(c)) {
                return true;
            }
        }
        return false;
    }

    /**
     * Validates a deep link per {@code nativeview_linking::contract} (ASCII trim,
     * {@code 1..=MAX_URL_BYTES} UTF-8 bytes, no byte {@code <= 0x20} or {@code 0x7F},
     * RFC 3986 scheme, non-empty target after {@code :}), returning the trimmed URL or {@code null}.
     */
    public static String validateContractUrl(String raw) {
        if (raw == null || hasLoneSurrogate(raw)) return null;
        final byte[] bytes = raw.getBytes(StandardCharsets.UTF_8);
        int start = 0;
        int end = bytes.length;
        while (start < end && isTrimByte(bytes[start] & 0xFF)) start++;
        while (end > start && isTrimByte(bytes[end - 1] & 0xFF)) end--;
        if (start == end || (end - start) > NvDeepLinkPolicy.MAX_URL_BYTES) return null;
        int colon = -1;
        for (int i = start; i < end; i++) {
            final int b = bytes[i] & 0xFF;
            if (b <= 0x20 || b == 0x7F) return null;
            if (colon < 0 && b == ':') colon = i;
        }
        if (colon <= start || colon + 1 >= end || !isAsciiAlpha(bytes[start] & 0xFF)) return null;
        for (int i = start + 1; i < colon; i++) {
            final int b = bytes[i] & 0xFF;
            if (!(isAsciiAlpha(b) || (b >= '0' && b <= '9') || b == '+' || b == '-' || b == '.')) {
                return null;
            }
        }
        return new String(bytes, start, end - start, StandardCharsets.UTF_8);
    }

    /**
     * Validates an outgoing URL per the linking contract, plus parseable URI / {@code http(s)}
     * authority host and optional dangerous-scheme / backslash rejection.
     *
     * @throws WireCodec.DirectException with {@link WireCodec.ModStatus#INVALID_ARG} on failure.
     */
    public static String validateOutgoingUrl(String raw, boolean denyDangerousSchemes) {
        final String url = validateContractUrl(raw);
        if (url == null) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "URL violates the linking contract");
        }
        final int colon = url.indexOf(':');
        final String schemeLower = url.substring(0, colon).toLowerCase(Locale.ROOT);
        final URI parsed;
        try {
            parsed = URI.create(url);
        } catch (IllegalArgumentException e) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, "unparseable URL: " + e.getMessage());
        }
        if ("http".equals(schemeLower) || "https".equals(schemeLower)) {
            final String authority = parsed.getRawAuthority();
            if (!url.regionMatches(true, 0, schemeLower + "://", 0, schemeLower.length() + 3)
                    || authority == null
                    || authority.isEmpty()) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL requires an authority host");
            }
        }
        if (denyDangerousSchemes) {
            if (schemeLower.length() < 2 || DENIED_SCHEMES.contains(schemeLower)) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code, "disallowed URL scheme: " + schemeLower);
            }
            if (hasBackslashBeforeQueryOrFragment(url, colon)) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code, "URL path/authority must not contain backslashes");
            }
        }
        return url;
    }

    /** Returns {@code true} if {@code url} has a {@code '\\'} between {@code ':'} and {@code '?'} / {@code '#'}. */
    public static boolean hasBackslashBeforeQueryOrFragment(String url, int colon) {
        final String rest = url.substring(colon + 1);
        final int q = rest.indexOf('?');
        final int f = rest.indexOf('#');
        final int cut;
        if (q < 0) {
            cut = f;
        } else if (f < 0) {
            cut = q;
        } else {
            cut = Math.min(q, f);
        }
        final String before = cut < 0 ? rest : rest.substring(0, cut);
        return before.indexOf('\\') >= 0;
    }
}
