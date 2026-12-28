package io.github.nativeview.modules.image;

import android.content.Context;
import android.content.res.AssetFileDescriptor;
import android.content.res.AssetManager;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageDecoder;
import android.os.Build;

import io.github.nativeview.modules.image.generated.NvImageCachePolicy;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.Inet4Address;
import java.net.Inet6Address;
import java.net.InetAddress;
import java.net.URL;
import java.net.UnknownHostException;
import java.nio.ByteBuffer;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.Locale;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Half-octave decode-bucket quantization and Android {@link ImageDecoder} / two-pass
 * {@link BitmapFactory} decoding helpers backing {@link NvBitmapCache}.
 */
public final class NvBitmapDecoder {
    static final int SMALL_ICON_NATURAL_THRESHOLD_PX = NvImageCachePolicy.SMALL_ICON_NATURAL_THRESHOLD_PX;
    static final int SYNC_INLINE_DECODE_MAX_BYTES = NvImageCachePolicy.SYNC_INLINE_DECODE_MAX_BYTES;
    private static final int HTTP_CONNECT_TIMEOUT_MS = 10_000;
    private static final int HTTP_READ_TIMEOUT_MS = 15_000;
    private static final int MAX_HTTP_REDIRECTS = 5;
    private static final String ASSET_MANIFEST_FILENAME = "assets.nvmanifest";
    private static final AtomicLong REMOTE_TMP_SEQ = new AtomicLong(1L);
    private static volatile boolean manifestLoaded = false;
    private static volatile NvAssetManifest cachedManifest = null;
    /** Prefer GPU-resident {@code HARDWARE} bitmaps on API 26+ with automatic software fallback. */
    static volatile boolean preferHardwareBitmaps = true;

    /** Returns {@code true} when {@code bitmap} is backed by {@link Bitmap.Config#HARDWARE}. */
    public static boolean isHardwareBitmap(Bitmap bitmap) {
        return Build.VERSION.SDK_INT >= 26 && bitmap != null && bitmap.getConfig() == Bitmap.Config.HARDWARE;
    }

    /**
     * Returns a software-readable {@link Bitmap}, copying {@code HARDWARE} bitmaps to
     * {@code ARGB_8888}. Returns {@code null} when a hardware bitmap cannot be copied (callers
     * must skip software drawing rather than passing a hardware bitmap to a software canvas).
     */
    public static Bitmap ensureSoftwareBitmap(Bitmap bitmap) {
        if (bitmap == null || bitmap.isRecycled()) return null;
        if (!isHardwareBitmap(bitmap)) return bitmap;
        try {
            final Bitmap copy = bitmap.copy(Bitmap.Config.ARGB_8888, false);
            return (copy != null && !isHardwareBitmap(copy)) ? copy : null;
        } catch (Throwable ignored) {
            return null;
        }
    }

    /** Returns {@code bitmap} for hardware canvases, or a software copy (or {@code null}) for software canvases. */
    public static Bitmap resolveForCanvas(Bitmap bitmap, boolean hardwareAccelerated) {
        if (bitmap == null || bitmap.isRecycled()) return null;
        return hardwareAccelerated ? bitmap : ensureSoftwareBitmap(bitmap);
    }

    static float clampResizeMultiplier(float mult) {
        if (!Float.isFinite(mult) || mult <= 0f) return 1f;
        return Math.max(0.25f, Math.min(4.0f, mult));
    }

    static int computeTargetBucketScaled(int rawW, int rawH, int reqW, int reqH, int fit, float resizeMultiplier) {
        final float m = clampResizeMultiplier(resizeMultiplier);
        return computeTargetBucket(rawW, rawH, Math.max(1, Math.round(reqW * m)), Math.max(1, Math.round(reqH * m)), fit);
    }

    private NvBitmapDecoder() {}

    /** A decoded bitmap, its raw (natural) size, and whether it is full resolution (orientation-agnostic). */
    static final class Decoded {
        final Bitmap bitmap;
        final int rawW;
        final int rawH;
        final boolean natural;

