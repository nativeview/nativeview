package io.github.nativeview.android.jni;

import io.github.nativeview.host.FieldSpec;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.RuntimeSurface;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import io.github.nativeview.modules.canvas.DrawList;
import io.github.nativeview.modules.canvas.generated.NvCanvasTables;
import io.github.nativeview.modules.image.ImageSource;
import io.github.nativeview.modules.image.generated.NvImageTables;
import java.nio.ByteBuffer;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

/**
 * Real `libnv_runtime` through `libnv_android_shell` on a desktop JVM: packed scene frames over
 * the standard tables, resources, deltas, viewport, host text measurer, hit testing, scrolling,
 * and app hot reload.
 *
 * <p>Args: fixture dir, hot-v1 app, hot-v2 app, bad-interface app.
 */
public final class SceneJniTest {
    private SceneJniTest() {}

    static final Key64 DRAW_LIST_KIND = DrawList.KIND;

    public static void main(String[] args) throws Exception {
        System.loadLibrary("nv_android_shell");
        final Expect c = new Expect();
        final Fixtures fx = new Fixtures(Path.of(args[0]));
        frames(c, fx);
        compactArraysAndTableCountShrink(c, fx);
        layoutAndMeasure(c, fx);
        hotReload(c, Path.of(args[1]), Path.of(args[2]), Path.of(args[3]));
        surface(c, fx);
        surfaceEdges(c, fx);
        c.finish("android_scene_jni_test");
    }

    static TableReader table(SceneReader s, Key64 key) {
        final TableReader t = s.findTable(key);
        if (t == null) throw new IllegalStateException("table " + key + " not published");
        return t;
    }

    static int row(SceneReader s, Key64 key, int nodeId) {
        return s.rowOf(table(s, key), s.resolve(nodeId));
    }

    static String str(SceneReader s, Key64 key, int nodeId, FieldSpec f) {
        final int r = row(s, key, nodeId);
        return r < 0 ? null : s.text(table(s, key), r, f);
    }

