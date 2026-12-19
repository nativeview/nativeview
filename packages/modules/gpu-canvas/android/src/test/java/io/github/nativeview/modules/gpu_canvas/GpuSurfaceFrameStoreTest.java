package io.github.nativeview.modules.gpu_canvas;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.junit.Assert.fail;

import android.graphics.Bitmap;

import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import io.github.nativeview.hybrid.CpuFrameDescriptor;
import io.github.nativeview.hybrid.GpuSurfacePixelFormat;
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.IntConsumer;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public final class GpuSurfaceFrameStoreTest {
    private static long packToken(int surfaceId, int reloadGen) {
        return (surfaceId & 0xFFFFFFFFL) | (((long) reloadGen) << 32);
    }

    @Test
    public void premultipliesStraightAlphaRgbaAndBgra() {
        final GpuSurfaceFrameStore store = new GpuSurfaceFrameStore();
        final long owner = packToken(1, 1);

        // 2x1 straight-alpha RGBA8:
        //   pixel 0: R=200, G=100, B=50, A=128 -> premul R=100, G=50, B=25, A=128
        //   pixel 1: R=255, G=128, B=64, A=0   -> premul R=0, G=0, B=0, A=0
        final byte[] rgba = new byte[] {
            (byte) 200, (byte) 100, (byte) 50, (byte) 128,
            (byte) 255, (byte) 128, (byte) 64, (byte) 0,
        };
        assertEquals(
                GpuSurfaceFrameStore.PublishStatus.OK,
                store.publishCpuFrameWithStatus(
                        owner, 10, 2, 1, 8, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 1L, rgba));

        final GpuSurfaceFrameStore.Frame frame = store.latest(10);
        assertNotNull(frame);
        assertNotNull(frame.bitmap);
        final ByteBuffer out = ByteBuffer.allocate(8);
        frame.bitmap.copyPixelsToBuffer(out);
        final byte[] raw = out.array();
        // Pixel 0 premultiplied RGBA
        assertEquals(100, raw[0] & 0xFF);
        assertEquals(50, raw[1] & 0xFF);
        assertEquals(25, raw[2] & 0xFF);
        assertEquals(128, raw[3] & 0xFF);
        // Pixel 1 alpha == 0 zeros RGB
        assertEquals(0, raw[4] & 0xFF);
        assertEquals(0, raw[5] & 0xFF);
        assertEquals(0, raw[6] & 0xFF);
        assertEquals(0, raw[7] & 0xFF);

        // Strided 2x1 BGRA8 (stride 12, 4 bytes padding) -> R=200, G=100, B=50, A=128
        final byte[] bgra = new byte[] {
            (byte) 50, (byte) 100, (byte) 200, (byte) 128,
            (byte) 10, (byte) 20, (byte) 30, (byte) 255,
            (byte) 99, (byte) 99, (byte) 99, (byte) 99,
        };
        assertEquals(
                GpuSurfaceFrameStore.PublishStatus.OK,
                store.publishCpuFrameWithStatus(
                        owner, 11, 2, 1, 12, GpuSurfaceFrameStore.PIXEL_FORMAT_BGRA8, 2L, bgra));
        final GpuSurfaceFrameStore.Frame bgraFrame = store.latest(11);
        assertNotNull(bgraFrame);
        final ByteBuffer outBgra = ByteBuffer.allocate(8);
        bgraFrame.bitmap.copyPixelsToBuffer(outBgra);
        final byte[] rawBgra = outBgra.array();
        assertEquals(100, rawBgra[0] & 0xFF);
        assertEquals(50, rawBgra[1] & 0xFF);
        assertEquals(25, rawBgra[2] & 0xFF);
        assertEquals(128, rawBgra[3] & 0xFF);
        assertEquals(30, rawBgra[4] & 0xFF);
        assertEquals(20, rawBgra[5] & 0xFF);
        assertEquals(10, rawBgra[6] & 0xFF);
        assertEquals(255, rawBgra[7] & 0xFF);
    }

    @Test
    public void enforcesCrossSurfaceOwnerIsolation() {
        final GpuSurfaceFrameStore store = new GpuSurfaceFrameStore();
        final AndroidGpuSurfaceHost host = new AndroidGpuSurfaceHost(store);
        final long surfAG1 = packToken(10, 1);
        final long surfAG2 = packToken(10, 2);
        final long surfB = packToken(20, 1);

        final byte[] pxA = new byte[] {
            (byte) 255, 0, 0, (byte) 255,
        };
        final byte[] pxB = new byte[] {
            0, (byte) 255, 0, (byte) 255,
        };

        final CpuFrameDescriptor desc =
                new CpuFrameDescriptor(42, 1, 1, 4, GpuSurfacePixelFormat.Rgba8, 0, 0, 0, 1L);
        host.publishCpuFrame(surfAG1, desc, pxA);
        assertNotNull(store.latest(42));
        assertEquals(1L, store.latest(42).frameSeq);

        // Surface B cannot overwrite Surface A's active surfaceId.
        try {
            host.publishCpuFrame(
                    surfB,
                    new CpuFrameDescriptor(42, 1, 1, 4, GpuSurfacePixelFormat.Rgba8, 0, 0, 0, 2L),
                    pxB);
            fail("expected PERMISSION_DENIED when Surface B overwrites Surface A");
        } catch (DirectException e) {
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, e.statusCode());
        }

        // Surface B cannot remove Surface A's active surfaceId.
        try {
            host.removeSurface(surfB, 42);
            fail("expected PERMISSION_DENIED when Surface B removes Surface A");
        } catch (DirectException e) {
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, e.statusCode());
        }
        assertNotNull(store.latest(42));
        assertEquals(1L, store.latest(42).frameSeq);

        // Surface A newer generation supersedes gen 1; stale gen 1 cannot clobber gen 2.
        host.publishCpuFrame(
                surfAG2,
                new CpuFrameDescriptor(42, 1, 1, 4, GpuSurfacePixelFormat.Rgba8, 0, 0, 0, 3L),
                pxA);
        assertEquals(3L, store.latest(42).frameSeq);
        assertEquals(
                GpuSurfaceFrameStore.PublishStatus.PERMISSION_DENIED,
                store.publishCpuFrameWithStatus(
                        surfAG1, 42, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 4L, pxA));
        assertEquals(
                GpuSurfaceFrameStore.PublishStatus.PERMISSION_DENIED,
                store.removeSurfaceWithStatus(surfAG1, 42));

        // Surface A owner can remove its own surfaceId, after which Surface B can claim it.
        host.removeSurface(surfAG2, 42);
        assertNull(store.latest(42));
        host.publishCpuFrame(
                surfB,
                new CpuFrameDescriptor(42, 1, 1, 4, GpuSurfacePixelFormat.Rgba8, 0, 0, 0, 5L),
                pxB);
        assertEquals(5L, store.latest(42).frameSeq);
    }

    @Test
    public void teardownAndObserversNotifyOnlyAffectedSurfaces() {
        final GpuSurfaceFrameStore store = new GpuSurfaceFrameStore();
        final List<Integer> seen = new ArrayList<>();
        final IntConsumer obs = seen::add;
        store.addObserver(obs);

        final byte[] px = new byte[] {10, 20, 30, (byte) 255};
        final long tokA1 = packToken(5, 1);
        final long tokA2 = packToken(5, 2);
        final long tokB = packToken(6, 1);

        assertTrue(store.publishCpuFrame(tokA1, 100, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 1L, px));
        assertTrue(store.publishCpuFrame(tokA2, 101, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 2L, px));
        assertTrue(store.publishCpuFrame(tokB, 200, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 3L, px));
        assertEquals(3, seen.size());

        store.onSurfaceTeardown(tokA1);
        assertNull(store.latest(100));
        assertNotNull(store.latest(101));
        assertNotNull(store.latest(200));
        assertEquals(4, seen.size());
        assertEquals(Integer.valueOf(100), seen.get(3));

        // Teardown with gen=0 drops all remaining generations of surface 5.
        store.onSurfaceTeardown(packToken(5, 0));
        assertNull(store.latest(101));
        assertNotNull(store.latest(200));

        store.removeObserver(obs);
        final int countBefore = seen.size();
        store.clear();
        assertNull(store.latest(200));
        assertEquals(countBefore, seen.size());
    }

    @Test
    public void androidComponentPrunesDetachedNodesAndDetachesObserver() {
        final GpuSurfaceFrameStore store = new GpuSurfaceFrameStore();
        final NvGpuSurfaceAndroidComponent comp = new NvGpuSurfaceAndroidComponent(store);
        final List<Integer> invalidated = new ArrayList<>();

        // Frame 1: nodes 2 (surfaceId=7) and 3 (surfaceId=8) are live.
        final TestScene s1 = new TestScene(8, 1L, 1)
                .node(2, 1, 0f, 0f, 40f, 40f)
                .node(3, 1, 40f, 0f, 40f, 40f);
        s1.table(NvGpuCanvasTables.GpuSurface.KEY, NvGpuCanvasTables.GpuSurface.WORDS, false)
                .set(2, NvGpuCanvasTables.GpuSurface.SURFACE_ID, 7)
                .set(2, NvGpuCanvasTables.GpuSurface.FRAME_REV, 1)
                .set(3, NvGpuCanvasTables.GpuSurface.SURFACE_ID, 8)
                .set(3, NvGpuCanvasTables.GpuSurface.FRAME_REV, 1);
        final SceneReader r1 = s1.reader();
        final TableReader t1 = r1.findTable(NvGpuCanvasTables.GpuSurface.KEY);
        assertNotNull(t1);
        comp.prepareBatch(r1, t1, null, 1f, true, invalidated::add);
        assertEquals(7, comp.surfaceIdFor(s1.id(2)));
        assertEquals(8, comp.surfaceIdFor(s1.id(3)));
        assertEquals(2, invalidated.size());

        // Observer notifies bound node outside `synchronized (entries)` (re-entrant read works).
        invalidated.clear();
        final byte[] px = new byte[] {10, 20, 30, (byte) 255};
        final AtomicInteger reentrantReads = new AtomicInteger(0);
        comp.prepareBatch(r1, t1, null, 1f, false, nodeId -> {
            invalidated.add(nodeId);
            reentrantReads.addAndGet(comp.surfaceIdFor(nodeId));
        });
        assertTrue(store.publishCpuFrame(packToken(1, 1), 7, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 1L, px));
        assertEquals(1, invalidated.size());
        assertEquals(Integer.valueOf(s1.id(2)), invalidated.get(0));
        assertEquals(7, reentrantReads.get());

        // Frame 2 with fullSync == false: node 3 detached/removed -> pruned cleanly!
        invalidated.clear();
        final TestScene s2 = new TestScene(8, 2L, 1).node(2, 1, 0f, 0f, 40f, 40f);
        s2.table(NvGpuCanvasTables.GpuSurface.KEY, NvGpuCanvasTables.GpuSurface.WORDS, false)
                .set(2, NvGpuCanvasTables.GpuSurface.SURFACE_ID, 7)
                .set(2, NvGpuCanvasTables.GpuSurface.FRAME_REV, 1);
        final SceneReader r2 = s2.reader();
        final TableReader t2 = r2.findTable(NvGpuCanvasTables.GpuSurface.KEY);
        assertNotNull(t2);
        comp.prepareBatch(r2, t2, null, 1f, false, invalidated::add);
        assertEquals(7, comp.surfaceIdFor(s2.id(2)));
        assertEquals(0, comp.surfaceIdFor(s1.id(3)));
        assertTrue(invalidated.contains(s1.id(3)));

        // detach() / close() removes observer so subsequent publishes do not fire invalidation.
        invalidated.clear();
        comp.detach();
        assertTrue(store.publishCpuFrame(packToken(1, 1), 7, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 2L, px));
        assertEquals(0, invalidated.size());
        assertEquals(0, comp.surfaceIdFor(s2.id(2)));
        comp.close();
        assertFalse(store.publishCpuFrame(packToken(1, 1), 0, 1, 1, 4, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 3L, px));
    }
}
