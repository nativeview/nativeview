package io.github.nativeview.modules.widgets;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.os.Build;
import android.os.Bundle;
import android.util.SizeF;
import android.widget.RemoteViews;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * Zero-AndroidX {@link AppWidgetProvider} orchestrating {@code configureContainer},
 * {@code getTimeline}, scoped {@code batchBegin}/{@code batchRender}/{@code batchResourcePayload}/
 * {@code batchEnd}, pure {@link RemoteViews} lowering, responsive API 31+ {@code Map<SizeF, RemoteViews>},
 * framework {@link NvWidgetScheduler} stepping, and Android 15+ {@code setWidgetPreview}.
 */
public class NvAppWidgetProvider extends AppWidgetProvider {
    private static final String DEFAULT_KIND = "default";

    private final WidgetRemoteViewsLowerer lowerer;

    public NvAppWidgetProvider() {
        this(new WidgetRemoteViewsLowerer());
    }

    protected NvAppWidgetProvider(WidgetRemoteViewsLowerer lowerer) {
        this.lowerer = lowerer != null ? lowerer : new WidgetRemoteViewsLowerer();
    }

    /** Override in app widget subclasses to return the registered Rust widget {@code kind}. */
    protected String widgetKind(Context context, int appWidgetId) {
        return NvWidgetConfigStore.loadWidgetKind(context, appWidgetId, DEFAULT_KIND);
    }

    /** Override in tests/subclasses to supply a custom clock; defaults to system wall epoch seconds. */
    protected long currentEpochS() {
        return System.currentTimeMillis() / 1_000L;
    }

    @Override
    public void onUpdate(Context context, AppWidgetManager appWidgetManager, int[] appWidgetIds) {
        if (context == null || appWidgetManager == null || appWidgetIds == null) return;
        final ComponentName self = new ComponentName(context, getClass());
        for (int appWidgetId : appWidgetIds) {
            final String kind = widgetKind(context, appWidgetId);
            NvWidgetConfigStore.registerProvider(context, self, kind);
            NvWidgetConfigStore.saveWidgetKind(context, appWidgetId, kind);
            renderAndPushWidget(context, appWidgetManager, appWidgetId, kind, self);
        }
        NvWidgetsHost.notifyWidgetsChanged();
    }

    @Override
    public void onAppWidgetOptionsChanged(
            Context context, AppWidgetManager appWidgetManager, int appWidgetId, Bundle newOptions) {
        if (context == null || appWidgetManager == null) return;
        final ComponentName self = new ComponentName(context, getClass());
        final String kind = widgetKind(context, appWidgetId);
        NvWidgetConfigStore.registerProvider(context, self, kind);
        renderAndPushWidget(context, appWidgetManager, appWidgetId, kind, self);
    }

    @Override
    public void onRestored(Context context, int[] oldWidgetIds, int[] newWidgetIds) {
        if (context == null || oldWidgetIds == null || newWidgetIds == null) return;
        final int count = Math.min(oldWidgetIds.length, newWidgetIds.length);
        for (int i = 0; i < count; i++) {
            NvWidgetScheduler.cancel(context, oldWidgetIds[i]);
            NvWidgetConfigStore.migrateWidgetId(context, oldWidgetIds[i], newWidgetIds[i]);
        }
        NvWidgetsHost.notifyWidgetsChanged();
    }

    @Override
    public void onDeleted(Context context, int[] appWidgetIds) {
        if (context == null || appWidgetIds == null) return;
        NvWidgetScheduler.cancelAll(context, appWidgetIds);
        for (int id : appWidgetIds) {
            NvWidgetConfigStore.removeWidget(context, id);
        }
        NvWidgetsHost.notifyWidgetsChanged();
    }

    @Override
    public void onDisabled(Context context) {
        if (context == null) return;
        final AppWidgetManager mgr = AppWidgetManager.getInstance(context);
        if (mgr != null) {
            final int[] ids = mgr.getAppWidgetIds(new ComponentName(context, getClass()));
            NvWidgetScheduler.cancelAll(context, ids);
        }
    }