    static void frames(Expect c, Fixtures fx) throws Exception {
        final long h = NativeRuntime.create(1, 360f, 800f, 1f);
        c.that(h != 0L, "create");
        final Fixtures.Scene scene = new Fixtures.Scene(h);
        c.eq(NativeRuntime.submitFrame(h, fx.frame("showcase_1.nv02"), fx.frame("showcase_1.nv02").remaining()), 0, "submit keyframe");
        SceneReader s = scene.acquire();
        c.that(s.frameId() > 0, "frame id");
        for (String n : new String[] {"column", "title", "input", "image", "scroll", "row0", "row1", "row2", "canvas", "button"}) {
            c.that(s.resolve(fx.id(n)) > 0, n + " is live");
        }
        final int title = fx.id("title");
        c.eq(str(s, NvTables.Text.KEY, title, NvTables.Text.TEXT), "Hello NV", "title text");
        final TableReader typo = table(s, NvTables.Typography.KEY);
        final int tr = s.rowOf(typo, s.resolve(title));
        c.that(typo.f32(tr, NvTables.Typography.FONT_SIZE) == 24f, "font size");
        c.eq(typo.u32(tr, NvTables.Typography.FONT_WEIGHT), 700, "font weight");
        c.eq(Rgba.r(typo.color(tr, NvTables.Typography.COLOR)), 248, "text color");
        final TableReader visual = table(s, NvTables.Visual.KEY);
        final int col = s.resolve(fx.id("column"));
        c.that(!visual.isSparse(), "visual is dense");
        c.eq(Rgba.b(visual.color(s.rowOf(visual, col), NvTables.Visual.BACKGROUND)), 42, "column background");
        c.that(visual.f32(s.rowOf(visual, col), NvTables.Visual.BORDER_RADIUS) == 12f, "border radius");
        c.that(Math.abs(visual.f32(s.rowOf(visual, col), NvTables.Visual.OPACITY) - 0.9f) < 1e-6, "opacity");
        final int input = fx.id("input");
        c.eq(str(s, io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.KEY, input,
                io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.VALUE), "draft", "input value");
        c.eq(str(s, io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.KEY, input,
                io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.PLACEHOLDER), "Type here", "placeholder");
        c.that(table(s, io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.KEY)
                .bool(row(s, io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.KEY, input),
                        io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.SECURE), "secure");
        c.eq(str(s, NvTables.Accessibility.KEY, input, NvTables.Accessibility.LABEL), "Password", "a11y label");
        final int button = fx.id("button");
        final TableReader a11y = table(s, NvTables.Accessibility.KEY);
        final int br = s.rowOf(a11y, s.resolve(button));
        c.that(a11y.isPresent(br, NvTables.Accessibility.ROLE)
                && a11y.u32(br, NvTables.Accessibility.ROLE) == NvTables.Values.AriaRole.BUTTON, "button role");
        c.eq(str(s, NvTables.DebugId.KEY, button, NvTables.DebugId.TEST_ID), "submit-btn", "test id");
        semantics(c, fx, s);
        final int scrollIdx = s.resolve(fx.id("scroll"));
        c.that(s.primaryTable(scrollIdx) == null, "scroll is a priority-0 modifier and does not claim primary_slot");
        c.that(s.rowOf(table(s, NvTables.Scroll.KEY), scrollIdx) >= 0, "scroll container attaches nv.scroll table");
        c.eq(s.childCount(s.resolve(fx.id("scroll"))), 3, "scroll children");
        c.eq(s.childId(s.resolve(fx.id("scroll")), 2), fx.id("row2"), "third row");
        final int bi = s.resolve(button);
        c.that(s.width(bi) == 120f && s.height(bi) == 44f, "button rect");

        // Resources: image URL and canvas draw list, zero-copy by id.
        final TableReader image = table(s, NvImageTables.Image.KEY);
        final int ir = s.rowOf(image, s.resolve(fx.id("image")));
        c.eq(image.u32(ir, NvImageTables.Image.SRC), fx.id("logo_res"), "image src id");
        c.eq(image.u32(ir, NvImageTables.Image.FIT), NvMediaFitValues.ImageFit.CONTAIN, "image fit");
        final long[] kf = new long[1];
        final ByteBuffer logo = NativeRuntime.resource(h, fx.id("logo_res"), kf);
        c.that(logo != null && kf[0] == ImageSource.KIND.value(), "image resource kind");
        final int keyframeEpoch = s.sceneEpoch();
        final List<Integer> createdRes = new ArrayList<>();
        for (int i = 0; i < s.dirtyResourceCount(); i++) createdRes.add(s.dirtyResource(i));
        c.that(createdRes.contains(fx.id("logo_res")) && createdRes.contains(fx.id("canvas_res")), "keyframe resources are dirty: " + createdRes);
        c.eq(logo == null ? null : ImageSource.decode(logo).url, "asset://logo.png", "image url");
        final ByteBuffer draw = NativeRuntime.resource(h, fx.id("canvas_res"), kf);
        c.that(draw != null && draw.capacity() > 0 && kf[0] == DRAW_LIST_KIND.value(), "draw list resource (module kind mirrored raw)");
        assertLiveFillRect(c, draw, 0f, 0f, 120f, 40f, 30, 41, 59, 255, "showcase_1 draw list");
        c.eq(table(s, NvCanvasTables.Canvas.KEY).u32(row(s, NvCanvasTables.Canvas.KEY, fx.id("canvas")), NvCanvasTables.Canvas.DRAW_LIST),
                fx.id("canvas_res"), "canvas draw list id");
        c.that(NativeRuntime.resource(h, 0, kf) == null && NativeRuntime.resource(h, 9999, kf) == null, "missing resources");
        final ByteBuffer again = NativeRuntime.resource(h, fx.id("logo_res"), null);
        c.that(again != null && again.capacity() == logo.capacity(), "null kind array is allowed");
        scene.release();
        c.that(NativeRuntime.resource(h, fx.id("logo_res"), kf) == null, "no resources without a scene");

        // Delta: text edit, image swap, row removal.
        final ByteBuffer f2 = fx.frame("showcase_2.nv02");
        c.eq(NativeRuntime.submitFrame(h, f2, f2.remaining()), 0, "submit delta");
        s = scene.acquire();
        c.eq(s.sceneEpoch(), keyframeEpoch, "a delta stays in the keyframe's epoch");
        c.eq(str(s, NvTables.Text.KEY, title, NvTables.Text.TEXT), "Hello again", "edited text");
        final List<Integer> removed = new ArrayList<>();
        for (int i = 0; i < s.removedCount(); i++) removed.add(s.removedId(i));
        c.that(removed.contains(fx.id("row2")), "removed row reported");
        c.eq(s.resolve(fx.id("row2")), -1, "removed row is gone");
        c.eq(s.childCount(s.resolve(fx.id("scroll"))), 2, "scroll children after removal");
        boolean titleDirty = false;
        for (int i = 0; i < s.dirtyCount(); i++) titleDirty |= s.dirtyIndex(i) == s.resolve(title);
        c.that(titleDirty, "edited node is dirty");
        final List<Integer> deltaRes = new ArrayList<>();
        for (int i = 0; i < s.dirtyResourceCount(); i++) deltaRes.add(s.dirtyResource(i));
        c.that(deltaRes.contains(fx.id("hero_res")) && !deltaRes.contains(fx.id("canvas_res")),
                "only (re)defined resources are dirty: " + deltaRes);
        final ByteBuffer hero = NativeRuntime.resource(h, fx.id("hero_res"), kf);
        final ImageSource heroSrc = hero == null ? null : ImageSource.decode(hero);
        c.that(heroSrc != null && heroSrc.url == null && heroSrc.encoded.remaining() == 4 && heroSrc.encoded.get(1) == 'P', "inline image bytes");
        if (fx.id("hero_res") != fx.id("logo_res")) {
            c.that(NativeRuntime.resource(h, fx.id("logo_res"), kf) == null, "released image resource is gone");
        }
        scene.release();
        recycledAndEphemeral(c, fx, h, scene, keyframeEpoch);

        // Bad input never crashes: heap buffer, short length, corrupt bytes.
        c.eq(NativeRuntime.submitFrame(h, ByteBuffer.allocate(8), 8), NvRuntimeAbi.STATUS_INVALID_ARG, "heap buffer rejected");
        c.eq(NativeRuntime.submitFrame(h, f2, f2.capacity() + 1), NvRuntimeAbi.STATUS_INVALID_ARG, "length past capacity");
        final ByteBuffer junk = ByteBuffer.allocateDirect(32);
        c.that(NativeRuntime.submitFrame(h, junk, 32) != 0, "corrupt frame rejected");
        c.that(!NativeRuntime.lastError(h).isEmpty(), "corrupt frame explains itself");
        c.eq(NativeRuntime.acquireScene(h, new long[3], new ByteBuffer[3]), NvRuntimeAbi.STATUS_INVALID_ARG, "short packed arrays");
        final SceneReader repacked = scene.acquire();
        final int activeTables = repacked.tableCount();
        c.that(repacked.resolve(title) > 0, "a full frame follows a rejected acquire");
        scene.release();
        final long[] shortHeader = new long[NvJniFrame.headerLen(activeTables) - 1];
        c.eq(NativeRuntime.acquireScene(h, shortHeader, new ByteBuffer[NvJniFrame.slabsLen(activeTables)]),
                NvRuntimeAbi.STATUS_INVALID_ARG, "a header one word short of headerLen(tableCount)");
        c.eq((int) shortHeader[NvJniFrame.H_TABLE_COUNT], activeTables,
                "short acquireScene reports required tableCount in header[H_TABLE_COUNT]");
        c.eq(NativeRuntime.acquireScene(h, new long[NvJniFrame.headerLen(activeTables)],
                        new ByteBuffer[NvJniFrame.slabsLen(activeTables) - 1]),
                NvRuntimeAbi.STATUS_INVALID_ARG, "a slabs array one slot short of slabsLen(tableCount)");
        threadAffinity(c, h);
        c.eq(NativeRuntime.destroy(h), NvRuntimeAbi.STATUS_OK, "destroy on the owner thread");
    }