        Decoded(Bitmap bitmap, int rawW, int rawH) {
            this.bitmap = bitmap;
            this.rawW = rawW;
            this.rawH = rawH;
            this.natural = rawW > 0 && rawH > 0
                    && Math.max(bitmap.getWidth(), bitmap.getHeight()) >= Math.max(rawW, rawH)
                    && Math.min(bitmap.getWidth(), bitmap.getHeight()) >= Math.min(rawW, rawH);
        }
    }

    static int quantizeBucket(int px) {
        if (px <= 0) return 0;
        for (int i = 0; i < NvImageCachePolicy.IMAGE_DECODE_BUCKETS_COUNT; i++) {
            final int b = NvImageCachePolicy.imageDecodeBuckets(i);
            if (px <= b) return b;
        }
        return 0;
    }

    static int requestedBucket(int reqW, int reqH, int fit) {
        if (fit == NvMediaFitValues.ImageFit.NONE || reqW <= 0 || reqH <= 0) return 0;
        return quantizeBucket(Math.max(reqW, reqH));
    }

    static int computeTargetBucket(int rawW, int rawH, int reqW, int reqH, int fit) {
        if (rawW <= 0 || rawH <= 0) return 0;
        final int natMax = Math.max(rawW, rawH);
        if (natMax <= SMALL_ICON_NATURAL_THRESHOLD_PX || fit == NvMediaFitValues.ImageFit.NONE) {
            return 0;
        }
        if (reqW <= 0 || reqH <= 0) return 0;
        final float sx = (float) reqW / (float) rawW;
        final float sy = (float) reqH / (float) rawH;
        final float scale = (fit == NvMediaFitValues.ImageFit.COVER || fit == NvMediaFitValues.ImageFit.FILL)
                ? Math.max(sx, sy)
                : Math.min(sx, sy);
        if (!Float.isFinite(scale) || scale >= 1f) return 0;
        final int needed = (int) Math.ceil(Math.max(1f, natMax * scale));
        if (needed >= natMax) return 0;
        return quantizeBucket(needed);
    }

    /** Power-of-two {@link BitmapFactory.Options#inSampleSize} skipping small icons ({@code <= 256px}). */
    static int calculateInSampleSize(int rawW, int rawH, int reqW, int reqH) {
        if (rawW <= 0 || rawH <= 0 || reqW <= 0 || reqH <= 0) return 1;
        if (Math.max(rawW, rawH) <= SMALL_ICON_NATURAL_THRESHOLD_PX) return 1;
        int sample = 1;
        while ((rawW / (sample * 2)) >= reqW && (rawH / (sample * 2)) >= reqH) {
            sample *= 2;
        }
        return sample;
    }

    /** {@code <= 4 KiB} AND header max edge {@code <= 256 px}: safe to decode synchronously. */
    static boolean isTinyEncoded(byte[] bytes) {
        if (bytes == null || bytes.length > SYNC_INLINE_DECODE_MAX_BYTES) return false;
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        return Math.max(bounds.outWidth, bounds.outHeight) <= SMALL_ICON_NATURAL_THRESHOLD_PX;
    }

    static Decoded decodeScaledSync(Context appContext, byte[] inlineBytes, String url, int reqW, int reqH, int fit) {
        try {
            if (inlineBytes != null) {
                return decodeByteArrayScaled(inlineBytes, reqW, reqH, fit);
            }
            if (url == null || url.isEmpty()) return null;
            final String assetRel = NvAssetPath.stripScheme(url);
            if (assetRel != null) {
                // Same path policy as every platform (`nativeview-assets`): strict decoding, no traversal.
                final NvAssetPath.Decoded asset = NvAssetPath.decodeRelative(assetRel);
                if (appContext == null || asset.status != NvAssetPath.Status.OK) return null;
                try {
                    return decodeAssetScaled(appContext.getAssets(), asset.path, reqW, reqH, fit);
                } catch (FileNotFoundException ignored) {
                    // Local APK miss: fall through to NVAM0001 remote manifest lookup.
                    final byte[] remoteBytes = loadRemoteManifestAsset(appContext, asset.path);
                    return remoteBytes != null ? decodeByteArrayScaled(remoteBytes, reqW, reqH, fit) : null;
                }
            }
            if (url.startsWith("file://")) {
                return decodeFileScaled(url.substring("file://".length()), reqW, reqH, fit);
            }
            if (isHttpUrl(url)) {
                final byte[] fetched = loadHttpWithDiskCache(appContext, url);
                return fetched != null ? decodeByteArrayScaled(fetched, reqW, reqH, fit) : null;
            }
        } catch (Exception ignored) {
            return null;
        }
        return null;
    }

