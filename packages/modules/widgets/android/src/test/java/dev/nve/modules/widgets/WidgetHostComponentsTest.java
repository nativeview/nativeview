package dev.nve.modules.widgets;

import static org.junit.Assert.*;

import android.app.Activity;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;
import dev.nve.host.PackedSceneBuilder;
import dev.nve.host.PackedTable;
import dev.nve.host.WireCodec;
import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;
import java.io.File;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.After;
import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.Shadows;
import org.robolectric.android.controller.ActivityController;
import org.robolectric.annotation.Config;

@RunWith(RobolectricTestRunner.class)
public final class WidgetHostComponentsTest {

    private FakeBackend backend;

    @Before
    public void setUp() {
        backend = new FakeBackend();
        NveWidgetsNativeBridge.setBackend(backend);
        NveWidgetConfigStore.clearRegisteredProviders();
        NveWidgetActionReceiver.setBackgroundExecutor(Runnable::run);
    }

    @After
    public void tearDown() {
        NveWidgetsNativeBridge.setBackend(null);
        NveWidgetActionReceiver.setHttpTransport(null);
        NveWidgetConfigStore.clearRegisteredProviders();
    }

    @Test
    @Config(sdk = 34)
    public void actionReceiverHonorsExtraCheckedBeforeBakedTargetValue() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final Intent intent = new Intent(ctx, NveWidgetActionReceiver.class);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_ID, 42L);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_SCHEMA_HASH, 99L);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_FLAGS, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_PAYLOAD, new byte[] {1});
        // Baked target = true, but OS CompoundButton delivered EXTRA_CHECKED = false!
        intent.putExtra(NveWidgetActionReceiver.EXTRA_TARGET_VALUE, true);
        intent.putExtra(RemoteViews.EXTRA_CHECKED, false);

        assertEquals(Boolean.FALSE, NveWidgetActionReceiver.resolveToggleValue(
                intent, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL));

        new NveWidgetActionReceiver().onReceive(ctx, intent);
        assertNotNull(backend.lastActionRequest.get());
        assertEquals(Boolean.FALSE, backend.lastActionRequest.get().toggleValue);

        // Without EXTRA_CHECKED (API 24-30 compat click), falls back to baked EXTRA_TARGET_VALUE = true.
        intent.removeExtra(RemoteViews.EXTRA_CHECKED);
        assertEquals(Boolean.TRUE, NveWidgetActionReceiver.resolveToggleValue(
                intent, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL));
        new NveWidgetActionReceiver().onReceive(ctx, intent);
        assertEquals(Boolean.TRUE, backend.lastActionRequest.get().toggleValue);
    }

    @Test
    @Config(sdk = 34)
    public void actionReceiverPerformHttpCommitsAndRollsBackCleanly() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final WidgetTypes.OpId opId = new WidgetTypes.OpId(555L, 1, 9);
        backend.nextActionResult = WidgetTypes.WidgetActionResult.performHttp(
                opId, "todos", "POST", "/rpc/complete", "application/cbor", new byte[] {0x01}, true);

        // 1. Failure HTTP 500 -> completeHttpAction receives status 500 -> rollback path!
        NveWidgetActionReceiver.setHttpTransport((base, method, path, ct, body) ->
                new NveWidgetActionReceiver.HttpResponse(500, WidgetTypes.HttpCompletionErrorKind.NONE, new byte[] {0x7F}));

        final Intent intent = new Intent(ctx, NveWidgetActionReceiver.class);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_ID, 77L);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_SCHEMA_HASH, 88L);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_ACTION_FLAGS, 0);
        intent.putExtra(NveWidgetActionReceiver.EXTRA_PAYLOAD, new byte[0]);

        new NveWidgetActionReceiver().onReceive(ctx, intent);
        final WidgetTypes.HttpActionCompletion failComp = backend.lastHttpCompletion.get();
        assertNotNull(failComp);
        assertEquals(opId, failComp.opId);
        assertEquals(500, failComp.httpStatus);
        assertEquals("todos", failComp.reloadKind);

        // 2. Network timeout -> errKind == TIMEOUT!
        NveWidgetActionReceiver.setHttpTransport((base, method, path, ct, body) ->
                new NveWidgetActionReceiver.HttpResponse(0, WidgetTypes.HttpCompletionErrorKind.TIMEOUT, new byte[0]));
        new NveWidgetActionReceiver().onReceive(ctx, intent);
        assertEquals(WidgetTypes.HttpCompletionErrorKind.TIMEOUT, backend.lastHttpCompletion.get().errKind);
    }

    @Test
    @Config(sdk = 24)
    public void configureActivitySavesSelectionAndHandlesCancel() {
        final Context ctx = RuntimeEnvironment.getApplication();
        backend.configOptions = Arrays.asList(
                new WidgetTypes.WidgetConfigOption("inbox", "Inbox", "All tasks"),
                new WidgetTypes.WidgetConfigOption("work", "Work", "Sprint items"));

        // 1. Save flow
        final Intent launch = new Intent(ctx, NveWidgetConfigureActivity.class);
        launch.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, 301);
        launch.putExtra(NveWidgetConfigureActivity.EXTRA_WIDGET_KIND, "todos");
        final ActivityController<NveWidgetConfigureActivity> saveCtrl =
                Robolectric.buildActivity(NveWidgetConfigureActivity.class, launch).create().start().resume();
        final NveWidgetConfigureActivity saveAct = saveCtrl.get();
        assertEquals(2, saveAct.loadedOptions().size());
        saveAct.selectOption(saveAct.loadedOptions().get(1));

        assertEquals("work", NveWidgetConfigStore.loadConfigId(ctx, 301));
        assertEquals(Activity.RESULT_OK, Shadows.shadowOf(saveAct).getResultCode());
        assertEquals(301, Shadows.shadowOf(saveAct).getResultIntent().getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, -1));
        assertTrue(saveAct.isFinishing());

        // 2. Cancel flow leaves storage untouched
        final Intent cancelLaunch = new Intent(ctx, NveWidgetConfigureActivity.class);
        cancelLaunch.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, 302);
        cancelLaunch.putExtra(NveWidgetConfigureActivity.EXTRA_WIDGET_KIND, "todos");
        final NveWidgetConfigureActivity cancelAct =
                Robolectric.buildActivity(NveWidgetConfigureActivity.class, cancelLaunch).create().get();
        cancelAct.cancelConfiguration();
        assertNull(NveWidgetConfigStore.loadConfigId(ctx, 302));
        assertEquals(Activity.RESULT_CANCELED, Shadows.shadowOf(cancelAct).getResultCode());
        assertTrue(cancelAct.isFinishing());
    }

    @Test
    @Config(sdk = 34)
    public void schedulerSchedulesReplacesAndCancelsJobs() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ComponentName comp = new ComponentName(ctx, NveAppWidgetProvider.class);
        final WidgetTypes.WidgetTimelineMeta meta = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1700000300L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.afterEpochS(1700000600L));

        assertTrue(NveWidgetScheduler.scheduleForTimeline(ctx, 501, "todos", comp, meta, 1700000000L));
        assertTrue(NveWidgetScheduler.isJobScheduled(ctx, 501));

        // Policy NEVER with no future entries cancels existing job.
        final WidgetTypes.WidgetTimelineMeta neverMeta = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1699999000L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.never());
        assertFalse(NveWidgetScheduler.scheduleForTimeline(ctx, 501, "todos", comp, neverMeta, 1700000000L));
        assertFalse(NveWidgetScheduler.isJobScheduled(ctx, 501));
    }

    public static final class TestTodosWidgetProvider extends NveAppWidgetProvider {
        @Override
        protected String widgetKind(Context context, int appWidgetId) {
            return "todos";
        }

        @Override
        protected long currentEpochS() {
            return 1700000000L;
        }
    }

    @Test
    @Config(sdk = 34)
    public void appWidgetProviderRendersSchedulesAndCleansUpOnDelete() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final AppWidgetManager mgr = AppWidgetManager.getInstance(ctx);
        final int widgetId = Shadows.shadowOf(mgr).createWidget(TestTodosWidgetProvider.class, R.layout.nve_w_root_col);
        final TestTodosWidgetProvider provider = new TestTodosWidgetProvider();

        NveWidgetConfigStore.saveConfigId(ctx, widgetId, "work");
        provider.onUpdate(ctx, mgr, new int[] {widgetId});

        assertNotNull(backend.configuredContainerDir.get());
        assertTrue(backend.configuredContainerDir.get().endsWith(File.separator + "nve-widgets"));
        assertTrue(backend.batchBeginCount.get() >= 1);
        assertEquals(backend.batchBeginCount.get(), backend.batchEndCount.get());
        assertTrue(NveWidgetScheduler.isJobScheduled(ctx, widgetId));
        assertNotNull(Shadows.shadowOf(mgr).getViewFor(widgetId));

        // Deleting cancels job & removes config.
        provider.onDeleted(ctx, new int[] {widgetId});
        assertFalse(NveWidgetScheduler.isJobScheduled(ctx, widgetId));
        assertNull(NveWidgetConfigStore.loadConfigId(ctx, widgetId));
    }

    @Test
    @Config(sdk = 24)
    public void widgetsHostProvidesContainerDirColdProcessDiscoveryAndUnsupportedLiveActivities() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ComponentName comp = new ComponentName(ctx, TestTodosWidgetProvider.class);
        NveWidgetConfigStore.registerProvider(ctx, comp, "todos");
        // Simulate process death: clear in-memory map and confirm discovery still finds persisted provider.
        NveWidgetConfigStore.clearRegisteredProviders();
        assertEquals("todos", NveWidgetConfigStore.discoverProviders(ctx).get(comp));

        final NveWidgetsHost host = new NveWidgetsHost(ctx);
        final String dir = host.sharedContainerDir(0L);
        assertTrue(dir.endsWith(File.separator + "nve-widgets"));
        assertTrue(new File(dir).isDirectory());

        // Live Activities honestly throw DirectException(UNSUPPORTED).
        for (Runnable call : Arrays.<Runnable>asList(
                () -> host.startLiveActivity(0L, new byte[0]),
                () -> host.updateLiveActivity(0L, new byte[0]),
                () -> host.endLiveActivity(0L, new byte[0]))) {
            try {
                call.run();
                fail("expected DirectException(UNSUPPORTED)");
            } catch (WireCodec.DirectException e) {
                assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode());
            }
        }
    }

    @Test
    @Config(sdk = 34)
    public void schedulerPreventsSpinLoopAndOverflowAndHttpExecutesOverLoopback() throws Exception {
        // Past AFTER_EPOCH_S enforces >= 60s backoff (no 1 Hz spin loop).
        final WidgetTypes.WidgetTimelineMeta pastAfter = new WidgetTypes.WidgetTimelineMeta(
                Collections.emptyList(), WidgetTypes.WidgetReloadPolicy.afterEpochS(1699999000L));
        assertEquals(1700000060L, NveWidgetScheduler.computeNextStepEpochS(pastAfter, 1700000000L));
        // Earlier AFTER_EPOCH_S beats later timeline entry.
        final WidgetTypes.WidgetTimelineMeta earlyAfter = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1700000900L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.afterEpochS(1700000300L));
        assertEquals(1700000300L, NveWidgetScheduler.computeNextStepEpochS(earlyAfter, 1700000000L));
        // Saturating delay avoids long overflow.
        assertEquals(NveWidgetScheduler.MAX_DELAY_MS,
                NveWidgetScheduler.saturatingDelayMs(Long.MAX_VALUE, 1700000000L));

        // Real HttpURLConnection loopback test (200 OK & 401 -> AUTH) over pure java.net.ServerSocket.
        try (java.net.ServerSocket server = new java.net.ServerSocket(0, 8, java.net.InetAddress.getByName("127.0.0.1"))) {
            final Thread loopThread = new Thread(() -> {
                while (!server.isClosed()) {
                    try (java.net.Socket sock = server.accept()) {
                        final java.io.BufferedReader br = new java.io.BufferedReader(
                                new java.io.InputStreamReader(sock.getInputStream(), java.nio.charset.StandardCharsets.US_ASCII));
                        final String reqLine = br.readLine();
                        String hdr;
                        int contentLen = 0;
                        while ((hdr = br.readLine()) != null && !hdr.isEmpty()) {
                            if (hdr.toLowerCase(java.util.Locale.ROOT).startsWith("content-length:")) {
                                contentLen = Integer.parseInt(hdr.substring(15).trim());
                            }
                        }
                        for (int i = 0; i < contentLen; i++) br.read();
                        final java.io.OutputStream os = sock.getOutputStream();
                        if (reqLine != null && reqLine.contains(" /ok ")) {
                            os.write(("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
                                    .getBytes(java.nio.charset.StandardCharsets.US_ASCII));
                        } else {
                            os.write(("HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                    .getBytes(java.nio.charset.StandardCharsets.US_ASCII));
                        }
                        os.flush();
                    } catch (java.io.IOException ignored) {
                        break;
                    }
                }
            }, "nve-loopback-http-test");
            loopThread.setDaemon(true);
            loopThread.start();
            final String base = "http://127.0.0.1:" + server.getLocalPort();
            final NveWidgetActionReceiver.HttpResponse ok = NveWidgetActionReceiver.executeUrlConnection(
                    base, "POST", "/ok", "application/cbor", new byte[] {1, 2});
            assertEquals(200, ok.statusCode);
            assertEquals(WidgetTypes.HttpCompletionErrorKind.NONE, ok.errorKind);
            assertArrayEquals("hello".getBytes(java.nio.charset.StandardCharsets.UTF_8), ok.body);

            final NveWidgetActionReceiver.HttpResponse auth = NveWidgetActionReceiver.executeUrlConnection(
                    base, "POST", "/auth", "application/cbor", new byte[0]);
            assertEquals(401, auth.statusCode);
            assertEquals(WidgetTypes.HttpCompletionErrorKind.AUTH, auth.errorKind);
        }
    }

    private static final class FakeBackend implements NveWidgetsNativeBridge.Backend {
        final AtomicReference<String> configuredContainerDir = new AtomicReference<>();
        final AtomicReference<WidgetTypes.WidgetActionRequest> lastActionRequest = new AtomicReference<>();
        final AtomicReference<WidgetTypes.HttpActionCompletion> lastHttpCompletion = new AtomicReference<>();
        final AtomicInteger batchBeginCount = new AtomicInteger();
        final AtomicInteger batchEndCount = new AtomicInteger();

        WidgetTypes.WidgetActionResult nextActionResult = WidgetTypes.WidgetActionResult.completed("todos");
        List<WidgetTypes.WidgetConfigOption> configOptions = Collections.emptyList();

        @Override
        public int configureContainer(String containerDir) {
            configuredContainerDir.set(containerDir);
            return NveRuntimeAbi.STATUS_OK;
        }

        @Override
        public byte[] getTimeline(String kind, int family, byte[] config, int[] outStatus) {
            outStatus[0] = NveRuntimeAbi.STATUS_OK;
            final WidgetTypes.WidgetTimelineMeta meta = new WidgetTypes.WidgetTimelineMeta(
                    Arrays.asList(
                            new WidgetTypes.WidgetTimelineEntry(1700000000L, 1f, new byte[0]),
                            new WidgetTypes.WidgetTimelineEntry(1700000300L, 1f, new byte[0])),
                    WidgetTypes.WidgetReloadPolicy.atEnd());
            return WidgetWireCodec.encodeTimelineMeta(meta);
        }

        @Override
        public byte[] dispatchAction(byte[] reqBytes, int[] outStatus) {
            lastActionRequest.set(WidgetWireCodec.decodeActionRequest(reqBytes));
            outStatus[0] = NveRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeActionResult(nextActionResult);
        }

        @Override
        public byte[] completeHttpAction(byte[] respBytes, int[] outStatus) {
            final WidgetTypes.HttpActionCompletion comp = WidgetWireCodec.decodeHttpActionCompletion(respBytes);
            lastHttpCompletion.set(comp);
            outStatus[0] = NveRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeActionResult(WidgetTypes.WidgetActionResult.completed(comp.reloadKind));
        }

        @Override
        public byte[] listConfigOptions(String kind, String query, int[] outStatus) {
            outStatus[0] = NveRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeConfigOptions(configOptions);
        }

        @Override
        public long batchBegin(String kind, int family, byte[] config, int[] outStatus) {
            batchBeginCount.incrementAndGet();
            outStatus[0] = NveRuntimeAbi.STATUS_OK;
            return 1L;
        }

        @Override
        public int batchRender(
                long batchHandle, long effectiveEpochS, byte[] stateBytes, long[] header, ByteBuffer[] slabs) {
            final PackedSceneBuilder b = new PackedSceneBuilder(4, 1L, 1);
            b.node(2, 1, 0f, 0f, 120f, 30f);
            final PackedTable text = b.table(NveTables.Text.KEY, 0, NveTables.Text.WORDS, false);
            text.set(2, NveTables.Text.TEXT, "Rendered Widget");
            final long[] builtH = b.header();
            final ByteBuffer[] builtS = b.slabs();
            System.arraycopy(builtH, 0, header, 0, builtH.length);
            System.arraycopy(builtS, 0, slabs, 0, builtS.length);
            return NveRuntimeAbi.STATUS_OK;
        }

        @Override
        public byte[] batchResourcePayload(long batchHandle, int resourceId, long[] outKind, int[] outStatus) {
            outStatus[0] = NveRuntimeAbi.STATUS_NOT_FOUND;
            return null;
        }

        @Override
        public void batchEnd(long batchHandle) {
            batchEndCount.incrementAndGet();
        }
    }
}