    /**
     * Exercises compact JNI frame arrays and `table_count` transitions `0 -> N -> M (< N) -> N`
     * under `-Xcheck:jni`, ensuring stale `GlobalRef`s are released unconditionally on shrink and
     * full-size arrays clear stale trailing Java `slabs` slots to `null`.
     */
    static void compactArraysAndTableCountShrink(Expect c, Fixtures fx) throws Exception {
        final long h = NativeRuntime.create(99, 360f, 800f, 1f);
        c.that(h != 0L, "compact create");
        final SceneReader reader = new SceneReader();
        try {
            // 1. table_count = 0 (fresh surface before any frame) with exact compact arrays.
            final long[] h0 = new long[NvJniFrame.headerLen(0)];
            final ByteBuffer[] s0 = new ByteBuffer[NvJniFrame.slabsLen(0)];
            c.eq(NativeRuntime.acquireScene(h, h0, s0), NvRuntimeAbi.STATUS_OK, "acquire compact 0 tables");
            reader.attach(h0, s0);
            c.eq(reader.tableCount(), 0, "initial tableCount is 0");
            reader.detach();
            NativeRuntime.releaseScene(h);

            // 2. 0 -> N: submit rich `showcase_1.nv02` keyframe.
            final ByteBuffer rich = fx.frame("showcase_1.nv02");
            c.eq(NativeRuntime.submitFrame(h, rich, rich.remaining()), 0, "submit rich keyframe");
            // Undersized compact probe reports exact needed tableCount N.
            c.eq(NativeRuntime.acquireScene(h, h0, s0), NvRuntimeAbi.STATUS_INVALID_ARG, "0-table arrays too short for N");
            final int nTables = (int) h0[NvJniFrame.H_TABLE_COUNT];
            c.that(nTables >= 4, "rich fixture publishes multiple tables: " + nTables);

            final long[] hN = new long[NvJniFrame.headerLen(nTables)];
            final ByteBuffer[] sN = new ByteBuffer[NvJniFrame.slabsLen(nTables)];
            c.eq(NativeRuntime.acquireScene(h, hN, sN), NvRuntimeAbi.STATUS_OK, "acquire compact N tables");
            reader.attach(hN, sN);
            c.eq(reader.tableCount(), nTables, "compact N tableCount");
            c.that(reader.findTable(NvTables.Text.KEY) != null, "compact N has Text");
            reader.detach();
            NativeRuntime.releaseScene(h);

            // 3. N -> M (< N): submit minimal `hot_v1.nv02` keyframe with compact M-sized arrays.
            final ByteBuffer small = fx.frame("hot_v1.nv02");
            c.eq(NativeRuntime.submitFrame(h, small, small.remaining()), 0, "submit small keyframe");
            c.eq(NativeRuntime.acquireScene(h, h0, s0), NvRuntimeAbi.STATUS_INVALID_ARG, "0-table arrays too short for M");
            final int mTables = (int) h0[NvJniFrame.H_TABLE_COUNT];
            c.that(mTables > 0 && mTables < nTables, "small fixture shrinks tableCount (" + mTables + " < " + nTables + ")");

            final long[] hM = new long[NvJniFrame.headerLen(mTables)];
            final ByteBuffer[] sM = new ByteBuffer[NvJniFrame.slabsLen(mTables)];
            c.eq(NativeRuntime.acquireScene(h, hM, sM), NvRuntimeAbi.STATUS_OK, "acquire compact M tables after shrink");
            reader.attach(hM, sM);
            c.eq(reader.tableCount(), mTables, "compact M tableCount");
            reader.detach();
            NativeRuntime.releaseScene(h);

            // 4. M -> N: grow back to rich `showcase_1.nv02` with compact N-sized arrays.
            c.eq(NativeRuntime.submitFrame(h, rich, rich.remaining()), 0, "re-submit rich keyframe");
            c.eq(NativeRuntime.acquireScene(h, hN, sN), NvRuntimeAbi.STATUS_OK, "acquire compact N tables after regrow");
            reader.attach(hN, sN);
            c.eq(reader.tableCount(), nTables, "regrown compact N tableCount");
            reader.detach();
            NativeRuntime.releaseScene(h);

            // 5. Full-size arrays across N -> M must null out stale trailing table slots in Java `slabs`.
            final long[] hFull = new long[NvJniFrame.HEADER_LEN];
            final ByteBuffer[] sFull = new ByteBuffer[NvJniFrame.SLABS_LEN];
            c.eq(NativeRuntime.acquireScene(h, hFull, sFull), NvRuntimeAbi.STATUS_OK, "acquire full N");
            NativeRuntime.releaseScene(h);
            c.eq(NativeRuntime.submitFrame(h, small, small.remaining()), 0, "shrink with full arrays");
            c.eq(NativeRuntime.acquireScene(h, hFull, sFull), NvRuntimeAbi.STATUS_OK, "acquire full M");
            for (int slot = NvJniFrame.slabsLen(mTables); slot < NvJniFrame.slabsLen(nTables); slot++) {
                c.that(sFull[slot] == null, "stale full-array slab slot " + slot + " cleared to null on shrink");
            }
            reader.attach(hFull, sFull);
            c.eq(reader.tableCount(), mTables, "full M tableCount");
            reader.detach();
            NativeRuntime.releaseScene(h);
        } finally {
            reader.detach();
            c.eq(NativeRuntime.destroy(h), NvRuntimeAbi.STATUS_OK, "compact destroy");
        }
    }