    /** Renders and updates a single {@code appWidgetId} end-to-end and schedules its next timeline step. */
    public final boolean renderAndPushWidget(
            Context context,
            AppWidgetManager appWidgetManager,
            int appWidgetId,
            String kind,
            ComponentName providerComponent) {
        final NvWidgetsNativeBridge.Backend backend = NvWidgetsNativeBridge.backend();
        final String containerDir = NvWidgetsHost.resolveSharedContainerDir(context);
        backend.configureContainer(containerDir);

        final byte[] configBytes = NvWidgetConfigStore.loadConfigBytes(context, appWidgetId);
        final Bundle options = appWidgetManager.getAppWidgetOptions(appWidgetId);
        final long nowEpochS = currentEpochS();

        final List<SizeF> sizes = extractTargetSizes(options);
        long earliestNextEpochS = -1L;
        boolean sawTimeline = false;
        final RemoteViews resultViews;

        if (Build.VERSION.SDK_INT >= 31 && sizes.size() > 1) {
            final Map<SizeF, RemoteViews> sizeMap = new LinkedHashMap<>(sizes.size());
            // Memoize per WidgetFamily (0..3) so responsive SizeF grids sharing a family render once.
            final RenderedWidget[] familyCache = new RenderedWidget[4];
            final boolean[] familyAttempted = new boolean[4];
            for (SizeF size : sizes) {
                final int family = WidgetTypes.WidgetFamily.fromSizeDp(size.getWidth(), size.getHeight());
                final RenderedWidget rw;
                if (family >= 0 && family < familyCache.length) {
                    if (!familyAttempted[family]) {
                        familyAttempted[family] = true;
                        familyCache[family] = renderSingleFamily(
                                context, backend, appWidgetId, kind, family, configBytes, nowEpochS);
                    }
                    rw = familyCache[family];
                } else {
                    rw = renderSingleFamily(context, backend, appWidgetId, kind, family, configBytes, nowEpochS);
                }
                if (rw != null) {
                    sizeMap.put(size, rw.views);
                    if (rw.timeline != null) {
                        sawTimeline = true;
                        final long step = NvWidgetScheduler.computeNextStepEpochS(rw.timeline, nowEpochS);
                        if (step >= 0L && (earliestNextEpochS < 0L || step < earliestNextEpochS)) {
                            earliestNextEpochS = step;
                        }
                    }
                }
            }
            resultViews = sizeMap.isEmpty() ? null : WidgetRemoteViewsLowerer.buildResponsive(sizeMap);
        } else {
            final int family = inferSingleFamily(options);
            final RenderedWidget rw = renderSingleFamily(context, backend, appWidgetId, kind, family, configBytes, nowEpochS);
            resultViews = rw != null ? rw.views : null;
            if (rw != null && rw.timeline != null) {
                sawTimeline = true;
                earliestNextEpochS = NvWidgetScheduler.computeNextStepEpochS(rw.timeline, nowEpochS);
            }
        }

        if (resultViews == null) {
            return false;
        }
        appWidgetManager.updateAppWidget(appWidgetId, resultViews);
        if (sawTimeline) {
            NvWidgetScheduler.scheduleForEpochS(
                    context, appWidgetId, kind, providerComponent, earliestNextEpochS, nowEpochS);
        }
        return true;
    }

    /**
     * Publishes a generated {@link RemoteViews} preview on Android 15+ ({@code SDK_INT >= 35}) via
     * {@link AppWidgetManager#setWidgetPreview(ComponentName, int, RemoteViews)}.
     *
     * @return {@code true} if published on API 35+, {@code false} on API 24–34 or if unsupported.
     */
    public static boolean publishWidgetPreview(
            Context context, ComponentName provider, int widgetCategories, RemoteViews preview) {
        if (Build.VERSION.SDK_INT < 35 || context == null || provider == null || preview == null) {
            return false;
        }
        final AppWidgetManager mgr = AppWidgetManager.getInstance(context);
        if (mgr == null) return false;
        return mgr.setWidgetPreview(provider, widgetCategories, preview);
    }

