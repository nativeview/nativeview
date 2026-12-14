package io.github.nativeview.modules.image;

import java.net.URI;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Locale;

/**
 * Zero-copy {@link ByteBuffer} ({@link ByteOrder#LITTLE_ENDIAN}) reader for binary
 * {@code assets.nvmanifest} ({@code NVAM0001}) using Cyan4973 XXH64 (zero FNV-1a).
 *
 * <p>Matches {@code packages/modules/assets/src/manifest.rs} and
 * {@code packages/modules/assets/cxx/include/nv/assets/manifest.h} bit-for-bit.
 */
final class NvAssetManifest {
    static final int HEADER_LEN = 32;
    static final int ENTRY_STRIDE = 64;
    static final int FLAG_BUNDLED = 1 << 0;
    static final int FLAG_REMOTE = 1 << 1;
    private static final int KNOWN_FLAGS = FLAG_BUNDLED | FLAG_REMOTE;
    private static final int MAX_ENTRIES = 1_000_000;
    private static final int MAX_BASE_URL = 4096;
    private static final int MAX_PATH = 4096;

    private static final long PRIME1 = 0x9E3779B185EBCA87L;
    private static final long PRIME2 = 0xC2B2AE3D27D4EB4FL;
    private static final long PRIME3 = 0x165667B19E3779F9L;
    private static final long PRIME4 = 0x85EBCA77C2B2AE63L;
    private static final long PRIME5 = 0x27D4EB2F165667C5L;
    private static final char[] LOWER_HEX = "0123456789abcdef".toCharArray();
    private static final char[] UPPER_HEX = "0123456789ABCDEF".toCharArray();

    static final class Entry {
        final long pathHash;
        final byte[] sha256;
        final long size;
        final int flags;
        final String path;

        Entry(long pathHash, byte[] sha256, long size, int flags, String path) {
            this.pathHash = pathHash;
            this.sha256 = sha256;
            this.size = size;
            this.flags = flags;
            this.path = path;
        }

        boolean isBundled() {
            return (flags & FLAG_BUNDLED) != 0;
        }

        boolean isRemote() {
            return (flags & FLAG_REMOTE) != 0;
        }

        String sha256Hex() {
            final char[] out = new char[64];
            for (int i = 0; i < 32; i++) {
                final int v = sha256[i] & 0xFF;
                out[i * 2] = LOWER_HEX[v >>> 4];
                out[i * 2 + 1] = LOWER_HEX[v & 0x0F];
            }
            return new String(out);
        }
    }

    private final ByteBuffer buf;
    private final String baseUrl;
    private final int entryCount;
    private final int entriesOffset;
    private final int stringPoolOffset;
    private final int stringPoolLen;

    private NvAssetManifest(
            ByteBuffer buf,
            String baseUrl,
            int entryCount,
            int entriesOffset,
            int stringPoolOffset,
            int stringPoolLen) {
        this.buf = buf;
        this.baseUrl = baseUrl;
        this.entryCount = entryCount;
        this.entriesOffset = entriesOffset;
        this.stringPoolOffset = stringPoolOffset;
        this.stringPoolLen = stringPoolLen;
    }

    String baseUrl() {
        return baseUrl;
    }

    int entryCount() {
        return entryCount;
    }

