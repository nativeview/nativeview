package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Arrays;
import java.util.Objects;

/**
 * Shared pure-JVM OpenType settings: variable-font axes ({@code nv.res.font_variations}) and
 * features ({@code nv.res.font_features}), bit-identical to
 * {@code nativeview_tables::font_settings::{FontSettings, FontFeatures}}.
 *
 * <p>Wire layout of both (little-endian {@code u32} words): {@code [count, (tag_be_u32, value_bits)*]}.
 * Canonical tags are 4 printable ASCII bytes ({@code 0x20..=0x7E}) in strictly ascending unsigned
 * order, with at most {@link #MAX_SETTINGS} settings and finite non-negative-zero {@code float}
 * values; feature values are integers in {@code 0..=65535}.
 */
public final class FontSettings {
    public static final Key64 VARIATIONS_KIND = NvTables.Typography.FONT_VARIATIONS_RESOURCE_KIND;
    public static final Key64 FEATURES_KIND = NvTables.Typography.FONT_FEATURES_RESOURCE_KIND;
    public static final int MAX_SETTINGS = 32;
    public static final float MAX_FEATURE_VALUE = 65535f;
    public static final FontSettings EMPTY = new FontSettings(new int[0], new float[0]);

    public static final int TAG_WGHT = tag("wght");
    public static final int TAG_WDTH = tag("wdth");
    public static final int TAG_SLNT = tag("slnt");
    public static final int TAG_ITAL = tag("ital");
    public static final int TAG_OPSZ = tag("opsz");
    public static final int TAG_GRAD = tag("GRAD");

    private static final int NEG_ZERO_BITS = 0x80000000;

    private final int[] tags;
    private final float[] values;

    private FontSettings(int[] tags, float[] values) {
        this.tags = tags;
        this.values = values;
    }

    /** True when all four bytes of big-endian FourCC {@code tagBe} are printable ASCII ({@code 0x20..=0x7E}). */
    public static boolean isValidTag(int tagBe) {
        final int b0 = (tagBe >>> 24) & 0xFF;
        final int b1 = (tagBe >>> 16) & 0xFF;
        final int b2 = (tagBe >>> 8) & 0xFF;
        final int b3 = tagBe & 0xFF;
        return b0 >= 0x20 && b0 <= 0x7E
                && b1 >= 0x20 && b1 <= 0x7E
                && b2 >= 0x20 && b2 <= 0x7E
                && b3 >= 0x20 && b3 <= 0x7E;
    }

    /** Parses a 4-character printable ASCII axis tag into a big-endian FourCC, or {@code 0} if invalid. */
    public static int parseTag(String ascii4) {
        if (ascii4 == null || ascii4.length() != 4) return 0;
        final char c0 = ascii4.charAt(0);
        final char c1 = ascii4.charAt(1);
        final char c2 = ascii4.charAt(2);
        final char c3 = ascii4.charAt(3);
        if (c0 < 0x20 || c0 > 0x7E || c1 < 0x20 || c1 > 0x7E
                || c2 < 0x20 || c2 > 0x7E || c3 < 0x20 || c3 > 0x7E) {
            return 0;
        }
        return ((c0 & 0xFF) << 24) | ((c1 & 0xFF) << 16) | ((c2 & 0xFF) << 8) | (c3 & 0xFF);
    }

    /** Parses a 4-character printable ASCII axis tag into a big-endian FourCC; throws on invalid input. */
    public static int tag(String ascii4) {
        final int t = parseTag(ascii4);
        if (t == 0) throw new IllegalArgumentException("invalid OpenType axis tag: " + ascii4);
        return t;
    }

    /** Formats a big-endian FourCC tag as a 4-character ASCII {@link String}. */
    public static String tagToString(int tagBe) {
        return new String(new char[] {
            (char) ((tagBe >>> 24) & 0xFF),
            (char) ((tagBe >>> 16) & 0xFF),
            (char) ((tagBe >>> 8) & 0xFF),
            (char) (tagBe & 0xFF),
        });
    }

