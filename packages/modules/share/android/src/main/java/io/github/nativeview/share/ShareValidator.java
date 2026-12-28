package io.github.nativeview.share;

import io.github.nativeview.host.Utf8;
import io.github.nativeview.share.generated.NvSharePolicy;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Locale;

/**
 * Pure-Java share-payload validator matching {@code nativeview_share::contract} and
 * {@link NvSharePolicy}. Zero AndroidX dependencies.
 */
public final class ShareValidator {
    private ShareValidator() {}

    public static int utf8Length(String s) {
        if (s == null || s.isEmpty()) return 0;
        return s.getBytes(StandardCharsets.UTF_8).length;
    }


    private static boolean isWhitespaceOrSpace(int cp) {
        return Character.isWhitespace(cp) || Character.isSpaceChar(cp);
    }

    private static boolean isUrlHostStart(char c) {
        return c != '/' && c != '?' && c != '#';
    }

    public static boolean hasVisibleContent(String s) {
        if (s == null || s.isEmpty()) return false;
        int i = 0;
        while (i < s.length()) {
            int cp = s.codePointAt(i);
            i += Character.charCount(cp);
            if (cp <= 0x001F || cp == 0x007F || Utf8.isDisallowedControlOrBidi(cp) || isWhitespaceOrSpace(cp)) {
                continue;
            }
            return true;
        }
        return false;
    }

    public static boolean isValidSingleLine(String value, int maxBytes) {
        if (value == null || value.isEmpty()) return true;
        if (utf8Length(value) > maxBytes) return false;
        int i = 0;
        while (i < value.length()) {
            int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if (cp < 0x0020 || cp == 0x007F || Utf8.isDisallowedControlOrBidi(cp)) {
                return false;
            }
        }
        return true;
    }

    public static boolean isValidText(String value, int maxBytes) {
        if (value == null || value.isEmpty()) return true;
        if (utf8Length(value) > maxBytes) return false;
        int i = 0;
        while (i < value.length()) {
            int cp = value.codePointAt(i);
            i += Character.charCount(cp);
            if ((cp < 0x0020 && cp != '\n' && cp != '\r' && cp != '\t')
                    || cp == 0x007F
                    || Utf8.isDisallowedControlOrBidi(cp)) {
                return false;
            }
        }
        return true;
    }

    public static boolean isValidUrl(String url) {
        if (url == null || url.isEmpty() || utf8Length(url) > NvSharePolicy.MAX_SHARE_URL_BYTES) {
            return false;
        }
        int i = 0;
        while (i < url.length()) {
            int cp = url.codePointAt(i);
            i += Character.charCount(cp);
            if (cp <= 0x0020 || cp == 0x007F || Utf8.isDisallowedControlOrBidi(cp) || isWhitespaceOrSpace(cp)) {
                return false;
            }
        }
        String lower = url.toLowerCase(Locale.ROOT);
        if (lower.startsWith("https://")) return url.length() > 8 && isUrlHostStart(url.charAt(8));
        if (lower.startsWith("http://")) return url.length() > 7 && isUrlHostStart(url.charAt(7));
        if (lower.startsWith("mailto:")) return url.length() > 7;
        return false;
    }

    public static boolean isValidFilePath(String path) {
        if (path == null || path.isEmpty() || utf8Length(path) > NvSharePolicy.MAX_SHARE_FILE_PATH_BYTES) {
            return false;
        }
        return isValidSingleLine(path, NvSharePolicy.MAX_SHARE_FILE_PATH_BYTES) && hasVisibleContent(path);
    }

    public static boolean isValidActivityType(String activityType) {
        if (activityType == null || activityType.isEmpty()) return true;
        return isValidSingleLine(activityType, NvSharePolicy.MAX_SHARE_ACTIVITY_TYPE_BYTES);
    }

    /**
     * Validates an Android share payload against {@link NvSharePolicy}.
     */
    public static boolean isValidPayload(
            String title,
            String text,
            String url,
            List<String> filePaths,
            String subject) {
        return isValidPayload(title, text, url, filePaths, subject, false);
    }

    static boolean isValidPayload(String title, String text, String url,
                                  List<String> filePaths, String subject, boolean attachment) {
        if (title != null && !isValidSingleLine(title, NvSharePolicy.MAX_SHARE_TITLE_BYTES)) {
            return false;
        }
        if (subject != null && !isValidSingleLine(subject, NvSharePolicy.MAX_SHARE_SUBJECT_BYTES)) {
            return false;
        }
        boolean hasText = false;
        if (text != null) {
            if (!isValidText(text, NvSharePolicy.MAX_SHARE_TEXT_BYTES)) return false;
            hasText = hasVisibleContent(text);
        }
        boolean hasUrl = false;
        if (url != null) {
            if (!isValidUrl(url)) return false;
            hasUrl = true;
        }
        boolean hasFiles = false;
        if (filePaths != null) {
            if (filePaths.size() > NvSharePolicy.MAX_SHARE_FILE_PATHS - (attachment ? 1 : 0)) return false;
            for (String fp : filePaths) {
                if (!isValidFilePath(fp)) return false;
            }
            hasFiles = !filePaths.isEmpty();
        }
        return hasText || hasUrl || hasFiles || attachment;
    }
}
