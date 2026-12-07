package io.github.nativeview.modules.image;

import android.content.Context;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.Comparator;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Bounded, atomic, off-UI file-backed disk cache for encoded remote image bytes.
 *
 * <p>Stores each entry under {@code <dir>/<sha256(uri)>.nvimg} with an explicit header carrying the
 * original UTF-8 URI so collisions never return foreign payloads. Writes land in a sibling
 * {@code .tmp} file and swap atomically via {@link File#renameTo(File)}.
 */
final class NvDiskImageCache {
    private static final byte[] MAGIC = new byte[] {'N', 'V', 'I', 'M', 'G', '0', '0', '1'};
    private static final String FILE_EXT = ".nvimg";
    static final int DEFAULT_MAX_ENTRIES = 512;
    static final long DEFAULT_MAX_BYTES = 128L * 1024L * 1024L;
    private static final AtomicLong TMP_SEQ = new AtomicLong(1L);

    private static volatile NvDiskImageCache sharedInstance;

    private final File dir;
    private final int maxEntries;
    private final long maxBytes;
    private final Object ioLock = new Object();

    NvDiskImageCache(File dir, int maxEntries, long maxBytes) {
        this.dir = dir;
        this.maxEntries = Math.max(1, maxEntries);
        this.maxBytes = Math.max(64L * 1024L, maxBytes);
    }

    static NvDiskImageCache shared(Context appContext) {
        if (appContext == null) return null;
        NvDiskImageCache local = sharedInstance;
        if (local == null) {
            synchronized (NvDiskImageCache.class) {
                local = sharedInstance;
                if (local == null) {
                    final File root = new File(appContext.getCacheDir(), "nv-img-disk");
                    local = new NvDiskImageCache(root, DEFAULT_MAX_ENTRIES, DEFAULT_MAX_BYTES);
                    sharedInstance = local;
                }
            }
        }
        return local;
    }

    byte[] get(String uri, int maxPayloadBytes) {
        if (uri == null || uri.isEmpty()) return null;
        final File file = entryFile(uri);
        if (!file.isFile()) return null;
        final byte[] raw = readAll(file, maxPayloadBytes + uri.length() * 3 + 64);
        if (raw == null) return null;
        return decodeEntry(raw, uri, maxPayloadBytes);
    }

    boolean put(String uri, byte[] payload) {
        if (uri == null || uri.isEmpty() || payload == null || payload.length == 0) return false;
        final byte[] uriBytes = uri.getBytes(StandardCharsets.UTF_8);
        final int totalLen = MAGIC.length + 4 + uriBytes.length + payload.length;
        if (totalLen > maxBytes) return false;
        synchronized (ioLock) {
            if (!dir.isDirectory() && !dir.mkdirs()) return false;
            final File dst = entryFile(uri);
            final File tmp = new File(dir, hashHex(uriBytes) + "." + TMP_SEQ.getAndIncrement() + ".tmp");
            try (FileOutputStream out = new FileOutputStream(tmp)) {
                out.write(MAGIC);
                out.write(uriBytes.length & 0xFF);
                out.write((uriBytes.length >>> 8) & 0xFF);
                out.write((uriBytes.length >>> 16) & 0xFF);
                out.write((uriBytes.length >>> 24) & 0xFF);
                out.write(uriBytes);
                out.write(payload);
                out.flush();
            } catch (IOException ignored) {
                tmp.delete();
                return false;
            }
            if (!tmp.renameTo(dst)) {
                if (!dst.delete() || !tmp.renameTo(dst)) {
                    tmp.delete();
                    return false;
                }
            }
            evictOverBudgetLocked();
            return true;
        }
    }

    void clear() {
        synchronized (ioLock) {
            final File[] files = listEntriesLocked();
            for (File f : files) f.delete();
        }
    }

    int entryCount() {
        synchronized (ioLock) {
            return listEntriesLocked().length;
        }
    }

    private File entryFile(String uri) {
        return new File(dir, hashHex(uri.getBytes(StandardCharsets.UTF_8)) + FILE_EXT);
    }

    private File[] listEntriesLocked() {
        final File[] files = dir.listFiles((d, name) -> name.endsWith(FILE_EXT));
        return files != null ? files : new File[0];
    }

    private void evictOverBudgetLocked() {
        final File[] files = listEntriesLocked();
        long total = 0L;
        for (File f : files) total += f.length();
        int count = files.length;
        if (count <= maxEntries && total <= maxBytes) return;
        Arrays.sort(files, Comparator.comparingLong(File::lastModified));
        for (File f : files) {
            if (count <= maxEntries && total <= maxBytes) break;
            final long len = f.length();
            if (f.delete()) {
                count--;
                total = Math.max(0L, total - len);
            }
        }
    }

    private static byte[] readAll(File file, int cap) {
        if (file.length() <= 0L || file.length() > cap) return null;
        try (FileInputStream in = new FileInputStream(file)) {
            final ByteArrayOutputStream out = new ByteArrayOutputStream((int) file.length());
            final byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (out.size() + n > cap) return null;
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        } catch (IOException ignored) {
            return null;
        }
    }

    private static byte[] decodeEntry(byte[] raw, String expectedUri, int maxPayloadBytes) {
        final int headerLen = MAGIC.length + 4;
        if (raw.length <= headerLen) return null;
        for (int i = 0; i < MAGIC.length; i++) {
            if (raw[i] != MAGIC[i]) return null;
        }
        final int uriLen = (raw[8] & 0xFF)
                | ((raw[9] & 0xFF) << 8)
                | ((raw[10] & 0xFF) << 16)
                | ((raw[11] & 0xFF) << 24);
        if (uriLen <= 0 || headerLen + uriLen >= raw.length) return null;
        final String storedUri = new String(raw, headerLen, uriLen, StandardCharsets.UTF_8);
        if (!expectedUri.equals(storedUri)) return null;
        final int payloadStart = headerLen + uriLen;
        final int payloadLen = raw.length - payloadStart;
        if (payloadLen <= 0 || payloadLen > maxPayloadBytes) return null;
        return Arrays.copyOfRange(raw, payloadStart, raw.length);
    }

    private static String hashHex(byte[] bytes) {
        try {
            final byte[] digest = MessageDigest.getInstance("SHA-256").digest(bytes);
            final char[] hex = new char[16];
            final char[] digits = "0123456789abcdef".toCharArray();
            for (int i = 0; i < 8; i++) {
                final int v = digest[i] & 0xFF;
                hex[i * 2] = digits[v >>> 4];
                hex[i * 2 + 1] = digits[v & 0x0F];
            }
            return new String(hex);
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }
}
