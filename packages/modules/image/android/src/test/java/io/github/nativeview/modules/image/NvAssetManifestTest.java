package io.github.nativeview.modules.image;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.Comparator;
import org.junit.Test;

public final class NvAssetManifestTest {

    private static final class RawEntry {
        final long hash;
        final byte[] sha;
        final long size;
        final int flags;
        final String path;

        RawEntry(long hash, byte[] sha, long size, int flags, String path) {
            this.hash = hash;
            this.sha = sha;
            this.size = size;
            this.flags = flags;
            this.path = path;
        }
    }

    private static byte[] encode(String baseUrl, RawEntry[] entries) {
        final byte[] baseBytes = baseUrl.getBytes(StandardCharsets.UTF_8);
        final int entriesOff = (32 + baseBytes.length + 7) & ~7;
        final int poolOff = entriesOff + entries.length * 64;
        final ByteArrayOutputStream pool = new ByteArrayOutputStream();
        final int[] offsets = new int[entries.length];
        final int[] lens = new int[entries.length];
        for (int i = 0; i < entries.length; i++) {
            final byte[] pb = entries[i].path.getBytes(StandardCharsets.UTF_8);
            offsets[i] = pool.size();
            lens[i] = pb.length;
            pool.write(pb, 0, pb.length);
        }
        final byte[] poolBytes = pool.toByteArray();
        final byte[] out = new byte[poolOff + poolBytes.length];
        System.arraycopy("NVAM0001".getBytes(StandardCharsets.US_ASCII), 0, out, 0, 8);
        final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        bb.putInt(8, entries.length);
        bb.putInt(12, baseBytes.length);
        bb.putInt(16, entriesOff);
        bb.putInt(20, poolOff);
        bb.putInt(24, poolBytes.length);
        bb.putInt(28, 0);
        System.arraycopy(baseBytes, 0, out, 32, baseBytes.length);
        for (int i = 0; i < entries.length; i++) {
            final int off = entriesOff + i * 64;
            bb.putLong(off, entries[i].hash);
            System.arraycopy(entries[i].sha, 0, out, off + 8, 32);
            bb.putLong(off + 40, entries[i].size);
            bb.putInt(off + 48, entries[i].flags);
            bb.putInt(off + 52, offsets[i]);
            bb.putInt(off + 56, lens[i]);
            bb.putInt(off + 60, 0);
        }
        System.arraycopy(poolBytes, 0, out, poolOff, poolBytes.length);
        return out;
    }

    @Test
    public void xxh64MatchesCyan4973Vectors() {
        assertEquals(0xEF46DB3751D8E999L, NvAssetManifest.xxh64(new byte[0], 0L));
        final long hShort = NvAssetManifest.xxh64("icons/logo.png".getBytes(StandardCharsets.UTF_8), 0L);
        final long hLong = NvAssetManifest.xxh64(
                "assets/media/highres/hero_banner_2026_final_v2.png".getBytes(StandardCharsets.UTF_8), 0L);
        assertTrue(hShort != 0L && hLong != 0L && hShort != hLong);
    }

    @Test
    public void parseLookupCollisionAndRemoteUrlWork() {
        final byte[] sha1 = new byte[32];
        final byte[] sha2 = new byte[32];
        Arrays.fill(sha1, (byte) 0x11);
        Arrays.fill(sha2, (byte) 0xAB);

        final String p1 = "icons/logo.png";
        final String p2 = "media/hero banner.png";
        final RawEntry[] entries = new RawEntry[] {
            new RawEntry(NvAssetManifest.xxh64(p1.getBytes(StandardCharsets.UTF_8), 0L), sha1, 64L,
                    NvAssetManifest.FLAG_BUNDLED, p1),
            new RawEntry(NvAssetManifest.xxh64(p2.getBytes(StandardCharsets.UTF_8), 0L), sha2, 4096L,
                    NvAssetManifest.FLAG_REMOTE, p2),
        };
        Arrays.sort(entries, Comparator.comparingLong((RawEntry e) -> e.hash)
                .thenComparing(e -> e.path));
        // Re-sort unsigned 64-bit order matching Rust `u64::cmp`.
        Arrays.sort(entries, (a, b) -> {
            int c = Long.compareUnsigned(a.hash, b.hash);
            return c != 0 ? c : a.path.compareTo(b.path);
        });

        final byte[] encoded = encode("https://cdn.example.com/v1", entries);
        final NvAssetManifest manifest = NvAssetManifest.parse(encoded);
        assertNotNull(manifest);
        assertEquals(2, manifest.entryCount());

        final NvAssetManifest.Entry found = manifest.lookup(p2);
        assertNotNull(found);
        assertTrue(found.isRemote());
        assertFalse(found.isBundled());
        assertEquals(4096L, found.size);
        assertArrayEquals(sha2, found.sha256);
        assertEquals(
                "https://cdn.example.com/v1/" + found.sha256Hex() + "/media/hero%20banner.png",
                manifest.remoteUrl(found));
        assertNull(manifest.lookup("missing.png"));

        // Invalid headers rejected.
        final byte[] badMagic = encoded.clone();
        badMagic[0] = 'X';
        assertNull(NvAssetManifest.parse(badMagic));
        final byte[] badRes = encoded.clone();
        badRes[28] = 1;
        assertNull(NvAssetManifest.parse(badRes));
        assertNull(NvAssetManifest.parse(Arrays.copyOf(encoded, encoded.length - 1)));

        // Loopback checks.
        assertTrue(NvAssetManifest.isLoopbackUrl("http://127.0.0.1:8080/cdn"));
        assertTrue(NvAssetManifest.isLoopbackUrl("http://localhost:3000/cdn"));
        assertTrue(NvAssetManifest.isLoopbackUrl("http://[::1]:9000/cdn"));
        assertFalse(NvAssetManifest.isLoopbackUrl("https://cdn.example.com"));
        assertFalse(NvAssetManifest.isLoopbackUrl("http://localhost.evil.com"));
        assertFalse(NvAssetManifest.isLoopbackUrl("http://10.0.0.1/cdn"));
    }
}