    /** Parses and validates a binary {@code NVAM0001} manifest buffer without copying the table. */
    static NvAssetManifest parse(byte[] raw) {
        if (raw == null || raw.length < HEADER_LEN) return null;
        if (raw[0] != 'N' || raw[1] != 'V' || raw[2] != 'A' || raw[3] != 'M'
                || raw[4] != '0' || raw[5] != '0' || raw[6] != '0' || raw[7] != '1') {
            return null;
        }
        final ByteBuffer bb = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
        final long entryCountU = bb.getInt(8) & 0xFFFFFFFFL;
        final long baseUrlLenU = bb.getInt(12) & 0xFFFFFFFFL;
        final long entriesOffsetU = bb.getInt(16) & 0xFFFFFFFFL;
        final long poolOffsetU = bb.getInt(20) & 0xFFFFFFFFL;
        final long poolLenU = bb.getInt(24) & 0xFFFFFFFFL;
        final int reserved = bb.getInt(28);
        if (reserved != 0 || entryCountU > MAX_ENTRIES || baseUrlLenU > MAX_BASE_URL) {
            return null;
        }
        final long baseEnd = HEADER_LEN + baseUrlLenU;
        final long expectedEntries = (baseEnd + 7L) & ~7L;
        if ((entriesOffsetU & 7L) != 0L || entriesOffsetU != expectedEntries) return null;
        final long expectedPool = expectedEntries + entryCountU * ENTRY_STRIDE;
        if ((poolOffsetU & 7L) != 0L || poolOffsetU != expectedPool) return null;
        final long totalLen = expectedPool + poolLenU;
        if (totalLen != raw.length) return null;
        for (int p = (int) baseEnd; p < (int) expectedEntries; p++) {
            if (raw[p] != 0) return null;
        }
        final String baseUrl = new String(raw, HEADER_LEN, (int) baseUrlLenU, StandardCharsets.UTF_8);
        if (!baseUrl.isEmpty() && baseUrl.endsWith("/")) return null;
        return new NvAssetManifest(
                bb,
                baseUrl,
                (int) entryCountU,
                (int) entriesOffsetU,
                (int) poolOffsetU,
                (int) poolLenU);
    }