    /**
     * Constructs canonical {@link FontSettings} matching {@code FontSettings::from_axes}:
     * skips invalid tags and non-finite values, canonicalizes {@code -0.0} to {@code +0.0},
     * deduplicates with last-wins semantics, caps at {@link #MAX_SETTINGS}, and sorts strictly
     * ascending by unsigned big-endian tag.
     */
    public static FontSettings of(int[] rawTags, float[] rawValues) {
        if (rawTags == null || rawValues == null || rawTags.length != rawValues.length) {
            throw new IllegalArgumentException("tags and values must be non-null with equal length");
        }
        if (rawTags.length == 0) return EMPTY;
        final int[] bufTags = new int[Math.min(rawTags.length, MAX_SETTINGS)];
        final float[] bufVals = new float[bufTags.length];
        int len = 0;
        for (int i = 0; i < rawTags.length; i++) {
            final int t = rawTags[i];
            final float rawV = rawValues[i];
            if (!isValidTag(t) || !Float.isFinite(rawV)) continue;
            final float v = rawV == 0f ? 0f : rawV;
            int found = -1;
            for (int k = 0; k < len; k++) {
                if (bufTags[k] == t) { found = k; break; }
            }
            if (found >= 0) {
                bufVals[found] = v;
            } else if (len < MAX_SETTINGS) {
                bufTags[len] = t;
                bufVals[len] = v;
                len++;
            }
        }
        if (len == 0) return EMPTY;
        // Insertion sort by unsigned tag (len <= 32, zero allocations).
        for (int i = 1; i < len; i++) {
            final int kt = bufTags[i];
            final float kv = bufVals[i];
            int j = i - 1;
            while (j >= 0 && Integer.compareUnsigned(bufTags[j], kt) > 0) {
                bufTags[j + 1] = bufTags[j];
                bufVals[j + 1] = bufVals[j];
                j--;
            }
            bufTags[j + 1] = kt;
            bufVals[j + 1] = kv;
        }
        return new FontSettings(
                len == bufTags.length ? bufTags : Arrays.copyOf(bufTags, len),
                len == bufVals.length ? bufVals : Arrays.copyOf(bufVals, len));
    }

    /** Parses a CSS/Android {@code font-variation-settings} string (e.g. {@code "wght" 700, 'opsz' 24}) into canonical {@link FontSettings}. */
    public static FontSettings parseSettings(String settings) {
        if (settings == null || settings.isEmpty() || "normal".equalsIgnoreCase(settings.trim())) return EMPTY;
        final int[] rawTags = new int[MAX_SETTINGS];
        final float[] rawVals = new float[MAX_SETTINGS];
        int count = 0;
        final int len = settings.length();
        int i = 0;
        while (i < len && count < MAX_SETTINGS) {
            while (i < len && (settings.charAt(i) == ' ' || settings.charAt(i) == '\t' || settings.charAt(i) == ',')) i++;
            if (i >= len) break;
            final char q = settings.charAt(i);
            if (q != '"' && q != '\'') break;
            i++;
            final StringBuilder tagBuf = new StringBuilder(4);
            while (i < len && settings.charAt(i) != q) {
                if (settings.charAt(i) == '\\' && i + 1 < len) i++;
                tagBuf.append(settings.charAt(i++));
            }
            if (i >= len || settings.charAt(i) != q) break;
            i++;
            while (i < len && (settings.charAt(i) == ' ' || settings.charAt(i) == '\t')) i++;
            final int numStart = i;
            while (i < len && settings.charAt(i) != ',' && settings.charAt(i) != ' ' && settings.charAt(i) != '\t') i++;
            final int t = parseTag(tagBuf.toString());
            if (t != 0 && i > numStart) {
                try {
                    final float v = Float.parseFloat(settings.substring(numStart, i));
                    if (Float.isFinite(v)) {
                        rawTags[count] = t;
                        rawVals[count] = v;
                        count++;
                    }
                } catch (NumberFormatException ignored) {
                }
            }
        }
        return count == 0 ? EMPTY : of(Arrays.copyOf(rawTags, count), Arrays.copyOf(rawVals, count));
    }

