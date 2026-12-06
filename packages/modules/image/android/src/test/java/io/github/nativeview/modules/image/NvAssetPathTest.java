package io.github.nativeview.modules.image;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.Paths;
import java.util.List;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import org.junit.Test;

/** Replays the shared {@code asset://} policy vectors of {@code nativeview-assets}. */
public class NvAssetPathTest {
    private static Path fixture(String name) {
        // Gradle runs unit tests from the module directory (`packages/modules/image/android`).
        return Paths.get("..", "..", "assets", "tests", "fixtures", name);
    }

    private static Path fixture() {
        return fixture("relative_paths.tsv");
    }

    private static final Pattern ESCAPE = Pattern.compile("\\\\u\\{([0-9A-Fa-f]+)\\}");

    /** Expands the fixture's {@code \\u{HEX}} code-point escapes. */
    private static String unescape(String s) {
        final Matcher m = ESCAPE.matcher(s);
        final StringBuilder out = new StringBuilder();
        while (m.find()) {
            m.appendReplacement(out, Matcher.quoteReplacement(new String(Character.toChars(Integer.parseInt(m.group(1), 16)))));
        }
        m.appendTail(out);
        return out.toString();
    }

    @Test
    public void sharedSchemeVectors() throws IOException {
        int checked = 0;
        for (String line : Files.readAllLines(fixture("asset_uris.tsv"), StandardCharsets.UTF_8)) {
            if (line.startsWith("#")) continue;
            final int tab = line.indexOf('\t');
            final String uri = unescape(line.substring(0, tab));
            final String expected = unescape(line.substring(tab + 1));
            final String payload = NvAssetPath.stripScheme(uri);
            assertEquals("uri " + uri, expected, payload == null ? "none" : payload);
            checked++;
        }
        assertTrue(checked >= 18);
    }

    @Test
    public void sharedPolicyVectors() throws IOException {
        final List<String> lines = Files.readAllLines(fixture(), StandardCharsets.UTF_8);
        int checked = 0;
        for (String line : lines) {
            if (line.isEmpty() || line.startsWith("#")) continue;
            final int tab = line.indexOf('\t');
            final String rel = line.substring(0, tab);
            final String expected = line.substring(tab + 1);
            final NvAssetPath.Decoded d = NvAssetPath.decodeRelative(rel);
            final String actual;
            switch (d.status) {
                case OK: actual = "ok:" + d.path; break;
                case INVALID_URI: actual = "invalid_uri"; break;
                case INVALID_ENCODING: actual = "invalid_encoding"; break;
                default: actual = "traversal"; break;
            }
            assertEquals("rel " + rel, expected, actual);
            checked++;
        }
        assertTrue(checked >= 30);
    }

    @Test
    public void schemeIsTrimmedCaseInsensitiveAndExclusive() {
        assertEquals("a/b.png", NvAssetPath.stripScheme("  AsSeT://a/b.png\t"));
        assertEquals("", NvAssetPath.stripScheme("asset://"));
        assertNull(NvAssetPath.stripScheme("assets://a"));
        assertNull(NvAssetPath.stripScheme("asset:/a"));
        assertNull(NvAssetPath.stripScheme("file:///a"));
        assertNull(NvAssetPath.stripScheme(null));
        assertEquals(32L * 1024L * 1024L, NvAssetPath.MAX_BYTES);
        assertTrue(NvAssetPath.isWindowsDeviceName("lpt\u00B3.x") && !NvAssetPath.isWindowsDeviceName("COM10"));
    }
}
