package io.github.nativeview.modules.widgets;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProviderInfo;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import io.github.nativeview.host.WireCodec;
import io.github.nativeview.host.DirectException;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-AndroidX, zero-Kotlin-stdlib Android implementation of the {@code WidgetsHost} Direct-FFI
 * host capability ({@code interface_id = 0x001D}, {@code packages/modules/widgets/src/spec.rs}).
 *
 * <p>Routes Direct-FFI registration and wire dispatch through generated C++
 * {@code nv::hybrid::WidgetsHostProvider} ({@code jni/Host.cpp}) with zero
 * hand-maintained wire thunks in Java.
 */
public final class NvWidgetsHost {
    public static final String SHARED_CONTAINER_SUBDIR = "nativeview-widgets";

    private static volatile NvWidgetsHost registeredHost;
    private static volatile boolean nativeRegistered;
    private static volatile NvLiveUpdateManager fallbackLiveUpdateManager;
    private static final Object FALLBACK_LOCK = new Object();

    private final Context appContext;
    private final NvLiveUpdateManager liveUpdateManager;

    public NvWidgetsHost(Context context) {
        this(context, new NvLiveUpdateManager(context));
    }

    public NvWidgetsHost(Context context, NvLiveUpdateManager liveUpdateManager) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
        this.liveUpdateManager = Objects.requireNonNull(liveUpdateManager, "liveUpdateManager");
    }

    /** Returns the Android Live Updates manager backing this host's Live Activity methods. */
    public NvLiveUpdateManager liveUpdateManager() {
        return liveUpdateManager;
    }

    /** Registers this host with {@code libnv_runtime} via {@code Host.cpp}. */
    public static int register(Context context) {
        registeredHost = new NvWidgetsHost(context);
        final int rc = nativeRegisterHost();
        nativeRegistered = (rc == WireCodec.ModStatus.OK.code);
        return rc;
    }

    /** Unregisters this host from {@code libnv_runtime}. */
    public static void unregister() {
        nativeRegistered = false;
        registeredHost = null;
        nativeUnregisterHost();
    }

    static void setRegisteredHostForTest(NvWidgetsHost host) {
        registeredHost = host;
    }

    /** Returns the active host's {@link NvLiveUpdateManager} or a shared process-wide fallback for cold wake-ups. */
    static NvLiveUpdateManager liveUpdateManagerOrCreate(Context context) {
        final NvWidgetsHost host = registeredHost;
        if (host != null) return host.liveUpdateManager;
        NvLiveUpdateManager mgr = fallbackLiveUpdateManager;
        if (mgr == null) {
            synchronized (FALLBACK_LOCK) {
                mgr = fallbackLiveUpdateManager;
                if (mgr == null) {
                    mgr = new NvLiveUpdateManager(context);
                    fallbackLiveUpdateManager = mgr;
                }
            }
        }
        return mgr;
    }

    /**
     * One-shot handler for launch/newIntent {@link Intent}s delivered from foreground Live Update
     * action buttons. Emits {@code live_activity_action(activityId, actionId, url)} once and strips
     * {@code EXTRA_LIVE_ACTION_ID} so Activity recreation does not double-fire.
     */
    public static boolean handleLaunchIntent(Intent intent) {
        if (intent == null) return false;
        final String actionId = intent.getStringExtra(LiveUpdateIntents.EXTRA_LIVE_ACTION_ID);
        final String activityId = intent.getStringExtra(NvLiveUpdateManager.EXTRA_ACTIVITY_ID);
        if (actionId == null || actionId.trim().isEmpty()
                || activityId == null || activityId.trim().isEmpty()) {
            return false;
        }
        final String url = intent.getStringExtra(LiveUpdateIntents.EXTRA_LIVE_UPDATE_URL);
        intent.removeExtra(LiveUpdateIntents.EXTRA_LIVE_ACTION_ID);
        NvLiveUpdateActionReceiver.dispatchAction(activityId, actionId, url);
        return true;
    }

    /** Emits {@code widgets_changed} to any active Direct-FFI runtime subscriber (no-op when unregistered). */
    public static void notifyWidgetsChanged() {
        if (!nativeRegistered) return;
        try {
            nativeEmitWidgetsChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Host library not loaded (e.g. Robolectric unit tests).
        }
    }

    /** Emits {@code live_activity_action} to any active Direct-FFI runtime subscriber (no-op when unregistered). */
    public static void notifyLiveActivityAction(String activityId, String actionId, String url) {
        if (!nativeRegistered || activityId == null || actionId == null) return;
        try {
            nativeEmitLiveActivityAction(activityId, actionId, url);
        } catch (UnsatisfiedLinkError ignored) {
            // Host library not loaded (e.g. Robolectric unit tests).
        }
    }

    /** Resolves (and creates if needed) the shared widget container directory under {@code filesDir/nativeview-widgets}. */
    public static String resolveSharedContainerDir(Context context) {
        final Context app = context.getApplicationContext();
        final Context ctx = app != null ? app : context;
        final File dir = new File(ctx.getFilesDir(), SHARED_CONTAINER_SUBDIR);
        if (!dir.exists()) {
            //noinspection ResultOfMethodCallIgnored
            dir.mkdirs();
        }
        return dir.getAbsolutePath();
    }

    /** Requests Android to reload timelines for {@code kind} (or all discovered providers when {@code null}). */
    public void reloadTimelines(long surfaceToken, String kind) {
        final AppWidgetManager mgr = AppWidgetManager.getInstance(appContext);
        if (mgr == null) return;
        final Map<ComponentName, String> providers = NvWidgetConfigStore.discoverProviders(appContext);
        for (Map.Entry<ComponentName, String> entry : providers.entrySet()) {
            final ComponentName component = entry.getKey();
            final String providerKind = entry.getValue();
            if (kind != null && !kind.isEmpty() && !kind.equals(providerKind)) {
                continue;
            }
            final int[] ids = mgr.getAppWidgetIds(component);
            if (ids == null || ids.length == 0) {
                continue;
            }
            sendExplicitUpdate(component, ids);
        }
    }

    /** Sends an explicit {@code ACTION_APPWIDGET_UPDATE} directly to {@code appWidgetId}'s owning provider. */
    public boolean reloadWidgetId(int appWidgetId) {
        if (appWidgetId == AppWidgetManager.INVALID_APPWIDGET_ID) return false;
        final AppWidgetManager mgr = AppWidgetManager.getInstance(appContext);
        if (mgr == null) return false;
        final AppWidgetProviderInfo info = mgr.getAppWidgetInfo(appWidgetId);
        if (info == null || info.provider == null) return false;
        sendExplicitUpdate(info.provider, new int[] {appWidgetId});
        return true;
    }

    private void sendExplicitUpdate(ComponentName component, int[] appWidgetIds) {
        final Intent intent = new Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE);
        intent.setComponent(component);
        intent.putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, appWidgetIds);
        appContext.sendBroadcast(intent);
    }

    /** Enumerates currently installed Android widget instances across discovered providers. */
    public List<WidgetTypes.ActiveWidgetInfo> activeWidgets(long surfaceToken) {
        final List<WidgetTypes.ActiveWidgetInfo> out = new ArrayList<>();
        final AppWidgetManager mgr = AppWidgetManager.getInstance(appContext);
        if (mgr == null) return out;
        final Map<ComponentName, String> providers = NvWidgetConfigStore.discoverProviders(appContext);
        for (Map.Entry<ComponentName, String> entry : providers.entrySet()) {
            final ComponentName component = entry.getKey();
            final String defaultKind = entry.getValue();
            final int[] ids = mgr.getAppWidgetIds(component);
            if (ids == null) continue;
            for (int id : ids) {
                final String kind = NvWidgetConfigStore.loadWidgetKind(appContext, id, defaultKind);
                final Bundle opts = mgr.getAppWidgetOptions(id);
                final int family = NvAppWidgetProvider.inferSingleFamily(opts);
                final String configId = NvWidgetConfigStore.loadConfigId(appContext, id);
                out.add(new WidgetTypes.ActiveWidgetInfo(kind, family, Integer.toString(id), configId));
            }
        }
        return out;
    }

    /** Returns {@code context.getFilesDir()/nativeview-widgets}. */
    public String sharedContainerDir(long surfaceToken) {
        return resolveSharedContainerDir(appContext);
    }

    /** Starts an Android Live Update (API 36+ {@code Notification.ProgressStyle} or ongoing fallback). */
    public String startLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        final WidgetTypes.LiveActivityStartRequest req =
                WidgetWireCodec.decodeLiveActivityStartRequest(requestWireBytes);
        return liveUpdateManager.startLiveActivity(req);
    }

    /** Updates an active Android Live Update notification in place. */
    public void updateLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        final WidgetTypes.LiveActivityUpdateRequest req =
                WidgetWireCodec.decodeLiveActivityUpdateRequest(requestWireBytes);
        liveUpdateManager.updateLiveActivity(req);
    }

    /** Ends an active Android Live Update notification honoring its dismissal policy. */
    public void endLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        final WidgetTypes.LiveActivityEndRequest req =
                WidgetWireCodec.decodeLiveActivityEndRequest(requestWireBytes);
        liveUpdateManager.endLiveActivity(req);
    }

    /** Queries Android Live Update capabilities and current OS promotion status. */
    public LiveUpdateTypes.LiveActivityCapabilities liveActivityCapabilities(long surfaceToken) {
        return liveUpdateManager.capabilities();
    }

    /** Enumerates currently active Android Live Updates tracked by this host. */
    public List<LiveUpdateTypes.ActiveLiveActivityInfo> activeLiveActivities(long surfaceToken) {
        return liveUpdateManager.activeLiveActivities();
    }

    // ---- JNI bridge to Host.cpp (generated WidgetsHostProvider) -----------------

    public static native int nativeRegisterHost();

    public static native void nativeUnregisterHost();

    public static native void nativeEmitWidgetsChanged();

    public static native void nativeEmitLiveActivityAction(String activityId, String actionId, String url);

    static int reloadTimelinesFromNative(long surfaceToken, byte[] kindUtf8) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        try {
            final String kind = kindUtf8 == null ? null : new String(kindUtf8, StandardCharsets.UTF_8);
            host.reloadTimelines(surfaceToken, kind);
            return WireCodec.ModStatus.OK.code;
        } catch (DirectException e) {
            return e.statusCode();
        } catch (SecurityException e) {
            return WireCodec.ModStatus.PERMISSION_DENIED.code;
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    /** Flat 4-tuple array {@code [kind, familyStr, instanceId, configIdOrNull, ...]} read by C++ {@code WidgetsHostProvider}. */
    static String[] activeWidgetsFromNative(long surfaceToken) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return null;
        final List<WidgetTypes.ActiveWidgetInfo> list = host.activeWidgets(surfaceToken);
        final String[] flat = new String[list.size() * 4];
        for (int i = 0; i < list.size(); i++) {
            final WidgetTypes.ActiveWidgetInfo info = list.get(i);
            final int base = i * 4;
            flat[base] = info.kind;
            flat[base + 1] = Integer.toString(info.family);
            flat[base + 2] = info.instanceId;
            flat[base + 3] = info.configId;
        }
        return flat;
    }

    static String sharedContainerDirFromNative(long surfaceToken) {
        final NvWidgetsHost host = registeredHost;
        return host == null ? null : host.sharedContainerDir(surfaceToken);
    }

    /**
     * JNI entry point for {@code Host.cpp}: writes {@code NvModStatus} into {@code outStatus[0]} and returns
     * the assigned {@code activity_id} on success, or an error message on failure.
     */
    static String startLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes, int[] outStatus) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.UNSUPPORTED.code;
            return "NvWidgetsHost is not registered";
        }
        try {
            final String activityId = host.startLiveActivity(surfaceToken, requestWireBytes);
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.OK.code;
            return activityId;
        } catch (DirectException e) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = e.statusCode();
            return e.getMessage();
        } catch (SecurityException e) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.PERMISSION_DENIED.code;
            return e.getMessage();
        } catch (Throwable t) {
            if (outStatus != null && outStatus.length > 0) outStatus[0] = WireCodec.ModStatus.INTERNAL_ERROR.code;
            return t.getMessage();
        }
    }

    static int updateLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        try {
            host.updateLiveActivity(surfaceToken, requestWireBytes);
            return WireCodec.ModStatus.OK.code;
        } catch (DirectException e) {
            return e.statusCode();
        } catch (SecurityException e) {
            return WireCodec.ModStatus.PERMISSION_DENIED.code;
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    static int endLiveActivityFromNative(long surfaceToken, byte[] requestWireBytes) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        try {
            host.endLiveActivity(surfaceToken, requestWireBytes);
            return WireCodec.ModStatus.OK.code;
        } catch (DirectException e) {
            return e.statusCode();
        } catch (SecurityException e) {
            return WireCodec.ModStatus.PERMISSION_DENIED.code;
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    /** Returns wire-encoded {@code LiveActivityCapabilities} (8 bytes) or {@code null} when unregistered. */
    static byte[] liveActivityCapabilitiesFromNative(long surfaceToken) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return null;
        return WidgetWireCodec.encodeLiveActivityCapabilities(host.liveActivityCapabilities(surfaceToken));
    }

    /** Returns wire-encoded {@code Vec<ActiveLiveActivityInfo>} or {@code null} when unregistered. */
    static byte[] activeLiveActivitiesFromNative(long surfaceToken) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return null;
        return WidgetWireCodec.encodeActiveLiveActivities(host.activeLiveActivities(surfaceToken));
    }
}