    /** Strictly decodes canonical {@code nv.res.font_variations} bytes, or {@code null} if malformed. */
    public static FontSettings decode(ByteBuffer raw) {
        return decode(raw, false);
    }

    /**
     * Strictly decodes canonical font settings bytes ({@code features}: {@code nv.res.font_features},
     * whose values must also be integers in {@code 0..=65535}), or {@code null} if malformed.
     */
    public static FontSettings decode(ByteBuffer raw, boolean features) {
        if (raw == null) return null;
        final ByteBuffer b = raw.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int rem = b.remaining();
        if ((rem & 3) != 0 || rem < 4) return null;
        final int count = b.getInt();
        if (count < 0 || count > MAX_SETTINGS || b.remaining() != count * 8) return null;
        if (count == 0) return EMPTY;
        final int[] outTags = new int[count];
        final float[] outVals = new float[count];
        int prevTag = 0;
        for (int i = 0; i < count; i++) {
            final int t = b.getInt();
            if (!isValidTag(t)) return null;
            if (i > 0 && Integer.compareUnsigned(t, prevTag) <= 0) return null;
            prevTag = t;
            final int bits = b.getInt();
            if (bits == NEG_ZERO_BITS) return null;
            final float v = Float.intBitsToFloat(bits);
            if (!Float.isFinite(v)) return null;
            if (features && (v < 0f || v > MAX_FEATURE_VALUE || v != (float) Math.floor(v))) return null;
            outTags[i] = t;
            outVals[i] = v;
        }
        return new FontSettings(outTags, outVals);
    }

    /** Encodes canonical {@code nv.res.font_variations} little-endian words. */
    public byte[] encode() {
        final ByteBuffer b = ByteBuffer.allocate((1 + tags.length * 2) * 4).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(tags.length);
        for (int i = 0; i < tags.length; i++) {
            final float v = values[i] == 0f ? 0f : values[i];
            b.putInt(tags[i]);
            b.putInt(Float.floatToRawIntBits(v));
        }
        return b.array();
    }

    public int size() { return tags.length; }
    public boolean isEmpty() { return tags.length == 0; }
    public int tagAt(int index) { return tags[index]; }
    public float valueAt(int index) { return values[index]; }
    public String tagStringAt(int index) { return tagToString(tags[index]); }

    /** Looks up {@code tagBe} in O(log n) with zero allocations, or returns {@code defaultValue}. */
    public float valueOf(int tagBe, float defaultValue) {
        int lo = 0, hi = tags.length - 1;
        while (lo <= hi) {
            final int mid = (lo + hi) >>> 1;
            final int cmp = Integer.compareUnsigned(tags[mid], tagBe);
            if (cmp < 0) lo = mid + 1;
            else if (cmp > 0) hi = mid - 1;
            else return values[mid];
        }
        return defaultValue;
    }

    /** Formats as CSS {@code font-variation-settings} ({@code "normal"} when empty), escaping {@code \} and {@code "}. */
    public String toCssString() {
        if (tags.length == 0) return "normal";
        return formatAxes('"');
    }

    /**
     * Formats for Android {@code setFontVariationSettings} / {@code setFontFeatureSettings}
     * ({@code 'wght' 650, 'opsz' 24} / {@code 'tnum' 1}), escaping {@code \} and {@code '};
     * returns {@code null} when empty so Android resets to normal.
     */
    public String toAndroidSettings() {
        if (tags.length == 0) return null;
        return formatAxes('\'');
    }