    private static NvAssetManifest loadAppManifest(Context appContext) {
        if (manifestLoaded) return cachedManifest;
        synchronized (NvBitmapDecoder.class) {
            if (manifestLoaded) return cachedManifest;
            NvAssetManifest parsed = null;
            try (InputStream in = appContext.getAssets().open(ASSET_MANIFEST_FILENAME)) {
                final ByteArrayOutputStream out = new ByteArrayOutputStream(4096);
                final byte[] buf = new byte[8192];
                final int limit = (int) Math.min(Integer.MAX_VALUE, NvAssetPath.MAX_BYTES);
                boolean overflow = false;
                int n;
                while ((n = in.read(buf)) >= 0) {
                    if (out.size() + n > limit) {
                        overflow = true;
                        break;
                    }
                    out.write(buf, 0, n);
                }
                if (!overflow && out.size() > 0) {
                    parsed = NvAssetManifest.parse(out.toByteArray());
                }
            } catch (IOException ignored) {
                parsed = null;
            }
            cachedManifest = parsed;
            manifestLoaded = true;
            return parsed;
        }
    }

    private static byte[] loadRemoteManifestAsset(Context appContext, String relPath) {
        final NvAssetManifest manifest = loadAppManifest(appContext);
        if (manifest == null) return null;
        final NvAssetManifest.Entry entry = manifest.lookup(relPath);
        if (entry == null || !entry.isRemote() || entry.size < 0 || entry.size > NvAssetPath.MAX_BYTES) {
            return null;
        }
        final int maxBytes = (int) Math.min(Integer.MAX_VALUE, NvAssetPath.MAX_BYTES);
        final String hex = entry.sha256Hex();
        final File cacheDir = new File(appContext.getCacheDir(), "nv-assets-cache");
        final File cacheFile = new File(cacheDir, hex);
        if (cacheFile.isFile()) {
            final byte[] cached = readFileBounded(cacheFile, maxBytes);
            if (cached != null && sha256Matches(cached, entry.sha256)) {
                return cached;
            }
            cacheFile.delete();
        }
        final String remoteUrl = manifest.remoteUrl(entry);
        if (remoteUrl == null) return null;
        final boolean allowLoopback = NvAssetManifest.isLoopbackUrl(manifest.baseUrl());
        final byte[] fetched = fetchRemoteAssetBytes(remoteUrl, maxBytes, allowLoopback);
        if (fetched == null || !sha256Matches(fetched, entry.sha256)) return null;
        writeFileAtomic(cacheDir, cacheFile, hex, fetched);
        return fetched;
    }