    /** O(log N) binary search over the 64-byte-aligned entry table with hash-collision scan. */
    Entry lookup(String relPath) {
        if (relPath == null || relPath.isEmpty() || entryCount == 0) return null;
        final byte[] targetBytes = relPath.getBytes(StandardCharsets.UTF_8);
        if (targetBytes.length > MAX_PATH) return null;
        final long targetHash = xxh64(targetBytes, 0L);

        int lo = 0;
        int hi = entryCount;
        while (lo < hi) {
            final int mid = lo + ((hi - lo) >>> 1);
            final long h = buf.getLong(entriesOffset + mid * ENTRY_STRIDE);
            if (Long.compareUnsigned(h, targetHash) < 0) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        for (int idx = lo; idx < entryCount; idx++) {
            final int off = entriesOffset + idx * ENTRY_STRIDE;
            final long h = buf.getLong(off);
            if (h != targetHash) break;
            final int flags = buf.getInt(off + 48);
            final long pathOffsetU = buf.getInt(off + 52) & 0xFFFFFFFFL;
            final long pathLenU = buf.getInt(off + 56) & 0xFFFFFFFFL;
            final int pad = buf.getInt(off + 60);
            if (pad != 0 || flags == 0 || (flags & ~KNOWN_FLAGS) != 0) return null;
            if (pathOffsetU + pathLenU > (stringPoolLen & 0xFFFFFFFFL)) return null;
            if (pathLenU == targetBytes.length) {
                final int absOff = stringPoolOffset + (int) pathOffsetU;
                boolean match = true;
                for (int i = 0; i < targetBytes.length; i++) {
                    if (buf.get(absOff + i) != targetBytes[i]) {
                        match = false;
                        break;
                    }
                }
                if (match) {
                    final byte[] sha = new byte[32];
                    final ByteBuffer slice = buf.duplicate();
                    slice.position(off + 8);
                    slice.get(sha, 0, 32);
                    final long size = buf.getLong(off + 40);
                    return new Entry(h, sha, size, flags, relPath);
                }
            }
        }
        return null;
    }

    /** Formats {@code <base_url>/<sha256_hex>/<percent_encoded_rel_path>}. */
    String remoteUrl(Entry entry) {
        if (entry == null || baseUrl.isEmpty()) return null;
        final StringBuilder sb = new StringBuilder(baseUrl.length() + 1 + 64 + 1 + entry.path.length());
        sb.append(baseUrl).append('/').append(entry.sha256Hex()).append('/');
        final byte[] utf8 = entry.path.getBytes(StandardCharsets.UTF_8);
        for (byte rawByte : utf8) {
            final int b = rawByte & 0xFF;
            final boolean unreserved = (b >= 'A' && b <= 'Z') || (b >= 'a' && b <= 'z')
                    || (b >= '0' && b <= '9') || b == '-' || b == '.' || b == '_' || b == '~' || b == '/';
            if (unreserved) {
                sb.append((char) b);
            } else {
                sb.append('%').append(UPPER_HEX[b >>> 4]).append(UPPER_HEX[b & 0x0F]);
            }
        }
        return sb.toString();
    }

    /** Returns {@code true} iff {@code url} is http(s) targeting strictly a loopback dev host. */
    static boolean isLoopbackUrl(String url) {
        if (url == null || url.isEmpty()) return false;
        try {
            final URI uri = URI.create(url);
            final String scheme = uri.getScheme();
            if (scheme == null) return false;
            final String lowerScheme = scheme.toLowerCase(Locale.ROOT);
            if (!"http".equals(lowerScheme) && !"https".equals(lowerScheme)) return false;
            if (uri.getRawUserInfo() != null) return false;
            final String host = uri.getHost();
            if (host == null || host.isEmpty()) return false;
            if ("localhost".equalsIgnoreCase(host) || "::1".equals(host) || "[::1]".equals(host)) {
                return true;
            }
            return isLoopbackIpv4(host);
        } catch (IllegalArgumentException ignored) {
            return false;
        }
    }

    private static boolean isLoopbackIpv4(String host) {
        int part = 0;
        int digits = 0;
        int val = 0;
        int firstOctet = -1;
        for (int i = 0; i < host.length(); i++) {
            final char c = host.charAt(i);
            if (c == '.') {
                if (digits == 0 || part >= 3) return false;
                if (part == 0) firstOctet = val;
                part++;
                digits = 0;
                val = 0;
            } else if (c >= '0' && c <= '9') {
                val = val * 10 + (c - '0');
                if (val > 255) return false;
                digits++;
            } else {
                return false;
            }
        }
        return part == 3 && digits > 0 && firstOctet == 127;
    }

    /** Cyan4973 XXH64 matching {@code nativeview_hash::xxh64(bytes, seed)} bit-for-bit. */
    static long xxh64(byte[] data, long seed) {
        final int len = data.length;
        int i = 0;
        long h;
        if (len >= 32) {
            long v1 = seed + PRIME1 + PRIME2;
            long v2 = seed + PRIME2;
            long v3 = seed;
            long v4 = seed - PRIME1;
            while (i + 32 <= len) {
                v1 = round(v1, readU64Le(data, i));
                v2 = round(v2, readU64Le(data, i + 8));
                v3 = round(v3, readU64Le(data, i + 16));
                v4 = round(v4, readU64Le(data, i + 24));
                i += 32;
            }
            h = Long.rotateLeft(v1, 1) + Long.rotateLeft(v2, 7)
                    + Long.rotateLeft(v3, 12) + Long.rotateLeft(v4, 18);
            h = mergeRound(h, v1);
            h = mergeRound(h, v2);
            h = mergeRound(h, v3);
            h = mergeRound(h, v4);
        } else {
            h = seed + PRIME5;
        }
        h += len;
        while (i + 8 <= len) {
            h ^= round(0L, readU64Le(data, i));
            h = Long.rotateLeft(h, 27) * PRIME1 + PRIME4;
            i += 8;
        }
        if (i + 4 <= len) {
            h ^= (readU32Le(data, i) & 0xFFFFFFFFL) * PRIME1;
            h = Long.rotateLeft(h, 23) * PRIME2 + PRIME3;
            i += 4;
        }
        while (i < len) {
            h ^= (data[i] & 0xFFL) * PRIME5;
            h = Long.rotateLeft(h, 11) * PRIME1;
            i++;
        }
        h ^= (h >>> 33);
        h *= PRIME2;
        h ^= (h >>> 29);
        h *= PRIME3;
        h ^= (h >>> 32);
        return h;
    }

    private static long round(long acc, long lane) {
        return Long.rotateLeft(acc + lane * PRIME2, 31) * PRIME1;
    }

    private static long mergeRound(long acc, long val) {
        return (acc ^ round(0L, val)) * PRIME1 + PRIME4;
    }

    private static int readU32Le(byte[] b, int o) {
        return (b[o] & 0xFF)
                | ((b[o + 1] & 0xFF) << 8)
                | ((b[o + 2] & 0xFF) << 16)
                | ((b[o + 3] & 0xFF) << 24);
    }

    private static long readU64Le(byte[] b, int o) {
        return (readU32Le(b, o) & 0xFFFFFFFFL) | ((readU32Le(b, o + 4) & 0xFFFFFFFFL) << 32);
    }
}
