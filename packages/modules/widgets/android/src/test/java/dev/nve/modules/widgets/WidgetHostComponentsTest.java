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
    public void widgetsHostProvidesContainerDirAndReportsUnsupportedLiveActivities() {
        final Context ctx = RuntimeEnvironment.getApplication();
        final NveWidgetsHost host = new NveWidgetsHost(ctx);

        final String dir = host.sharedContainerDir(0L);
        assertTrue(dir.endsWith(File.separator + "nve-widgets"));
        assertTrue(new File(dir).isDirectory());

        // Wire dispatch for sharedContainerDir returns OK + UTF-8 path.
        final byte[] dirWire = host._nveDispatchSharedContainerDir(0L);
        final WireCodec.Reader r = new WireCodec.Reader(dirWire);
        assertEquals(WireCodec.ModStatus.OK.code, r.readI32());

        // Live Activities honestly report UNSUPPORTED.
        for (byte[] wire : Arrays.asList(
                host._nveDispatchStartLiveActivity(0L, new byte[0]),
                host._nveDispatchUpdateLiveActivity(0L, new byte[0]),
                host._nveDispatchEndLiveActivity(0L, new byte[0]))) {
            final WireCodec.Reader er = new WireCodec.Reader(wire);
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, er.readI32());
            er.requireEnd();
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