    private static boolean isAllowedInetAddress(InetAddress addr, boolean allowLoopback) {
        if (addr == null) return false;
        if (addr.isLoopbackAddress()) return allowLoopback;
        if (addr.isAnyLocalAddress()
                || addr.isLinkLocalAddress()
                || addr.isSiteLocalAddress()
                || addr.isMulticastAddress()) {
            return false;
        }
        final byte[] raw = addr.getAddress();
        if (addr instanceof Inet4Address && raw.length == 4) {
            final int a = raw[0] & 0xFF;
            final int b = raw[1] & 0xFF;
            final int c = raw[2] & 0xFF;
            if (a == 0 || a == 10 || a == 127) return false;
            if (a == 100 && b >= 64 && b <= 127) return false; // CGNAT 100.64.0.0/10
            if (a == 169 && b == 254) return false; // link-local / cloud metadata
            if (a == 172 && b >= 16 && b <= 31) return false;
            if (a == 192 && b == 168) return false;
            if (a == 192 && b == 0 && (c == 0 || c == 2)) return false;
            if (a == 198 && (b == 18 || b == 19)) return false;
            if (a == 198 && b == 51 && c == 100) return false;
            if (a == 203 && b == 0 && c == 113) return false;
            if (a >= 224) return false;
            return true;
        }
        if (addr instanceof Inet6Address && raw.length == 16) {
            final int b0 = raw[0] & 0xFF;
            final int b1 = raw[1] & 0xFF;
            // Unique-local fc00::/7, link-local fe80::/10, deprecated site-local fec0::/10, multicast ff00::/8.
            if ((b0 & 0xFE) == 0xFC) return false;
            if (b0 == 0xFE && (b1 & 0xC0) == 0x80) return false;
            if (b0 == 0xFE && (b1 & 0xC0) == 0xC0) return false;
            if (b0 == 0xFF) return false;
            boolean isV4Mapped = (raw[10] & 0xFF) == 0xFF && (raw[11] & 0xFF) == 0xFF;
            for (int i = 0; i < 10 && isV4Mapped; i++) {
                if (raw[i] != 0) isV4Mapped = false;
            }
            if (isV4Mapped) return false;
            return true;
        }
        return false;
    }

    private static boolean isAllowedRemoteAssetUrl(URL url, boolean allowLoopback) {
        if (url == null || url.getUserInfo() != null) return false;
        final String proto = url.getProtocol() != null ? url.getProtocol().toLowerCase(Locale.ROOT) : "";
        final boolean schemeOk = "https".equals(proto)
                || (allowLoopback && "http".equals(proto) && NvAssetManifest.isLoopbackUrl(url.toString()));
        if (!schemeOk) return false;
        String host = url.getHost();
        if (host == null || host.isEmpty()) return false;
        if (host.startsWith("[") && host.endsWith("]") && host.length() > 2) {
            host = host.substring(1, host.length() - 1);
        }
        if ("localhost".equalsIgnoreCase(host) && !allowLoopback) return false;
        try {
            final InetAddress[] addrs = InetAddress.getAllByName(host);
            if (addrs == null || addrs.length == 0) return false;
            for (InetAddress addr : addrs) {
                if (!isAllowedInetAddress(addr, allowLoopback)) return false;
            }
            return true;
        } catch (UnknownHostException ignored) {
            return false;
        }
    }

