package io.github.nativeview.webauth;

import io.github.nativeview.webauth.generated.NvWebAuthPolicy;

import java.nio.charset.StandardCharsets;
import java.util.Locale;

/**
 * Shared URL and callback-scheme validation matching {@code nativeview_web_auth::contract}.
 */
public final class WebAuthValidator {
    private static final String[] DISALLOWED_SCHEMES = {
        "javascript", "data", "file", "about", "vbscript", "blob", "filesystem"
    };

    private WebAuthValidator() {}

    private static boolean hasDisallowedUrlChars(String value) {
        final int len = value.length();
        for (int i = 0; i < len; ) {
            final int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (cp <= 0x20 || (cp >= 0x7F && cp <= 0x9F)
                    || cp == '"' || cp == '<' || cp == '>' || cp == '\\' || cp == '`'
                    || cp == '{' || cp == '}' || cp == '|' || cp == '^'
                    || cp == 0x061C
                    || cp == 0x00A0 || cp == 0x1680
                    || (cp >= 0x2000 && cp <= 0x200F)
                    || (cp >= 0x2028 && cp <= 0x202F)
                    || cp == 0x205F
                    || (cp >= 0x2066 && cp <= 0x2069)
                    || cp == 0x3000) {
                return true;
            }
        }
        return false;
    }

    private static boolean isValidPort(String port) {
        if (port.isEmpty() || port.length() > 5) return false;
        int val = 0;
        for (int i = 0; i < port.length(); i++) {
            final char ch = port.charAt(i);
            if (ch < '0' || ch > '9') return false;
            val = val * 10 + (ch - '0');
        }
        return val <= 65535;
    }

    /** Validates an authorization URL ({@code https://} or loopback {@code http://}). */
    public static boolean isValidAuthUrl(String url) {
        if (url == null || url.isEmpty()) return false;
        final byte[] utf8 = url.getBytes(StandardCharsets.UTF_8);
        if (utf8.length > NvWebAuthPolicy.MAX_WEB_AUTH_URL_BYTES) return false;
        if (hasDisallowedUrlChars(url)) return false;

        final int sep = url.indexOf("://");
        if (sep <= 0) return false;
        final String scheme = url.substring(0, sep).toLowerCase(Locale.ROOT);
        final boolean isHttps = "https".equals(scheme);
        final boolean isHttp = "http".equals(scheme);
        if (!isHttps && !isHttp) return false;

        final String rest = url.substring(sep + 3);
        int authEnd = rest.length();
        for (int i = 0; i < rest.length(); i++) {
            final char c = rest.charAt(i);
            if (c == '/' || c == '?' || c == '#') {
                authEnd = i;
                break;
            }
        }
        if (authEnd == 0) return false;
        final String authority = rest.substring(0, authEnd);
        if (authority.indexOf('@') >= 0) return false;

        final String host;
        if (authority.charAt(0) == '[') {
            final int close = authority.indexOf(']');
            if (close < 0) return false;
            host = authority.substring(0, close + 1);
            if (close + 1 < authority.length()) {
                if (authority.charAt(close + 1) != ':') return false;
                if (!isValidPort(authority.substring(close + 2))) return false;
            }
        } else {
            final int colon = authority.indexOf(':');
            if (colon >= 0) {
                host = authority.substring(0, colon);
                if (!isValidPort(authority.substring(colon + 1))) return false;
            } else {
                host = authority;
            }
        }
        if (host.isEmpty()) return false;

        if (isHttps) {
            boolean allDots = true;
            for (int i = 0; i < host.length(); i++) {
                if (host.charAt(i) != '.') {
                    allDots = false;
                    break;
                }
            }
            return !allDots;
        }
        return "127.0.0.1".equals(host)
                || "[::1]".equals(host)
                || "localhost".equalsIgnoreCase(host);
    }

    /** Validates an RFC 3986 callback URI scheme against the policy cap and denylist. */
    public static boolean isValidCallbackScheme(String scheme) {
        if (scheme == null || scheme.isEmpty()
                || scheme.length() > NvWebAuthPolicy.MAX_WEB_AUTH_CALLBACK_SCHEME_BYTES) {
            return false;
        }
        final char first = scheme.charAt(0);
        if (!((first >= 'A' && first <= 'Z') || (first >= 'a' && first <= 'z'))) {
            return false;
        }
        for (int i = 1; i < scheme.length(); i++) {
            final char c = scheme.charAt(i);
            final boolean ok = (c >= 'A' && c <= 'Z')
                    || (c >= 'a' && c <= 'z')
                    || (c >= '0' && c <= '9')
                    || c == '+' || c == '-' || c == '.';
            if (!ok) return false;
        }
        final String lower = scheme.toLowerCase(Locale.ROOT);
        for (String denied : DISALLOWED_SCHEMES) {
            if (denied.equals(lower)) return false;
        }
        return true;
    }

    /** Validates a returned callback URL against {@code expectedScheme}. */
    public static boolean isValidCallbackUrl(String callbackUrl, String expectedScheme) {
        if (!isValidCallbackScheme(expectedScheme)) return false;
        if (callbackUrl == null || callbackUrl.isEmpty()) return false;
        final byte[] utf8 = callbackUrl.getBytes(StandardCharsets.UTF_8);
        if (utf8.length > NvWebAuthPolicy.MAX_WEB_AUTH_CALLBACK_URL_BYTES) return false;
        if (hasDisallowedUrlChars(callbackUrl)) return false;
        final int colon = callbackUrl.indexOf(':');
        if (colon <= 0) return false;
        return callbackUrl.substring(0, colon).equalsIgnoreCase(expectedScheme);
    }
}