    private RenderedWidget renderSingleFamily(
            Context context,
            NvWidgetsNativeBridge.Backend backend,
            int appWidgetId,
            String kind,
            int family,
            byte[] configBytes,
            long nowEpochS) {
        final int[] status = new int[1];
        final byte[] metaBytes = backend.getTimeline(kind, family, configBytes, status);
        if (status[0] != NvRuntimeAbi.STATUS_OK || metaBytes == null) {
            return null;
        }
        final WidgetTypes.WidgetTimelineMeta timeline = WidgetWireCodec.decodeTimelineMeta(metaBytes);
        final WidgetTypes.WidgetTimelineEntry activeEntry = selectActiveEntry(timeline, nowEpochS);
        final long entryEpoch = activeEntry != null ? activeEntry.effectiveEpochS : nowEpochS;
        final byte[] stateBytes = activeEntry != null ? activeEntry.stateBytes() : new byte[0];

        final long batchHandle = backend.batchBegin(kind, family, configBytes, status);
        if (batchHandle == 0L || status[0] != NvRuntimeAbi.STATUS_OK) {
            return null;
        }
        final long[] header = new long[NvJniFrame.HEADER_LEN];
        final ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.SLABS_LEN];
        final SceneReader reader = new SceneReader();
        try {
            final int rc = backend.batchRender(batchHandle, entryEpoch, stateBytes, header, slabs);
            if (rc != NvRuntimeAbi.STATUS_OK) {
                return null;
            }
            reader.attach(header, slabs);
            final long[] outKind = new long[1];
            final int[] resStatus = new int[1];
            final WidgetTypes.WidgetResourceLookup resources = resourceId -> {
                final byte[] payload = backend.batchResourcePayload(batchHandle, resourceId, outKind, resStatus);
                return resStatus[0] == NvRuntimeAbi.STATUS_OK ? payload : null;
            };
            final RemoteViews rv = lowerer.lower(context, reader, appWidgetId, family, entryEpoch, resources);
            return new RenderedWidget(rv, timeline);
        } finally {
            reader.detach();
            backend.batchEnd(batchHandle);
        }
    }

    static WidgetTypes.WidgetTimelineEntry selectActiveEntry(WidgetTypes.WidgetTimelineMeta meta, long nowEpochS) {
        if (meta == null || meta.entries.isEmpty()) return null;
        WidgetTypes.WidgetTimelineEntry bestPast = null;
        WidgetTypes.WidgetTimelineEntry earliestFuture = null;
        for (WidgetTypes.WidgetTimelineEntry entry : meta.entries) {
            if (entry.effectiveEpochS <= nowEpochS) {
                if (bestPast == null || entry.effectiveEpochS >= bestPast.effectiveEpochS) {
                    bestPast = entry;
                }
            } else if (earliestFuture == null || entry.effectiveEpochS < earliestFuture.effectiveEpochS) {
                earliestFuture = entry;
            }
        }
        return bestPast != null ? bestPast : earliestFuture;
    }

    static int inferSingleFamily(Bundle options) {
        if (options == null) return WidgetTypes.WidgetFamily.SYSTEM_MEDIUM;
        final int minW = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 200);
        final int minH = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 110);
        return WidgetTypes.WidgetFamily.fromSizeDp(minW, minH);
    }

    @SuppressWarnings("deprecation")
    static List<SizeF> extractTargetSizes(Bundle options) {
        final List<SizeF> out = new ArrayList<>();
        if (options == null || Build.VERSION.SDK_INT < 31) return out;
        final ArrayList<SizeF> sizes = Build.VERSION.SDK_INT >= 33
                ? options.getParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES, SizeF.class)
                : options.getParcelableArrayList(AppWidgetManager.OPTION_APPWIDGET_SIZES);
        if (sizes != null) {
            for (SizeF s : sizes) {
                if (s != null && s.getWidth() > 0f && s.getHeight() > 0f) {
                    out.add(s);
                }
            }
        }
        return out;
    }

    private static final class RenderedWidget {
        final RemoteViews views;
        final WidgetTypes.WidgetTimelineMeta timeline;

        RenderedWidget(RemoteViews views, WidgetTypes.WidgetTimelineMeta timeline) {
            this.views = views;
            this.timeline = timeline;
        }
    }
}