    /**
     * Formats {@code len} {@code NvFontSetting} entries starting at {@code off} in a little-endian
     * direct buffer as CSS {@code font-variation-settings} / {@code font-feature-settings}
     * ({@code "wght" 700}), matching C++ {@code format_font_settings_css}, or returns {@code null}
     * when empty / no valid finite entries exist.
     */
    public static String formatDirectBufferCss(
            ByteBuffer settingsBuf, int settingsBase, int settingCount, int off, int len) {
        if (settingsBuf == null || len <= 0 || off < 0 || off > settingCount || len > settingCount - off) {
            return null;
        }
        StringBuilder sb = null;
        for (int i = 0; i < len; i++) {
            final int at = settingsBase + (off + i) * NvRuntimeAbi.SIZEOF_FONT_SETTING;
            final int tag = settingsBuf.getInt(at + NvRuntimeAbi.FONT_SETTING_OFFSET_TAG);
            final float val = settingsBuf.getFloat(at + NvRuntimeAbi.FONT_SETTING_OFFSET_VALUE);
            if (!isValidTag(tag) || !Float.isFinite(val)) continue;
            if (sb == null) {
                sb = new StringBuilder(len * 14);
            } else {
                sb.append(", ");
            }
            sb.append('"');
            for (int shift = 24; shift >= 0; shift -= 8) {
                final char ch = (char) ((tag >>> shift) & 0xFF);
                if (ch == '\\' || ch == '"') sb.append('\\');
                sb.append(ch);
            }
            sb.append("\" ");
            appendNumber(sb, val);
        }
        return sb == null ? null : sb.toString();
    }

    private String formatAxes(char quote) {
        final StringBuilder sb = new StringBuilder(tags.length * 14);
        for (int i = 0; i < tags.length; i++) {
            if (i > 0) sb.append(", ");
            sb.append(quote);
            final int t = tags[i];
            for (int shift = 24; shift >= 0; shift -= 8) {
                final char ch = (char) ((t >>> shift) & 0xFF);
                if (ch == '\\' || ch == quote) sb.append('\\');
                sb.append(ch);
            }
            sb.append(quote).append(' ');
            appendNumber(sb, values[i]);
        }
        return sb.toString();
    }

    private static void appendNumber(StringBuilder sb, float raw) {
        final float v = raw == 0f ? 0f : raw;
        final String s = Float.toString(v);
        if (s.endsWith(".0")) sb.append(s, 0, s.length() - 2);
        else sb.append(s);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof FontSettings)) return false;
        final FontSettings other = (FontSettings) o;
        if (tags.length != other.tags.length) return false;
        for (int i = 0; i < tags.length; i++) {
            if (tags[i] != other.tags[i]
                    || Float.floatToRawIntBits(values[i]) != Float.floatToRawIntBits(other.values[i])) {
                return false;
            }
        }
        return true;
    }

    @Override
    public int hashCode() {
        int h = 1;
        for (int i = 0; i < tags.length; i++) {
            h = 31 * h + tags[i];
            h = 31 * h + Float.floatToRawIntBits(values[i]);
        }
        return h;
    }

    @Override
    public String toString() {
        return toCssString();
    }

    /** Resource {@code resId} of {@code nv.res.text} as a String ({@code ""} when unset/invalid). */
    public static String resolveTextRes(FrameHost surface, int resId) {
        if (resId == 0 || surface == null) return "";
        final String decoded = surface.resource(resId, TextRes.KIND, TextRes::decode);
        return decoded != null ? decoded : "";
    }

    /** Resource {@code resId} of the given kind as an Android setting string ({@code null} = normal). */
    public static String resolveAndroidSettings(FrameHost surface, int resId, boolean features) {
        if (resId == 0 || surface == null) return null;
        final FontSettings decoded = surface.resource(
                resId, features ? FEATURES_KIND : VARIATIONS_KIND, raw -> decode(raw, features));
        return decoded != null ? decoded.toAndroidSettings() : null;
    }

    /** The setting resource last applied to one view, re-read only when it changes or republishes. */
    public static final class Applied {
        public int res;
        public String settings;

        /** Updates cached settings when {@code resId} differs or republished; returns {@code true} on change. */
        public boolean update(int resId, boolean features, boolean force, SceneReader s, FrameHost surface) {
            if (resId == 0) {
                if (res == 0 && settings == null) return false;
                res = 0;
                settings = null;
                return true;
            }
            if (surface == null) return false;
            if (!force && res == resId && (s == null || !s.isResourceDirty(resId))) return false;
            final String next = resolveAndroidSettings(surface, resId, features);
            res = resId;
            if (Objects.equals(settings, next)) return false;
            settings = next;
            return true;
        }

        public void reset() {
            res = 0;
            settings = null;
        }
    }
}