    /** `destroy` from another thread is refused (the surface is not freed under its owner). */
    static void threadAffinity(Expect c, long h) throws Exception {
        final int[] status = {-1};
        final Thread other = new Thread(() -> status[0] = NativeRuntime.destroy(h));
        other.start();
        other.join();
        c.eq(status[0], NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread destroy is refused");
        c.that(NativeRuntime.lastError(h).contains("owner thread"), "off-thread destroy explains itself (to the owner)");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "the surface survives a refused destroy");
        c.eq(NativeRuntime.lastError(h), "", "the next successful call clears it");

        // Every owner-thread entry point is gated: nothing off-thread touches the scene / slabs /
        // events / last_error (which would race the owner).
        final long[] header = new long[NvJniFrame.HEADER_LEN];
        final ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.SLABS_LEN];
        final int[] st = new int[4];
        final String[] err = new String[1];
        final boolean[] paired = {true};
        final Thread probe = new Thread(() -> {
            st[0] = NativeRuntime.tick(h, 0f, null);
            st[1] = NativeRuntime.acquireScene(h, header, slabs);
            st[2] = NativeRuntime.setViewport(h, 10f, 10f, 1f);
            st[3] = NativeRuntime.dispatchEvents(h, ByteBuffer.allocateDirect(8), 8, null);
            err[0] = NativeRuntime.lastError(h);
            NativeRuntime.releaseScene(h);
            paired[0] = NativeRuntime.pairIsConnected(h);  // the one any-thread query
        });
        probe.start();
        probe.join();
        for (int s : st) c.eq(s, NvRuntimeAbi.STATUS_INVALID_ARG, "off-thread call refused");
        c.eq(err[0], "", "off-thread lastError reads nothing");
        c.that(!paired[0], "pairIsConnected answers any thread");
        c.that(NativeRuntime.lastError(h).contains("owner thread"), "the owner learns of the refused calls");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "the owner keeps working");
    }

    /**
     * `RuntimeSurface` lifecycle edges: a consumer that closes then throws still closes the
     * surface; an off-thread close throws and leaves it open, also while a frame is in flight on
     * the owner (it never schedules the deferred close); a second close does nothing; a
     * synchronous executor hitting the per-render frame cap does not recurse.
     */
    static void surfaceEdges(Expect c, Fixtures fx) throws Exception {
        final ByteBuffer f1 = fx.frame("showcase_1.nv02");
        final RuntimeSurface throwing = new RuntimeSurface(11, 100f, 100f, 1f, Runnable::run);
        c.eq(throwing.submitFrame(f1, f1.remaining()), 0, "submit before a throwing consumer");
        throwing.setFrameConsumer((s, sf) -> {
            sf.close();
            throw new IllegalStateException("consumer bug");
        });
        c.throwsAny(throwing::render, "the consumer's exception propagates");
        c.eq(throwing.handle(), 0L, "close requested in onFrame still ran");

        final RuntimeSurface owned = new RuntimeSurface(12, 100f, 100f, 1f, Runnable::run);
        final Throwable[] offThread = new Throwable[1];
        final Thread closer = new Thread(() -> {
            try {
                owned.close();
            } catch (Throwable t) {
                offThread[0] = t;
            }
        });
        closer.start();
        closer.join();
        c.that(offThread[0] instanceof IllegalStateException, "off-thread close throws");
        c.that(owned.handle() != 0L, "a refused close leaves the surface open");
        offThread[0] = null;
        c.eq(owned.submitFrame(f1, f1.remaining()), 0, "submit before an off-thread close in onFrame");
        owned.setFrameConsumer((s, sf) -> {
            final Thread inFrame = new Thread(() -> {
                try {
                    sf.close();
                } catch (Throwable t) {
                    offThread[0] = t;
                }
            });
            inFrame.start();
            try {
                inFrame.join();
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        });
        c.that(owned.render(), "the frame with an off-thread close is delivered");
        c.that(offThread[0] instanceof IllegalStateException, "off-thread close during onFrame throws");
        c.that(owned.handle() != 0L, "... and schedules no close after the frame");
        owned.close();
        c.eq(owned.handle(), 0L, "the owner closes it");
        owned.close();
        c.eq(owned.handle(), 0L, "a second close does nothing");

        readsBetweenFrames(c, f1);

        final int[] frames = new int[1];
        try (RuntimeSurface endless = new RuntimeSurface(13, 360f, 800f, 1f, Runnable::run)) {
            c.eq(endless.submitFrame(f1, f1.remaining()), 0, "submit before an endless consumer");
            endless.setFrameConsumer((s, sf) -> {
                frames[0]++;
                sf.render();  // in-frame: schedules another frame every time
            });
            c.that(endless.render(), "endless frames: delivered");
            c.eq(frames[0], 4, "one render stops at MAX_FRAMES_PER_RENDER, without nesting another");
            c.that(endless.render(), "the next render continues");
            c.eq(frames[0], 8, "four more");
        }
    }

    /** {@link RuntimeSurface#readScene} answers from the published scene, and takes nothing from the next frame. */
    private static void readsBetweenFrames(Expect c, ByteBuffer f1) {
        final RuntimeSurface sf = new RuntimeSurface(14, 360f, 800f, 1f, Runnable::run);
        c.eq(sf.submitFrame(f1, f1.remaining()), 0, "submit before a read between frames");
        final long[] seen = new long[2];
        final Object[] nested = {""};
        sf.setFrameConsumer((s, host) -> {
            seen[0] = s.frameId();
            seen[1] = s.dirtyCount();
            nested[0] = host.readScene(r -> "read");
        });
        c.that(sf.render(), "the frame before the read is delivered");
        c.that(nested[0] == null, "no second read inside a frame");
        final SceneReader[] kept = new SceneReader[1];
        final Long id = sf.readScene(s -> {
            kept[0] = s;
            c.that(s.resolve(s.nodeId(1)) == 1, "the root is there");
            c.that(sf.readScene(r -> "read") == null, "no read inside a read");
            return s.frameId();
        });
        c.that(id != null && id == seen[0], "between frames it is the scene of the last frame");
        c.eq(kept[0].nodeCapacity(), 0, "the reader is gone after the call");
        c.throwsAny(() -> sf.readScene(s -> { throw new IllegalStateException("reader bug"); }), "an exception propagates");
        c.eq(sf.submitFrame(f1, f1.remaining()), 0, "the scene is released after a read that threw");
        c.that(sf.render() && seen[0] > id && seen[1] > 0L, "the next frame still has its changes");
        sf.close();
        c.that(sf.readScene(s -> "read") == null, "a closed surface has no scene");
    }

    /**
     * `dirty_resources` through JNI for ids whose bytes change without a new id: a freed id
     * recycled by a new image source, and an ephemeral draw list rewritten in place.
     */
    static void recycledAndEphemeral(Expect c, Fixtures fx, long h, Fixtures.Scene scene, int epoch) throws Exception {
        final ByteBuffer f3 = fx.frame("showcase_3.nv02");
        c.eq(NativeRuntime.submitFrame(h, f3, f3.remaining()), 0, "submit recycle frame");
        SceneReader s = scene.acquire();
        c.eq(s.sceneEpoch(), epoch, "recycling stays in the epoch");
        final int logo = fx.id("logo_res");
        final int recycled = fx.id("recycled_res");
        final int eph = fx.id("canvas_eph_res");
        c.eq(recycled & 0x00FF_FFFF, logo & 0x00FF_FFFF, "the fixture recycles the freed logo slot");
        c.eq((recycled >>> 24) & 0xFF, ((logo >>> 24) + 1) & 0xFF, "recycling bumps the resource generation");
        c.that(NativeRuntime.resource(h, logo, new long[1]) == null, "stale logo generation is rejected");
        c.that(s.isResourceDirty(recycled), "a recycled id is dirty");
        c.that(s.isResourceDirty(eph) && !s.isResourceDirty(fx.id("hero_res")), "new ephemeral id dirty, untouched hero clean");
        final long[] kf = new long[1];
        final ByteBuffer img = NativeRuntime.resource(h, recycled, kf);
        c.eq(img == null ? null : ImageSource.decode(img).url, "asset://recycled.png", "the recycled id serves its new bytes");
        final ByteBuffer d3 = NativeRuntime.resource(h, eph, kf);
        c.that(d3 != null && kf[0] == DrawList.KIND.value(), "showcase_3 ephemeral draw list kind");
        assertLiveFillRect(c, d3, 0f, 0f, 60f, 40f, 30, 41, 59, 255, "showcase_3 ephemeral draw list");
        final byte[] before = new byte[d3 == null ? 0 : d3.remaining()];
        if (d3 != null) d3.get(before);
        scene.release();

        final ByteBuffer f4 = fx.frame("showcase_4.nv02");
        c.eq(NativeRuntime.submitFrame(h, f4, f4.remaining()), 0, "submit ephemeral rewrite");
        s = scene.acquire();
        c.eq(s.dirtyResourceCount(), 1, "only the rewritten ephemeral id is dirty");
        c.that(s.isResourceDirty(eph), "an in-place ephemeral rewrite keeps its id and is dirty");
        final ByteBuffer d4 = NativeRuntime.resource(h, eph, kf);
        c.that(d4 != null && kf[0] == DrawList.KIND.value(), "showcase_4 ephemeral draw list kind");
        assertLiveFillRect(c, d4, 0f, 0f, 90f, 40f, 30, 41, 59, 255, "showcase_4 ephemeral draw list");
        final byte[] after = new byte[d4 == null ? 0 : d4.remaining()];
        if (d4 != null) d4.get(after);
        c.that(before.length > 0 && !java.util.Arrays.equals(before, after), "the same id carries new draw-list bytes");
        c.eq(table(s, NvCanvasTables.Canvas.KEY).u32(row(s, NvCanvasTables.Canvas.KEY, fx.id("canvas")), NvCanvasTables.Canvas.DRAW_LIST),
                eph, "canvas row points at the ephemeral id");
        scene.release();
    }

    /** Proves live Rust `FlatResource` draw-list bytes pass `DrawList.validate` and decode the exact `FillRect`. */
    static void assertLiveFillRect(Expect c, ByteBuffer buf, float ex, float ey, float ew, float eh,
            int er, int eg, int eb, int ea, String label) {
        if (buf == null) {
            c.that(false, label + " present");
            return;
        }
        final int pos = buf.position();
        final int len = buf.remaining();
        c.that(DrawList.validate(buf, pos, len) == null, label + " validates as canonical FlatResource");
        final int[] ops = new int[1];
        final int[] fillRects = new int[1];
        final float[] rect = new float[4];
        final int[] rgba = new int[1];
        final DrawList.Error err = DrawList.decode(buf, pos, len, new DrawList.Sink() {
            @Override public void onClear(int col) { ops[0]++; }
            @Override public void onFillRect(float x, float y, float w, float h, int col) {
                ops[0]++;
                fillRects[0]++;
                rect[0] = x;
                rect[1] = y;
                rect[2] = w;
                rect[3] = h;
                rgba[0] = col;
            }
            @Override public void onFillRoundedRect(float x, float y, float w, float h, float r, int col) { ops[0]++; }
            @Override public void onFillCircle(float cx, float cy, float r, int col) { ops[0]++; }
            @Override public void onStrokeLine(float x0, float y0, float x1, float y1, float w, int col) { ops[0]++; }
            @Override public void onStrokePolylineStart(int n, float w, int col) { ops[0]++; }
            @Override public void onStrokePolylinePoint(int i, float x, float y) {}
            @Override public void onStrokePolylineEnd() {}
            @Override public void onClipRect(float x, float y, float w, float h) { ops[0]++; }
            @Override public void onRestoreClip() { ops[0]++; }
        });
        c.that(err == null, label + " decodes");
        c.eq(buf.position(), pos, label + " buffer position untouched");
        c.eq(ops[0], 1, label + " op count");
        c.eq(fillRects[0], 1, label + " FillRect count");
        c.that(rect[0] == ex && rect[1] == ey && rect[2] == ew && rect[3] == eh,
                label + " rect (" + rect[0] + "," + rect[1] + "," + rect[2] + "," + rect[3] + ")");
        c.that(Rgba.r(rgba[0]) == er && Rgba.g(rgba[0]) == eg && Rgba.b(rgba[0]) == eb && Rgba.a(rgba[0]) == ea,
                label + " color");
    }

    /** {@link SceneSemantics} over real tables: kinds, pressability, and inherited typography. */
    static void semantics(Expect c, Fixtures fx, SceneReader s) {
        final SceneSemantics.Tables t = new SceneSemantics.Tables().bind(s);
        c.eq(SceneSemantics.kindOf(s, t, s.resolve(fx.id("title"))), SceneSemantics.Kind.TEXT, "title kind");
        c.eq(SceneSemantics.kindOf(s, t, s.resolve(fx.id("input"))), SceneSemantics.Kind.CONTAINER, "input is a module-owned container kind");
        c.eq(SceneSemantics.kindOf(s, t, s.resolve(fx.id("image"))), SceneSemantics.Kind.CONTAINER, "image is a module-owned container kind");
        final int canvasIdx = s.resolve(fx.id("canvas"));
        c.eq(SceneSemantics.kindOf(s, t, canvasIdx), SceneSemantics.Kind.CONTAINER, "canvas is a module-owned container kind");
        c.that(s.primaryTable(canvasIdx) != null && s.primaryTable(canvasIdx).key().equals(NvCanvasTables.Canvas.KEY),
                "canvas claims primary_slot via nv.canvas");
        c.eq(SceneSemantics.kindOf(s, t, s.resolve(fx.id("scroll"))), SceneSemantics.Kind.SCROLL, "scroll kind");
        c.eq(SceneSemantics.kindOf(s, t, s.resolve(fx.id("column"))), SceneSemantics.Kind.CONTAINER, "column kind");
        c.that(SceneSemantics.pressable(s, t, s.resolve(fx.id("button"))), "button is pressable");
        c.that(!SceneSemantics.pressable(s, t, s.resolve(fx.id("title"))), "title is not pressable");
        final SceneSemantics.TextStyle st = new SceneSemantics.TextStyle();
        st.resolve(s, t, s.resolve(fx.id("row0")));
        c.that(Rgba.r(st.color) == 1 && Rgba.g(st.color) == 2 && Rgba.b(st.color) == 3, "row inherits the column color");
        c.that(st.italic && st.align == NvTables.Values.TextAlign.CENTER, "row inherits italic + center through the scroll");
        c.that(st.fontSize == SceneSemantics.DEFAULT_FONT_SIZE && st.fontWeight == SceneSemantics.DEFAULT_FONT_WEIGHT, "unset fields keep defaults");
        st.resolve(s, t, s.resolve(fx.id("title")));
        c.that(Rgba.r(st.color) == 248 && st.fontSize == 24f && st.fontWeight == 700, "explicit fields win");
        c.that(st.italic && st.align == NvTables.Values.TextAlign.CENTER, "title inherits what it does not set");
        st.resolve(s, t, 0);
        c.that(st.fontSize == SceneSemantics.DEFAULT_FONT_SIZE, "null index resolves to defaults");
    }

    static void layoutAndMeasure(Expect c, Fixtures fx) throws Exception {
        final long h = NativeRuntime.create(0, Float.NaN, -1f, 0f);
        c.that(h != 0L, "create with sanitized config");
        final Fixtures.Scene scene = new Fixtures.Scene(h);
        final ByteBuffer f1 = fx.frame("showcase_1.nv02");
        c.eq(NativeRuntime.submitFrame(h, f1, f1.remaining()), 0, "submit");
        final int title = fx.id("title");
        SceneReader s = scene.acquire();
        final float heuristicW = s.width(s.resolve(title));
        scene.release();

        final List<String> measured = new ArrayList<>();
        final float[] lastStyle = new float[3];
        c.eq(NativeRuntime.setTextMeasurer(h, (text, fontSize, fontWeight, maxWidth, out) -> {
            measured.add(text);
            lastStyle[0] = fontSize;
            lastStyle[1] = fontWeight;
            lastStyle[2] = maxWidth;
            if (text.startsWith("Row")) throw new IllegalStateException("measurer failure must not crash");
            if (text.isEmpty()) return;  // writes nothing: 0 x 0
            out[0] = text.equals("Hello NV") ? 10f * text.length() : Float.NaN;
            out[1] = 20f;
        }), 0, "install measurer");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "relayout with the measurer");
        s = scene.acquire();
        final int ti = s.resolve(title);
        c.that(s.width(ti) == 10f * "Hello NV".length() && s.height(ti) == 20f, "host measurer sizes the title: " + s.width(ti) + "x" + s.height(ti));
        c.that(measured.contains("Hello NV") && measured.stream().anyMatch(t -> t.startsWith("Row")), "measurer sees every text leaf");
        c.that(!Float.isNaN(lastStyle[2]) && lastStyle[2] >= 0f, "max width contract");
        final int row0 = s.resolve(fx.id("row0"));
        c.that(s.height(row0) == 50f, "rows whose measurer throws keep their own fixed layout");
        scene.release();
        // Verify paragraph-level JNI marshaling carries fontFamilies, textAlign, and baseDirection cleanly under -Xcheck:jni.
        final int[] seenAlign = {-1};
        final int[] seenDir = {-1};
        final int[] seenFamiliesLen = {-1};
        c.eq(NativeRuntime.setTextMeasurer(h, new NativeRuntime.TextMeasurer() {
            @Override
            public void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
                out[0] = 40f;
                out[1] = 20f;
            }

            @Override
            public void measureParagraph(io.github.nativeview.host.ParagraphRuns p, float maxWidth, float[] out) {
                if ("Hello NV".equals(p.text)) {
                    seenAlign[0] = p.textAlign;
                    seenDir[0] = p.baseDirection;
                    seenFamiliesLen[0] = p.fontFamilies.length;
                }
                out[0] = 80f;
                out[1] = 20f;
            }
        }), 0, "install paragraph-aware measurer");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "relayout with paragraph-aware measurer");
        c.eq(seenAlign[0], NvTables.Values.TextAlign.CENTER, "JNI measureParagraph preserves textAlign");
        c.that(seenDir[0] >= 0, "JNI measureParagraph passes baseDirection (" + seenDir[0] + ")");
        c.eq(seenFamiliesLen[0], 1, "JNI measureParagraph marshals fontFamilies array");

        // Zero-copy ParagraphView JNI contract under -Xcheck:jni: direct buffers preserve fields,
        // detach cleanly after callback return, and steady-state measureParagraphView allocates 0 JVM bytes.
        final int[] viewAlign = {-1};
        final int[] viewDir = {-1};
        final int[] viewRuns = {-1};
        final float[] viewFontSize = {0f};
        final int[] viewFontWeight = {0};
        final io.github.nativeview.host.ParagraphView[] escapedRef = {null};
        final int[] viewCalls = {0};
        final int[] viewSink = {0};
        c.eq(NativeRuntime.setTextMeasurer(h, new NativeRuntime.TextMeasurer() {
            @Override
            public void measure(String text, float fontSize, int fontWeight, float maxWidth, float[] out) {
                out[0] = 40f;
                out[1] = 20f;
            }

            @Override
            public void measureParagraphView(io.github.nativeview.host.ParagraphView p, float maxWidth, float[] out) {
                viewCalls[0]++;
                escapedRef[0] = p;
                if (p.textEqualsAscii("Hello NV")) {
                    viewAlign[0] = p.textAlign();
                    viewDir[0] = p.baseDirection();
                    viewRuns[0] = p.runCount();
                    viewFontSize[0] = p.runFontSize(0);
                    viewFontWeight[0] = p.runFontWeight(0);
                }
                viewSink[0] += p.layoutHash() + p.runCount() + p.textAlign();
                out[0] = 80f;
                out[1] = 20f;
            }
        }), 0, "install direct-buffer ParagraphView measurer");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "relayout with ParagraphView measurer");
        c.eq(viewAlign[0], NvTables.Values.TextAlign.CENTER, "JNI measureParagraphView preserves textAlign");
        c.that(viewDir[0] >= 0, "JNI measureParagraphView preserves baseDirection");
        c.eq(viewRuns[0], 1, "JNI measureParagraphView preserves runCount");
        c.that(viewFontSize[0] == 24f && viewFontWeight[0] == 700, "JNI measureParagraphView preserves fontSize/weight");
        c.that(escapedRef[0] != null && escapedRef[0].runCount() == 0 && escapedRef[0].isEmpty(),
                "JNI detaches ParagraphView immediately after callback return");

        // Steady-state JNI allocation guard: mutating "Hello NV" in a copy of showcase_1.nv02 forces
        // real JNI on_measure callbacks every frame while keeping stable text_slab & single-run stack pointers.
        final ByteBuffer mutFrame = fx.frame("showcase_1.nv02");
        int helloOff = -1;
        for (int p = 0; p <= mutFrame.limit() - 8; p++) {
            if (mutFrame.get(p) == 'H' && mutFrame.get(p + 1) == 'e' && mutFrame.get(p + 2) == 'l'
                    && mutFrame.get(p + 3) == 'l' && mutFrame.get(p + 4) == 'o' && mutFrame.get(p + 5) == ' '
                    && mutFrame.get(p + 6) == 'N' && mutFrame.get(p + 7) == 'V') {
                helloOff = p;
                break;
            }
        }
        c.that(helloOff >= 0, "located Hello NV in fixture for JNI zero-alloc guard");
        if (helloOff >= 0) {
            for (int i = 0; i < 64; i++) {
                mutFrame.put(helloOff + 5, (byte) ('A' + (i / 26) % 26));
                mutFrame.put(helloOff + 6, (byte) ('a' + (i % 26)));
                NativeRuntime.submitFrame(h, mutFrame, mutFrame.limit());
            }
            final com.sun.management.ThreadMXBean bean =
                    (com.sun.management.ThreadMXBean) java.lang.management.ManagementFactory.getThreadMXBean();
            final long tid = Thread.currentThread().getId();
            viewCalls[0] = 0;
            final long b0 = bean.getThreadAllocatedBytes(tid);
            for (int i = 64; i < 192; i++) {
                mutFrame.put(helloOff + 5, (byte) ('A' + (i / 26) % 26));
                mutFrame.put(helloOff + 6, (byte) ('a' + (i % 26)));
                NativeRuntime.submitFrame(h, mutFrame, mutFrame.limit());
            }
            final long allocated = bean.getThreadAllocatedBytes(tid) - b0;
            c.that(viewCalls[0] >= 100, "steady-state JNI guard exercised >=100 real on_measure calls: " + viewCalls[0]);
            c.eq(allocated, 0L, "steady-state JNI measureParagraphView must allocate 0 JVM bytes across " + viewCalls[0] + " calls");
        }
        // Restore showcase_1.nv02 for subsequent assertions in layoutAndMeasure.
        c.eq(NativeRuntime.submitFrame(h, f1, f1.remaining()), 0, "restore showcase_1");

        c.eq(NativeRuntime.setTextMeasurer(h, null), 0, "remove measurer");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "relayout without the measurer");
        s = scene.acquire();
        c.that(s.width(s.resolve(title)) == heuristicW, "heuristic restored");
        scene.release();

        c.eq(NativeRuntime.setViewport(h, 200f, 500f, 2f), 0, "viewport");
        final int[] out = new int[1];
        c.eq(NativeRuntime.tick(h, 0.016f, out), 0, "tick");
        c.eq(NativeRuntime.tick(h, Float.NaN, out), 0, "NaN dt is sanitized");
        s = scene.acquire();
        c.that(s.width(1) == 200f && s.height(1) == 500f, "root follows viewport: " + s.width(1) + "x" + s.height(1));
        final int bi = s.resolve(fx.id("button"));
        final float bx = s.x(bi) + s.width(bi) / 2f;
        final float by = s.y(bi) + s.height(bi) / 2f;
        final int sc = s.resolve(fx.id("scroll"));
        scene.release();
        c.eq(NativeRuntime.hitTestPainted(h, bx, by, out), 0, "hit test status");
        c.eq(out[0], fx.id("button"), "hit test finds the pressable button");
        out[0] = -1;
        c.eq(NativeRuntime.hitTestPainted(h, -500f, -500f, out), 0, "a miss is not an error");
        c.eq(out[0], 0, "hit test outside");
        c.eq(NativeRuntime.hitTestPainted(h, Float.NaN, 1f, out), 0, "NaN hit test is a miss");
        c.eq(out[0], 0, "NaN hit test finds nothing");
        final float[] xy = new float[2];
        c.eq(NativeRuntime.scrollTo(h, fx.id("scroll"), 0f, 30f, xy), 0, "scroll");
        c.that(xy[1] == 30f, "scroll offset " + xy[1]);
        c.eq(NativeRuntime.scrollTo(h, fx.id("scroll"), 0f, 1000f, xy), 0, "overscroll");
        c.that(xy[1] == 70f, "scroll clamps to content (3 x 50 - 80): " + xy[1]);
        c.that(NativeRuntime.scrollTo(h, fx.id("title"), 0f, 10f, null) == NvRuntimeAbi.STATUS_NOT_FOUND, "non-scroll node");
        c.eq(NativeRuntime.scrollTo(h, fx.id("scroll"), Float.NaN, 0f, xy), NvRuntimeAbi.STATUS_INVALID_ARG, "NaN scroll rejected");
        c.that(xy[1] == 70f, "rejected scroll keeps the offset");
        c.that(sc > 0, "scroll resolved");
        c.eq(NativeRuntime.setWakeListener(h, () -> { }), 0, "wake listener");
        c.eq(NativeRuntime.setWakeListener(h, null), 0, "clear wake listener");
        NativeRuntime.destroy(h);
        NativeRuntime.destroy(0L);
        c.eq(NativeRuntime.tick(0L, 0f, null), NvRuntimeAbi.STATUS_INVALID_ARG, "null handle");
        c.eq(NativeRuntime.lastError(0L), "", "null handle has no error");
    }

    static String onlyText(Fixtures.Scene scene) {
        final SceneReader s = scene.acquire();
        final TableReader text = s.findTable(NvTables.Text.KEY);
        final String out = text == null || text.rowCount() == 0 ? null : s.text(text, 0, NvTables.Text.TEXT);
        scene.release();
        return out;
    }

    static int epoch(Fixtures.Scene scene) {
        final int e = scene.acquire().sceneEpoch();
        scene.release();
        return e;
    }

    static void hotReload(Expect c, Path v1, Path v2, Path bad) {
        final long h = NativeRuntime.create(3, 400f, 400f, 1f);
        final Fixtures.Scene scene = new Fixtures.Scene(h);
        final int e0 = epoch(scene);
        c.eq(NativeRuntime.attachApp(h, v1.toString(), false), 0, "attach v1 (runtime load_app_module)");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick v1");
        c.eq(onlyText(scene), "generation one", "v1 renders");
        final int e1 = epoch(scene);
        c.eq(e1, e0 + 1, "attaching an app starts a new epoch");
        c.eq(NativeRuntime.attachApp(h, v2.toString(), true), 0, "hot reload v2 (carry state)");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick v2");
        c.eq(onlyText(scene), "generation two", "v2 replaces v1");
        final int e2 = epoch(scene);
        c.eq(e2, e1 + 1, "a hot reload starts a new epoch");
        c.that(NativeRuntime.attachApp(h, bad.toString(), false) == NvRuntimeAbi.STATUS_UNSUPPORTED, "null surface interface rejected");
        c.that(NativeRuntime.attachApp(h, "/nonexistent/libn\u00f6pe.so", false) == NvRuntimeAbi.STATUS_IO
                && NativeRuntime.lastError(h).contains("/nonexistent/libn\u00f6pe.so"), "missing library, non-ASCII error survives JNI: " + NativeRuntime.lastError(h));
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick after failed reloads");
        c.eq(onlyText(scene), "generation two", "failed reloads keep the running app");
        c.eq(epoch(scene), e2, "failed reloads keep the epoch");

        // Pairing replaces a running app atomically; an invalid URI keeps it.
        c.eq(NativeRuntime.pairConnect(h, "not-a-url", "t"), NvRuntimeAbi.STATUS_INVALID_ARG, "invalid pairing URI rejected");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick after the rejected pairing");
        c.eq(onlyText(scene), "generation two", "a rejected pairing keeps the running app");
        c.eq(NativeRuntime.pairConnect(h, "ws://127.0.0.1:9/nativeview-wire", "t"), 0, "pairing replaces the running app");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick while pairing");
        final int e3 = epoch(scene);
        c.eq(e3, e2 + 1, "pairing starts a new epoch");
        c.eq(onlyText(scene), null, "the app's scene is gone with the app");
        c.eq(NativeRuntime.pairDisconnect(h), 0, "disconnect");
        c.eq(epoch(scene), e3 + 1, "disconnecting starts a new epoch");

        c.eq(NativeRuntime.attachApp(h, v1.toString(), false), 0, "attach v1 again");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick v1 again");
        c.eq(NativeRuntime.detachApp(h), 0, "detach");
        c.eq(NativeRuntime.tick(h, 0f, null), 0, "tick detached");
        final SceneReader s = scene.acquire();
        c.eq(s.sceneEpoch(), e3 + 3, "detaching starts a new epoch");
        c.that(s.findTable(NvTables.Text.KEY) == null || s.findTable(NvTables.Text.KEY).rowCount() == 0, "detached scene is empty");
        scene.release();
        NativeRuntime.destroy(h);
    }

    /**
     * Calls made from inside {@code onFrame} (listeners firing while a host mutates its UI) never
     * touch the acquired scene: sends / scrolls are deferred past {@code releaseScene}, structural
     * calls throw, {@code close} is deferred, and the reader is detached afterwards.
     */
    static void reentrancy(Expect c, Fixtures fx, RuntimeSurface surface) throws Exception {
        final SceneReader[] seen = new SceneReader[1];
        final long[] statuses = new long[3];
        final boolean[] threw = new boolean[1];
        final int[] renders = new int[1];
        surface.setFrameConsumer((s, sf) -> {
            seen[0] = s;
            statuses[0] = sf.send(r -> r.focus(fx.id("input"), 2L));
            statuses[1] = sf.scrollTo(fx.id("scroll"), 0f, 10f) + sf.scrollTo(fx.id("scroll"), 0f, 25f);
            statuses[2] = sf.pressHit(1f, 1f);
            try {
                sf.setViewport(10f, 10f, 1f);
            } catch (IllegalStateException e) {
                threw[0] = true;
            }
            if (renders[0]++ == 0) c.that(!sf.render(), "render inside onFrame only schedules");
        });
        c.eq(surface.setViewport(320f, 600f, 1f), 0, "viewport for re-entrancy");
        c.that(surface.render(), "frame delivered");
        c.that(statuses[0] == 0 && statuses[1] == 0, "in-frame send / scroll deferred");
        c.that(statuses[2] == io.github.nativeview.host.FrameHost.PRESS_HIT_UNKNOWN, "in-frame press hit is unknown, not 'nothing hit'");
        c.that(threw[0], "structural call inside onFrame throws");
        c.eq(seen[0].nodeCapacity(), 0, "reader detached after the frame");
        final int scroll = fx.id("scroll");
        c.eq(Math.round(surface.readScene(s -> s.scrollY(scroll))), 25, "the last place told inside a frame counts");
        surface.setFrameConsumer(null);
        c.eq(surface.scrollTo(fx.id("scroll"), 0f, 12f) + surface.scrollTo(fx.id("scroll"), 0f, 12f), 0, "told twice");
        surface.render();
        c.eq(Math.round(surface.readScene(s -> s.scrollY(scroll))), 12, "a place that is told twice is the same place");
        c.that(surface.hasScrolledTo(scroll, 0f, 12f), "a frame with that place repeats what the view told");
        c.that(!surface.hasScrolledTo(scroll, 0f, 12.5f) && !surface.hasScrolledTo(scroll, 1f, 12f), "any other place is news");
        c.that(!surface.hasScrolledTo(fx.id("title"), 0f, 12f), "another node has told nothing");
        c.eq(surface.scrollTo(scroll, 0f, 10_000f), 0, "further than the content goes");
        c.that(!surface.hasScrolledTo(scroll, 0f, 10_000f), "the runtime has not gone there");
        final float end = surface.readScene(s -> s.scrollY(scroll));
        surface.render();
        c.that(surface.hasScrolledTo(scroll, 0f, surface.readScene(s -> s.scrollY(scroll))), "but as far as it can, from " + end);
        c.eq(surface.scrollTo(scroll, 0f, Float.NaN), NvRuntimeAbi.STATUS_INVALID_ARG, "no place at all");
        c.that(!surface.hasScrolledTo(scroll, 0f, Float.NaN), "and it is still where it was");
        surface.scrollTo(scroll, 0f, 0f);
        surface.render();
        c.eq(Math.round(surface.readScene(s -> s.scrollY(scroll))), 0, "back at the start, which a frame leaves out");
        c.eq(surface.scrollTo(fx.id("title"), 0f, 10f), NvRuntimeAbi.STATUS_NOT_FOUND, "non-scroll node");
        c.throwsAny(() -> seen[0].x(1), "detached reader refuses reads");
        final RuntimeSurface closing = new RuntimeSurface(10, 100f, 100f, 1f, Runnable::run);
        final ByteBuffer f1 = fx.frame("showcase_1.nv02");
        c.eq(closing.submitFrame(f1, f1.remaining()), 0, "submit before in-frame close");
        closing.setFrameConsumer((s, sf) -> sf.close());
        c.that(closing.render(), "frame with in-frame close");
        c.eq(closing.handle(), 0L, "close deferred to after the frame");
        c.that(!closing.render(), "closed surface renders nothing");
    }

    /** `RuntimeSurface`: frames reach the consumer once per change, resources only inside it. */
    static void surface(Expect c, Fixtures fx) throws Exception {
        final List<String> titles = new ArrayList<>();
        final long[] logoLen = {-1L};
        try (RuntimeSurface surface = new RuntimeSurface(9, 360f, 800f, 1f, Runnable::run)) {
            surface.setFrameConsumer((s, sf) -> {
                titles.add(str(s, NvTables.Text.KEY, fx.id("title"), NvTables.Text.TEXT));
                final ByteBuffer logo = sf.resource(fx.id("logo_res"));
                logoLen[0] = logo == null || !sf.resourceKind().equals(ImageSource.KIND) ? -1L : logo.capacity();
            });
            final ByteBuffer f1 = fx.frame("showcase_1.nv02");
            c.eq(surface.submitFrame(f1, f1.remaining()), 0, "surface submit");
            c.that(surface.render(), "first frame delivered");
            c.that(!surface.render(), "unchanged scene is not redelivered");
            c.eq(titles, List.of("Hello NV"), "consumer saw the title once");
            c.that(logoLen[0] > 0, "resources readable inside the consumer");
            c.that(surface.resource(fx.id("logo_res")) == null, "resources unreadable outside the consumer");
            c.eq(surface.setViewport(300f, 600f, 1f), 0, "surface viewport");
            c.that(surface.render(), "viewport change redelivers");
            c.eq(surface.send(r -> r.press(fx.id("button"), 1L, 1f, 1f)), 0, "send");
            c.that(surface.pressHit(-1f, -1f) == 0, "surface hit test");
            reentrancy(c, fx, surface);
        }
    }
}
