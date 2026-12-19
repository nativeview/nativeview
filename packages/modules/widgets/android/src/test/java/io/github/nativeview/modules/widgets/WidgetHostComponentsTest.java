package io.github.nativeview.modules.widgets;

import static org.junit.Assert.*;

import android.app.Activity;
import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;
import io.github.nativeview.host.PackedSceneBuilder;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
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
        NvWidgetsNativeBridge.setBackend(backend);
        NvWidgetConfigStore.clearRegisteredProviders();
        NvWidgetActionReceiver.setBackgroundExecutor(Runnable::run);
    }

    @After
    public void tearDown() {
        NvWidgetsNativeBridge.setBackend(null);
        NvWidgetActionReceiver.setHttpTransport(null);
        NvWidgetConfigStore.clearRegisteredProviders();
    }

    @Test
    @Config(sdk = 34)
    public void actionReceiverHonorsExtraCheckedBeforeBakedTargetValue() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final Intent intent = new Intent(ctx, NvWidgetActionReceiver.class);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_ID, 42L);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_SCHEMA_HASH, 99L);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_FLAGS, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_PAYLOAD, new byte[] {1});
        // Baked target = true, but OS CompoundButton delivered EXTRA_CHECKED = false!
        intent.putExtra(NvWidgetActionReceiver.EXTRA_TARGET_VALUE, true);
        intent.putExtra(RemoteViews.EXTRA_CHECKED, false);

        assertEquals(Boolean.FALSE, NvWidgetActionReceiver.resolveToggleValue(
                intent, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL));

        new NvWidgetActionReceiver().onReceive(ctx, intent);
        assertNotNull(backend.lastActionRequest.get());
        assertEquals(Boolean.FALSE, backend.lastActionRequest.get().toggleValue);

        // Without EXTRA_CHECKED (API 24-30 compat click), falls back to baked EXTRA_TARGET_VALUE = true.
        intent.removeExtra(RemoteViews.EXTRA_CHECKED);
        assertEquals(Boolean.TRUE, NvWidgetActionReceiver.resolveToggleValue(
                intent, WidgetTypes.WIDGET_ACTION_TAKES_TOGGLE_BOOL));
        new NvWidgetActionReceiver().onReceive(ctx, intent);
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
        NvWidgetActionReceiver.setHttpTransport((base, method, path, ct, body) ->
                new NvWidgetActionReceiver.HttpResponse(500, WidgetTypes.HttpCompletionErrorKind.NONE, new byte[] {0x7F}));

        final Intent intent = new Intent(ctx, NvWidgetActionReceiver.class);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_ID, 77L);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_SCHEMA_HASH, 88L);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_ACTION_FLAGS, 0);
        intent.putExtra(NvWidgetActionReceiver.EXTRA_PAYLOAD, new byte[0]);

        new NvWidgetActionReceiver().onReceive(ctx, intent);
        final WidgetTypes.HttpActionCompletion failComp = backend.lastHttpCompletion.get();
        assertNotNull(failComp);
        assertEquals(opId, failComp.opId);
        assertEquals(500, failComp.httpStatus);
        assertEquals("todos", failComp.reloadKind);

        // 2. Network timeout -> errKind == TIMEOUT!
        NvWidgetActionReceiver.setHttpTransport((base, method, path, ct, body) ->
                new NvWidgetActionReceiver.HttpResponse(0, WidgetTypes.HttpCompletionErrorKind.TIMEOUT, new byte[0]));
        new NvWidgetActionReceiver().onReceive(ctx, intent);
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
        final Intent launch = new Intent(ctx, NvWidgetConfigureActivity.class);
        launch.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, 301);
        launch.putExtra(NvWidgetConfigureActivity.EXTRA_WIDGET_KIND, "todos");
        final ActivityController<NvWidgetConfigureActivity> saveCtrl =
                Robolectric.buildActivity(NvWidgetConfigureActivity.class, launch).create().start().resume();
        final NvWidgetConfigureActivity saveAct = saveCtrl.get();
        assertEquals(2, saveAct.loadedOptions().size());
        saveAct.selectOption(saveAct.loadedOptions().get(1));

        assertEquals("work", NvWidgetConfigStore.loadConfigId(ctx, 301));
        assertEquals(Activity.RESULT_OK, Shadows.shadowOf(saveAct).getResultCode());
        assertEquals(301, Shadows.shadowOf(saveAct).getResultIntent().getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, -1));
        assertTrue(saveAct.isFinishing());

        // 2. Cancel flow leaves storage untouched
        final Intent cancelLaunch = new Intent(ctx, NvWidgetConfigureActivity.class);
        cancelLaunch.putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, 302);
        cancelLaunch.putExtra(NvWidgetConfigureActivity.EXTRA_WIDGET_KIND, "todos");
        final NvWidgetConfigureActivity cancelAct =
                Robolectric.buildActivity(NvWidgetConfigureActivity.class, cancelLaunch).create().get();
        cancelAct.cancelConfiguration();
        assertNull(NvWidgetConfigStore.loadConfigId(ctx, 302));
        assertEquals(Activity.RESULT_CANCELED, Shadows.shadowOf(cancelAct).getResultCode());
        assertTrue(cancelAct.isFinishing());
    }

    @Test
    @Config(sdk = 34)
    public void schedulerSchedulesReplacesAndCancelsJobs() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ComponentName comp = new ComponentName(ctx, NvAppWidgetProvider.class);
        final WidgetTypes.WidgetTimelineMeta meta = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1700000300L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.afterEpochS(1700000600L));

        assertTrue(NvWidgetScheduler.scheduleForTimeline(ctx, 501, "todos", comp, meta, 1700000000L));
        assertTrue(NvWidgetScheduler.isJobScheduled(ctx, 501));

        // Policy NEVER with no future entries cancels existing job.
        final WidgetTypes.WidgetTimelineMeta neverMeta = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1699999000L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.never());
        assertFalse(NvWidgetScheduler.scheduleForTimeline(ctx, 501, "todos", comp, neverMeta, 1700000000L));
        assertFalse(NvWidgetScheduler.isJobScheduled(ctx, 501));
    }

    public static final class TestTodosWidgetProvider extends NvAppWidgetProvider {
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
        final int widgetId = Shadows.shadowOf(mgr).createWidget(TestTodosWidgetProvider.class, R.layout.nv_w_root_col);
        final TestTodosWidgetProvider provider = new TestTodosWidgetProvider();

        NvWidgetConfigStore.saveConfigId(ctx, widgetId, "work");
        provider.onUpdate(ctx, mgr, new int[] {widgetId});

        assertNotNull(backend.configuredContainerDir.get());
        assertTrue(backend.configuredContainerDir.get().endsWith(File.separator + "nativeview-widgets"));
        assertTrue(backend.batchBeginCount.get() >= 1);
        assertEquals(backend.batchBeginCount.get(), backend.batchEndCount.get());
        assertTrue(NvWidgetScheduler.isJobScheduled(ctx, widgetId));
        assertNotNull(Shadows.shadowOf(mgr).getViewFor(widgetId));

        // Deleting cancels job & removes config.
        provider.onDeleted(ctx, new int[] {widgetId});
        assertFalse(NvWidgetScheduler.isJobScheduled(ctx, widgetId));
        assertNull(NvWidgetConfigStore.loadConfigId(ctx, widgetId));
    }

    @Test
    @Config(sdk = 24)
    public void widgetsHostProvidesContainerDirColdProcessDiscoveryAndLiveActivityLifecycle() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final ComponentName comp = new ComponentName(ctx, TestTodosWidgetProvider.class);
        NvWidgetConfigStore.registerProvider(ctx, comp, "todos");
        // Simulate process death: clear in-memory map and confirm discovery still finds persisted provider.
        NvWidgetConfigStore.clearRegisteredProviders();
        assertEquals("todos", NvWidgetConfigStore.discoverProviders(ctx).get(comp));

        final NvWidgetsHost host = new NvWidgetsHost(ctx);
        final String dir = host.sharedContainerDir(0L);
        assertTrue(dir.endsWith(File.separator + "nativeview-widgets"));
        assertTrue(new File(dir).isDirectory());

        // Start, update, and immediately end a Live Activity over wire bytes on API 24 fallback.
        final WidgetTypes.LiveActivitySummary summary = new WidgetTypes.LiveActivitySummary(
                "Delivery", "2 stops away", "5m", 0.5f, 0x2563EBFF, Collections.emptyList());
        final String activityId = host.startLiveActivity(
                0L,
                WidgetWireCodec.encodeLiveActivityStartRequest(new WidgetTypes.LiveActivityStartRequest(
                        "delivery", "order-42", 1L, new byte[] {1, 2}, null, 80.0, summary)));
        assertEquals("delivery:order-42", activityId);
        assertTrue(host.liveUpdateManager().isActive(activityId));

        host.updateLiveActivity(
                0L,
                WidgetWireCodec.encodeLiveActivityUpdateRequest(new WidgetTypes.LiveActivityUpdateRequest(
                        activityId, 2L, new byte[] {1, 2, 3}, null, 90.0,
                        new WidgetTypes.LiveActivitySummary(
                                "Delivery", "Arriving now", "1m", 0.9f, 0x2563EBFF, Collections.emptyList()))));
        assertTrue(host.liveUpdateManager().isActive(activityId));

        host.endLiveActivity(
                0L,
                WidgetWireCodec.encodeLiveActivityEndRequest(new WidgetTypes.LiveActivityEndRequest(
                        activityId, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null)));
        assertFalse(host.liveUpdateManager().isActive(activityId));

        // Malformed wire bytes fail with CODEC error.
        try {
            host.startLiveActivity(0L, new byte[0]);
            fail("expected DirectException(CODEC)");
        } catch (DirectException e) {
            assertEquals(WireCodec.ModStatus.CODEC.code, e.statusCode());
        }
    }

    @Test
    @Config(sdk = 34)
    public void widgetsHostNativeCallbacksMapSecurityExceptionToPermissionDenied() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final AtomicInteger failMode = new AtomicInteger(1); // 1 = throw SecurityException on notify
        final NvLiveUpdateManager.NotificationSink sink = new NvLiveUpdateManager.NotificationSink() {
            @Override
            public void ensureChannel(String channelId, String name, String description, int importance) {}

            @Override
            public void notify(
                    int notificationId,
                    android.app.Notification notification,
                    NvLiveUpdateManager.BuiltLiveUpdate built) {
                if (failMode.get() != 0) {
                    throw new SecurityException("missing POST_NOTIFICATIONS");
                }
            }

            @Override
            public void cancel(int notificationId) {
                if (failMode.get() != 0) {
                    throw new SecurityException("cancel denied");
                }
            }
        };
        final NvLiveUpdateManager mgr = new NvLiveUpdateManager(
                ctx, sink, NvLiveUpdateManager.NOOP_API36_ADAPTER, () -> 1_700_000_000_000L, 34);
        NvWidgetsHost.setRegisteredHostForTest(new NvWidgetsHost(ctx, mgr));
        try {
            final byte[] startWire = WidgetWireCodec.encodeLiveActivityStartRequest(
                    new WidgetTypes.LiveActivityStartRequest("delivery", "perm", 1L, new byte[0], null, 50.0, null));
            final int[] status = new int[1];
            final String err = NvWidgetsHost.startLiveActivityFromNative(0L, startWire, status);
            assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, status[0]);
            assertEquals("missing POST_NOTIFICATIONS", err);
            assertFalse("failed start must not leak active record", mgr.isActive("delivery:perm"));

            // Allow start to succeed, then deny update and end.
            failMode.set(0);
            final String id = NvWidgetsHost.startLiveActivityFromNative(0L, startWire, status);
            assertEquals(WireCodec.ModStatus.OK.code, status[0]);
            assertEquals("delivery:perm", id);

            failMode.set(1);
            final byte[] updateWire = WidgetWireCodec.encodeLiveActivityUpdateRequest(
                    new WidgetTypes.LiveActivityUpdateRequest(id, 2L, new byte[0], null, 60.0, null));
            assertEquals(
                    WireCodec.ModStatus.PERMISSION_DENIED.code,
                    NvWidgetsHost.updateLiveActivityFromNative(0L, updateWire));

            final byte[] endWire = WidgetWireCodec.encodeLiveActivityEndRequest(
                    new WidgetTypes.LiveActivityEndRequest(
                            id, 3L, new byte[0], WidgetTypes.LiveActivityDismissalPolicy.IMMEDIATE, null, null));
            assertEquals(
                    WireCodec.ModStatus.PERMISSION_DENIED.code,
                    NvWidgetsHost.endLiveActivityFromNative(0L, endWire));
        } finally {
            NvWidgetsHost.setRegisteredHostForTest(null);
        }
    }

    @Test
    @Config(sdk = 34)
    public void schedulerPreventsSpinLoopAndOverflowAndHttpExecutesOverLoopback() throws Exception {
        // Past AFTER_EPOCH_S enforces >= 60s backoff (no 1 Hz spin loop).
        final WidgetTypes.WidgetTimelineMeta pastAfter = new WidgetTypes.WidgetTimelineMeta(
                Collections.emptyList(), WidgetTypes.WidgetReloadPolicy.afterEpochS(1699999000L));
        assertEquals(1700000060L, NvWidgetScheduler.computeNextStepEpochS(pastAfter, 1700000000L));
        // Earlier AFTER_EPOCH_S beats later timeline entry.
        final WidgetTypes.WidgetTimelineMeta earlyAfter = new WidgetTypes.WidgetTimelineMeta(
                Collections.singletonList(new WidgetTypes.WidgetTimelineEntry(1700000900L, 1f, new byte[0])),
                WidgetTypes.WidgetReloadPolicy.afterEpochS(1700000300L));
        assertEquals(1700000300L, NvWidgetScheduler.computeNextStepEpochS(earlyAfter, 1700000000L));
        // Saturating delay avoids long overflow.
        assertEquals(NvWidgetScheduler.MAX_DELAY_MS,
                NvWidgetScheduler.saturatingDelayMs(Long.MAX_VALUE, 1700000000L));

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
            }, "nv-loopback-http-test");
            loopThread.setDaemon(true);
            loopThread.start();
            final String base = "http://127.0.0.1:" + server.getLocalPort();
            final NvWidgetActionReceiver.HttpResponse ok = NvWidgetActionReceiver.executeUrlConnection(
                    base, "POST", "/ok", "application/cbor", new byte[] {1, 2});
            assertEquals(200, ok.statusCode);
            assertEquals(WidgetTypes.HttpCompletionErrorKind.NONE, ok.errorKind);
            assertArrayEquals("hello".getBytes(java.nio.charset.StandardCharsets.UTF_8), ok.body);

            final NvWidgetActionReceiver.HttpResponse auth = NvWidgetActionReceiver.executeUrlConnection(
                    base, "POST", "/auth", "application/cbor", new byte[0]);
            assertEquals(401, auth.statusCode);
            assertEquals(WidgetTypes.HttpCompletionErrorKind.AUTH, auth.errorKind);
        }
    }

    private static final class FakeBackend implements NvWidgetsNativeBridge.Backend {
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
            return NvRuntimeAbi.STATUS_OK;
        }

        @Override
        public byte[] getTimeline(String kind, int family, byte[] config, int[] outStatus) {
            outStatus[0] = NvRuntimeAbi.STATUS_OK;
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
            outStatus[0] = NvRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeActionResult(nextActionResult);
        }

        @Override
        public byte[] completeHttpAction(byte[] respBytes, int[] outStatus) {
            final WidgetTypes.HttpActionCompletion comp = WidgetWireCodec.decodeHttpActionCompletion(respBytes);
            lastHttpCompletion.set(comp);
            outStatus[0] = NvRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeActionResult(WidgetTypes.WidgetActionResult.completed(comp.reloadKind));
        }

        @Override
        public byte[] listConfigOptions(String kind, String query, int[] outStatus) {
            outStatus[0] = NvRuntimeAbi.STATUS_OK;
            return WidgetWireCodec.encodeConfigOptions(configOptions);
        }

        @Override
        public long batchBegin(String kind, int family, byte[] config, int[] outStatus) {
            batchBeginCount.incrementAndGet();
            outStatus[0] = NvRuntimeAbi.STATUS_OK;
            return 1L;
        }

        @Override
        public int batchRender(
                long batchHandle, long effectiveEpochS, byte[] stateBytes, long[] header, ByteBuffer[] slabs) {
            final PackedSceneBuilder b = new PackedSceneBuilder(4, 1L, 1);
            b.node(2, 1, 0f, 0f, 120f, 30f);
            final PackedTable text = b.table(NvTables.Text.KEY, 0, NvTables.Text.WORDS, false);
            text.set(2, NvTables.Text.TEXT, "Rendered Widget");
            final long[] builtH = b.header();
            final ByteBuffer[] builtS = b.slabs();
            System.arraycopy(builtH, 0, header, 0, builtH.length);
            System.arraycopy(builtS, 0, slabs, 0, builtS.length);
            return NvRuntimeAbi.STATUS_OK;
        }

        @Override
        public byte[] batchResourcePayload(long batchHandle, int resourceId, long[] outKind, int[] outStatus) {
            outStatus[0] = NvRuntimeAbi.STATUS_NOT_FOUND;
            return null;
        }

        @Override
        public void batchEnd(long batchHandle) {
            batchEndCount.incrementAndGet();
        }
    }
}
