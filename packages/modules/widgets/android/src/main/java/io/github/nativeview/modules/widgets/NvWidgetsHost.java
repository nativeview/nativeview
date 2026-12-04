package io.github.nativeview.modules.widgets;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProviderInfo;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import io.github.nativeview.host.WireCodec;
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
 * {@code nv::hybrid::HybridWidgetsHostHost} ({@code jni/NvWidgetsHostJni.cpp}) with zero
 * hand-maintained wire thunks in Java.
 */
public final class NvWidgetsHost {
    public static final String SHARED_CONTAINER_SUBDIR = "nativeview-widgets";

    private static volatile NvWidgetsHost registeredHost;
    private static volatile boolean nativeRegistered;

    private final Context appContext;

    public NvWidgetsHost(Context context) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
    }

    /** Registers this host with {@code libnv_runtime} via {@code NvWidgetsHostJni.cpp}. */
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

    /** Emits {@code widgets_changed} to any active Direct-FFI runtime subscriber (no-op when unregistered). */
    public static void notifyWidgetsChanged() {
        if (!nativeRegistered) return;
        try {
            nativeEmitWidgetsChanged();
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

    /** Live Activities are iOS ActivityKit-only; Android reports honest {@code UNSUPPORTED}. */
    public String startLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        throw new WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code, "Live Activities are unsupported on Android");
    }

    /** Live Activities are iOS ActivityKit-only; Android reports honest {@code UNSUPPORTED}. */
    public void updateLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        throw new WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code, "Live Activities are unsupported on Android");
    }

    /** Live Activities are iOS ActivityKit-only; Android reports honest {@code UNSUPPORTED}. */
    public void endLiveActivity(long surfaceToken, byte[] requestWireBytes) {
        throw new WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code, "Live Activities are unsupported on Android");
    }

    // ---- JNI bridge to NvWidgetsHostJni.cpp (generated HybridWidgetsHostHost) -----------------

    public static native int nativeRegisterHost();

    public static native void nativeUnregisterHost();

    public static native void nativeEmitWidgetsChanged();

    static int reloadTimelinesFromNative(long surfaceToken, byte[] kindUtf8) {
        final NvWidgetsHost host = registeredHost;
        if (host == null) return WireCodec.ModStatus.UNSUPPORTED.code;
        try {
            final String kind = kindUtf8 == null ? null : new String(kindUtf8, StandardCharsets.UTF_8);
            host.reloadTimelines(surfaceToken, kind);
            return WireCodec.ModStatus.OK.code;
        } catch (WireCodec.DirectException e) {
            return e.statusCode();
        } catch (Throwable t) {
            return WireCodec.ModStatus.INTERNAL_ERROR.code;
        }
    }

    /** Flat 4-tuple array {@code [kind, familyStr, instanceId, configIdOrNull, ...]} read by C++ {@code HybridWidgetsHostHost}. */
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
}
