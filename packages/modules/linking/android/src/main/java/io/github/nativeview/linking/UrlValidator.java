package io.github.nativeview.linking;

import io.github.nativeview.host.WireCodec;
import io.github.nativeview.linking.generated.NvDeepLinkPolicy;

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
            "search",
            "search-ms",
            "ms-cxh",
            "ms-officecmd",
            "ms-appinstaller",
            "ms-word",
            "ms-excel",
            "ms-powerpoint",
            "ms-access",
            "ms-visio",
            "ms-project",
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

    private static boolean isValidPort(String s, int start) {
        final int len = s.length() - start;
        if (len <= 0 || len > 5) return false;
        int value = 0;
        for (int i = start; i < s.length(); i++) {
            final char c = s.charAt(i);
            if (c < '0' || c > '9') return false;
            value = value * 10 + (c - '0');
        }
        return value <= 65535;
    }

    private static boolean isHexDigit(char c) {
        return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F');
    }

    private static boolean isUnreserved(char c) {
        return (c >= 'A' && c <= 'Z')
                || (c >= 'a' && c <= 'z')
                || (c >= '0' && c <= '9')
                || c == '-' || c == '.' || c == '_' || c == '~';
    }

    private static boolean isSubDelim(char c) {
        return c == '!' || c == '$' || c == '&' || c == '\'' || c == '(' || c == ')'
                || c == '*' || c == '+' || c == ',' || c == ';' || c == '=';
    }

    private static boolean isValidIpv4(String s, int start, int end) {
        int i = start;
        for (int octet = 0; octet < 4; octet++) {
            if (octet > 0) {
                if (i >= end || s.charAt(i) != '.') return false;
                i++;
            }
            if (i >= end) return false;
            final char first = s.charAt(i);
            if (first < '0' || first > '9') return false;
            int val = 0;
            int digits = 0;
            while (i < end) {
                final char c = s.charAt(i);
                if (c < '0' || c > '9') break;
                if (digits == 1 && first == '0') return false;
                val = val * 10 + (c - '0');
                digits++;
                if (digits > 3 || val > 255) return false;
                i++;
            }
            if (digits == 0) return false;
        }
        return i == end;
    }

    private static boolean isValidIpv6(String s, int start, int end) {
        if (end - start < 2) return false;
        int i = start;
        int groups = 0;
        boolean seenDoubleColon = false;
        if (s.charAt(i) == ':') {
            if (s.charAt(i + 1) != ':') return false;
            seenDoubleColon = true;
            i += 2;
            if (i == end) return true;
            if (s.charAt(i) == ':') return false;
        }
        while (i < end) {
            if (groups >= 8) return false;
            final int groupStart = i;
            while (i < end && isHexDigit(s.charAt(i))) i++;
            final int hexLen = i - groupStart;
            if (i < end && s.charAt(i) == '.') {
                if (groups == 0 && !seenDoubleColon) return false;
                if (!isValidIpv4(s, groupStart, end)) return false;
                groups += 2;
                i = end;
                break;
            }
            if (hexLen == 0 || hexLen > 4) return false;
            groups++;
            if (i == end) break;
            if (s.charAt(i) != ':') return false;
            i++;
            if (i == end) return false;
            if (s.charAt(i) == ':') {
                if (seenDoubleColon) return false;
                seenDoubleColon = true;
                i++;
                if (i == end) break;
                if (s.charAt(i) == ':') return false;
            }
        }
        return seenDoubleColon ? (groups < 8) : (groups == 8);
    }

    private static boolean isValidIpLiteral(String s, int start, int end) {
        if (start >= end) return false;
        final char first = s.charAt(start);
        if (first == 'v' || first == 'V') {
            int i = start + 1;
            while (i < end && isHexDigit(s.charAt(i))) i++;
            if (i == start + 1 || i >= end || s.charAt(i) != '.') return false;
            i++;
            if (i >= end) return false;
            for (; i < end; i++) {
                final char c = s.charAt(i);
                if (!(isUnreserved(c) || isSubDelim(c) || c == ':')) return false;
            }
            return true;
        }
        int addrEnd = end;
        for (int i = start; i < end; i++) {
            if (s.charAt(i) == '%') {
                if (i + 3 >= end || s.charAt(i + 1) != '2' || s.charAt(i + 2) != '5') return false;
                int z = i + 3;
                while (z < end) {
                    final char c = s.charAt(z);
                    if (c == '%') {
                        if (z + 2 >= end || !isHexDigit(s.charAt(z + 1)) || !isHexDigit(s.charAt(z + 2))) {
                            return false;
                        }
                        z += 3;
                    } else if (isUnreserved(c)) {
                        z++;
                    } else {
                        return false;
                    }
                }
                addrEnd = i;
                break;
            }
        }
        return isValidIpv6(s, start, addrEnd);
    }

    private static void validateHttpAuthority(String url, int colon, String schemeLower) {
        if (colon + 3 >= url.length()
                || url.charAt(colon + 1) != '/'
                || url.charAt(colon + 2) != '/') {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL requires an authority host");
        }
        final int authStart = colon + 3;
        int authEnd = authStart;
        while (authEnd < url.length()) {
            final char c = url.charAt(authEnd);
            if (c == '/' || c == '?' || c == '#' || c == '\\') break;
            authEnd++;
        }
        final String authority = url.substring(authStart, authEnd);
        if (authority.isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL requires an authority host");
        }
        final int at = authority.lastIndexOf('@');
        final String hostPort = at >= 0 ? authority.substring(at + 1) : authority;
        if (hostPort.isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL requires an authority host");
        }
        if (hostPort.charAt(0) == '[') {
            final int closeBracket = hostPort.indexOf(']');
            if (closeBracket <= 1 || !isValidIpLiteral(hostPort, 1, closeBracket)) {
                throw new WireCodec.DirectException(
                        WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL has invalid IP-literal host");
            }
            if (closeBracket + 1 < hostPort.length()) {
                if (hostPort.charAt(closeBracket + 1) != ':' || !isValidPort(hostPort, closeBracket + 2)) {
                    throw new WireCodec.DirectException(
                            WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL has invalid authority port");
                }
            }
            return;
        }
        if (hostPort.indexOf('[') >= 0 || hostPort.indexOf(']') >= 0) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL has invalid host brackets");
        }
        final int portColon = hostPort.indexOf(':');
        final String host = portColon >= 0 ? hostPort.substring(0, portColon) : hostPort;
        if (host.isEmpty()) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL requires an authority host");
        }
        if (portColon >= 0 && !isValidPort(hostPort, portColon + 1)) {
            throw new WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code, schemeLower + " URL has invalid authority port");
        }
    }

    /**
     * Validates an outgoing URL per the linking contract, plus RFC 3986 {@code http(s)}
     * authority host parsing and optional dangerous-scheme / backslash rejection.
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
        if ("http".equals(schemeLower) || "https".equals(schemeLower)) {
            validateHttpAuthority(url, colon, schemeLower);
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

    /**
     * Returns {@code true} when an already contract-validated URL uses a disallowed scheme or
     * contains a backslash before {@code '?'} or {@code '#'}.
     */
    public static boolean isDangerousOutgoingUrl(String validatedUrl) {
        final int colon = validatedUrl.indexOf(':');
        if (colon <= 0) return true;
        final String schemeLower = validatedUrl.substring(0, colon).toLowerCase(Locale.ROOT);
        return schemeLower.length() < 2
                || DENIED_SCHEMES.contains(schemeLower)
                || hasBackslashBeforeQueryOrFragment(validatedUrl, colon);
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