    private static byte[] fetchRemoteAssetBytes(String initialUrl, int maxBytes, boolean allowLoopback) {
        String current = initialUrl.trim();
        for (int hop = 0; hop <= MAX_HTTP_REDIRECTS; hop++) {
            HttpURLConnection conn = null;
            try {
                final URL parsed = new URL(current);
                if (!isAllowedRemoteAssetUrl(parsed, allowLoopback)) return null;
                final String prevProto = parsed.getProtocol() != null ? parsed.getProtocol().toLowerCase(Locale.ROOT) : "";
                conn = (HttpURLConnection) parsed.openConnection();
                conn.setInstanceFollowRedirects(false);
                conn.setConnectTimeout(HTTP_CONNECT_TIMEOUT_MS);
                conn.setReadTimeout(HTTP_READ_TIMEOUT_MS);
                final int status = conn.getResponseCode();
                if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) {
                    final String loc = conn.getHeaderField("Location");
                    if (loc == null || loc.isEmpty()) return null;
                    final URL next = new URL(parsed, loc);
                    final String nextProto = next.getProtocol() != null ? next.getProtocol().toLowerCase(Locale.ROOT) : "";
                    if ("https".equals(prevProto) && !"https".equals(nextProto)) return null;
                    if (!isAllowedRemoteAssetUrl(next, allowLoopback)) return null;
                    current = next.toString();
                    continue;
                }
                if (status < 200 || status >= 300) return null;
                final long contentLen = conn.getContentLengthLong();
                if (contentLen > maxBytes) return null;
                try (InputStream in = conn.getInputStream()) {
                    final ByteArrayOutputStream out = new ByteArrayOutputStream(
                            contentLen > 0 && contentLen <= 256 * 1024 ? (int) contentLen : 8192);
                    final byte[] buf = new byte[8192];
                    int n;
                    while ((n = in.read(buf)) >= 0) {
                        if (out.size() + n > maxBytes) return null;
                        out.write(buf, 0, n);
                    }
                    return out.size() > 0 ? out.toByteArray() : null;
                }
            } catch (IOException ignored) {
                return null;
            } finally {
                if (conn != null) conn.disconnect();
            }
        }
        return null;
    }

    private static boolean sha256Matches(byte[] bytes, byte[] expected) {
        try {
            final byte[] digest = MessageDigest.getInstance("SHA-256").digest(bytes);
            return Arrays.equals(digest, expected);
        } catch (NoSuchAlgorithmException e) {
            return false;
        }
    }

    /** The whole of {@code file} when it is non-empty and at most {@code maxBytes} long, else {@code null}. */
    static byte[] readFileBounded(File file, int maxBytes) {
        if (file.length() <= 0L || file.length() > maxBytes) return null;
        try (FileInputStream in = new FileInputStream(file)) {
            final ByteArrayOutputStream out = new ByteArrayOutputStream((int) file.length());
            final byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) >= 0) {
                if (out.size() + n > maxBytes) return null;
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        } catch (IOException ignored) {
            return null;
        }
    }

    private static void writeFileAtomic(File dir, File dst, String hex, byte[] bytes) {
        if (!dir.isDirectory() && !dir.mkdirs()) return;
        final File tmp = new File(dir, ".tmp." + hex + "." + REMOTE_TMP_SEQ.getAndIncrement());
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(bytes);
            out.flush();
        } catch (IOException ignored) {
            tmp.delete();
            return;
        }
        if (!tmp.renameTo(dst)) {
            tmp.delete();
        }
    }

    private static boolean isHttpUrl(String url) {
        final String lower = url.length() >= 8 ? url.substring(0, 8).toLowerCase(Locale.ROOT) : url.toLowerCase(Locale.ROOT);
        return lower.startsWith("http://") || lower.startsWith("https://");
    }

    private static byte[] loadHttpWithDiskCache(Context appContext, String url) {
        if (url.length() > NvImageCachePolicy.MAX_IMAGE_URL_BYTES) return null;
        final int maxBytes = (int) Math.min(Integer.MAX_VALUE, NvAssetPath.MAX_BYTES);
        final NvDiskImageCache disk = NvDiskImageCache.shared(appContext);
        if (disk != null) {
            final byte[] cached = disk.get(url, maxBytes);
            if (cached != null) return cached;
        }
        final byte[] fetched = fetchHttpBytes(url, maxBytes);
        if (fetched != null && disk != null) {
            disk.put(url, fetched);
        }
        return fetched;
    }

    private static byte[] fetchHttpBytes(String initialUrl, int maxBytes) {
        String current = initialUrl.trim();
        for (int hop = 0; hop <= MAX_HTTP_REDIRECTS; hop++) {
            HttpURLConnection conn = null;
            try {
                final URL parsed = new URL(current);
                final String proto = parsed.getProtocol() != null ? parsed.getProtocol().toLowerCase(Locale.ROOT) : "";
                if (!"http".equals(proto) && !"https".equals(proto)) return null;
                conn = (HttpURLConnection) parsed.openConnection();
                conn.setInstanceFollowRedirects(false);
                conn.setConnectTimeout(HTTP_CONNECT_TIMEOUT_MS);
                conn.setReadTimeout(HTTP_READ_TIMEOUT_MS);
                conn.setRequestProperty("Accept", "image/*,*/*;q=0.5");
                final int status = conn.getResponseCode();
                if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) {
                    final String loc = conn.getHeaderField("Location");
                    if (loc == null || loc.isEmpty()) return null;
                    final URL next = new URL(parsed, loc);
                    final String nextProto = next.getProtocol() != null ? next.getProtocol().toLowerCase(Locale.ROOT) : "";
                    if (!"http".equals(nextProto) && !"https".equals(nextProto)) return null;
                    current = next.toString();
                    continue;
                }
                if (status < 200 || status >= 300) return null;
                final String ct = conn.getContentType();
                if (ct != null && ct.toLowerCase(Locale.ROOT).startsWith("text/html")) return null;
                final long contentLen = conn.getContentLengthLong();
                if (contentLen > maxBytes) return null;
                try (InputStream in = conn.getInputStream()) {
                    final ByteArrayOutputStream out = new ByteArrayOutputStream(
                            contentLen > 0 && contentLen <= 256 * 1024 ? (int) contentLen : 8192);
                    final byte[] buf = new byte[8192];
                    int n;
                    while ((n = in.read(buf)) >= 0) {
                        if (out.size() + n > maxBytes) return null;
                        out.write(buf, 0, n);
                    }
                    return out.size() > 0 ? out.toByteArray() : null;
                }
            } catch (IOException ignored) {
                return null;
            } finally {
                if (conn != null) conn.disconnect();
            }
        }
        return null;
    }

    private static Decoded decoded(Bitmap bitmap, int rawW, int rawH) {
        return bitmap == null ? null : new Decoded(bitmap, rawW, rawH);
    }

    private static Decoded decodeByteArrayScaled(byte[] bytes, int reqW, int reqH, int fit) {
        if (bytes.length == 0) return null;
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                // `ImageDecoder.createSource(ByteBuffer)` is API 28+ (`byte[]` overload is API 31+).
                final ImageDecoder.Source source = ImageDecoder.createSource(ByteBuffer.wrap(bytes));
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory (e.g. under Robolectric / unsupported format).
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        Bitmap bmp = decodeByteArrayWithFallback(bytes, opts);
        return decoded(bmp, bounds.outWidth, bounds.outHeight);
    }

    private static Bitmap decodeByteArrayWithFallback(byte[] bytes, BitmapFactory.Options opts) {
        final boolean triedHw = Build.VERSION.SDK_INT >= 26 && opts.inPreferredConfig == Bitmap.Config.HARDWARE;
        try {
            final Bitmap bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
            if (bmp != null || !triedHw) return bmp;
        } catch (Throwable ignored) {
            if (!triedHw) return null;
        }
        opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.length, opts);
    }

    /** The asset's byte length: its descriptor length when stored uncompressed, else the stream's remaining length. */
    private static long assetLength(AssetManager assets, String assetPath) throws IOException {
        try (AssetFileDescriptor fd = assets.openFd(assetPath)) {
            return fd.getLength();
        } catch (FileNotFoundException compressed) {
            try (InputStream in = assets.open(assetPath)) {
                return in.available();
            }
        }
    }

    private static Decoded decodeAssetScaled(AssetManager assets, String assetPath, int reqW, int reqH, int fit)
            throws IOException {
        if (assetLength(assets, assetPath) > NvAssetPath.MAX_BYTES) return null;
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                final ImageDecoder.Source source = ImageDecoder.createSource(assets, assetPath);
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory reopening AssetInputStream cleanly.
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        try (InputStream in1 = assets.open(assetPath)) {
            BitmapFactory.decodeStream(in1, null, bounds);
        }
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        final boolean triedHw = Build.VERSION.SDK_INT >= 26 && opts.inPreferredConfig == Bitmap.Config.HARDWARE;
        Bitmap bmp = null;
        // Always reopen AssetInputStream between passes (`reset()` is unsupported on compressed assets).
        try (InputStream in2 = assets.open(assetPath)) {
            bmp = BitmapFactory.decodeStream(in2, null, opts);
        } catch (Throwable ignored) {
            if (!triedHw) throw ignored;
        }
        if (bmp == null && triedHw) {
            opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
            try (InputStream in3 = assets.open(assetPath)) {
                bmp = BitmapFactory.decodeStream(in3, null, opts);
            }
        }
        return decoded(bmp, bounds.outWidth, bounds.outHeight);
    }

    private static Decoded decodeFileScaled(String path, int reqW, int reqH, int fit) {
        if (Build.VERSION.SDK_INT >= 28) {
            try {
                final ImageDecoder.Source source = ImageDecoder.createSource(new File(path));
                return decodeWithImageDecoder(source, reqW, reqH, fit);
            } catch (Throwable ignored) {
                // Fall back to two-pass BitmapFactory.
            }
        }
        final BitmapFactory.Options bounds = new BitmapFactory.Options();
        bounds.inJustDecodeBounds = true;
        BitmapFactory.decodeFile(path, bounds);
        final BitmapFactory.Options opts = buildSampleOptions(bounds.outWidth, bounds.outHeight, reqW, reqH, fit);
        final boolean triedHw = Build.VERSION.SDK_INT >= 26 && opts.inPreferredConfig == Bitmap.Config.HARDWARE;
        Bitmap bmp = null;
        try {
            bmp = BitmapFactory.decodeFile(path, opts);
        } catch (Throwable ignored) {
            if (!triedHw) return null;
        }
        if (bmp == null && triedHw) {
            opts.inPreferredConfig = Bitmap.Config.ARGB_8888;
            bmp = BitmapFactory.decodeFile(path, opts);
        }
        return decoded(bmp, bounds.outWidth, bounds.outHeight);
    }

    static BitmapFactory.Options buildSampleOptions(int rawW, int rawH, int reqW, int reqH, int fit) {
        final BitmapFactory.Options opts = new BitmapFactory.Options();
        if (preferHardwareBitmaps && Build.VERSION.SDK_INT >= 26 && Build.VERSION.SDK_INT < 28) {
            opts.inPreferredConfig = Bitmap.Config.HARDWARE;
        }
        final int bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit);
        if (bucket > 0 && rawW > 0 && rawH > 0) {
            final int maxDim = Math.max(rawW, rawH);
            final int scaledW = Math.max(1, (int) Math.round((double) rawW * bucket / maxDim));
            final int scaledH = Math.max(1, (int) Math.round((double) rawH * bucket / maxDim));
            opts.inSampleSize = calculateInSampleSize(rawW, rawH, scaledW, scaledH);
        }
        return opts;
    }

    private static Decoded decodeWithImageDecoder(ImageDecoder.Source source, int reqW, int reqH, int fit)
            throws IOException {
        if (Build.VERSION.SDK_INT < 28) return null;
        if (preferHardwareBitmaps) {
            try {
                return decodeWithImageDecoderAllocator(source, reqW, reqH, fit, ImageDecoder.ALLOCATOR_HARDWARE);
            } catch (Throwable ignored) {
                // Fall back to software allocator on unsupported formats or non-HWUI environments.
            }
        }
        return decodeWithImageDecoderAllocator(source, reqW, reqH, fit, ImageDecoder.ALLOCATOR_SOFTWARE);
    }

    private static Decoded decodeWithImageDecoderAllocator(
            ImageDecoder.Source source, int reqW, int reqH, int fit, int allocator) throws IOException {
        final int[] raw = new int[2];
        final Bitmap bitmap = ImageDecoder.decodeBitmap(source, (decoder, info, src) -> {
            decoder.setAllocator(allocator);
            final int rawW = info.getSize().getWidth();
            final int rawH = info.getSize().getHeight();
            raw[0] = rawW;
            raw[1] = rawH;
            final int bucket = computeTargetBucket(rawW, rawH, reqW, reqH, fit);
            if (bucket > 0 && rawW > 0 && rawH > 0) {
                final int maxDim = Math.max(rawW, rawH);
                if (bucket < maxDim) {
                    final int dstW = Math.max(1, (int) Math.round((double) rawW * bucket / maxDim));
                    final int dstH = Math.max(1, (int) Math.round((double) rawH * bucket / maxDim));
                    decoder.setTargetSize(dstW, dstH);
                }
            }
        });
        return decoded(bitmap, raw[0], raw[1]);
    }
}
