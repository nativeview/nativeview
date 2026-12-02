package dev.nve.modules.widgets;

import android.appwidget.AppWidgetManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import dev.nve.host.WireCodec;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-AndroidX, zero-Kotlin-stdlib Android implementation of the {@code WidgetsHost} Direct-FFI
 * host capability ({@code interface_id = 0x001A}, {@code packages/modules/widgets/src/spec.rs}).
 *
 * <p>Implements both the typed Java host methods ({@link #reloadTimelines}, {@link #activeWidgets},
 * {@link #sharedContainerDir}, plus honest {@code UNSUPPORTED} for Live Activity methods) and the
 * exact 6 {@code _nveDispatch*} wire thunks invoked by {@code WidgetsHybridJni.generated.cpp}.
 */
public final class NveWidgetsHost {
    public static final int SERVICE_ID = 0x001A;
    public static final String SHARED_CONTAINER_SUBDIR = "nve-widgets";

    private final Context appContext;

    public NveWidgetsHost(Context context) {
        Objects.requireNonNull(context, "context");
        final Context app = context.getApplicationContext();
        this.appContext = app != null ? app : context;
    }

    /** Resolves (and creates if needed) the shared widget container directory under {@code filesDir/nve-widgets}. */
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

    /** Requests Android to reload timelines for {@code kind} (or all registered widget kinds when {@code null}). */
    public void reloadTimelines(long surfaceToken, String kind) {
        final AppWidgetManager mgr = AppWidgetManager.getInstance(appContext);
        final Map<ComponentName, String> providers = NveWidgetConfigStore.registeredProviders();
        boolean dispatchedAny = false;
        for (Map.Entry<ComponentName, String> entry : providers.entrySet()) {
            final ComponentName component = entry.getKey();
            final String providerKind = entry.getValue();
            if (kind != null && !kind.isEmpty() && !kind.equals(providerKind)) {
                continue;
            }
            final int[] ids = mgr != null ? mgr.getAppWidgetIds(component) : new int[0];
            final Intent intent = new Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE);
            intent.setComponent(component);
            intent.putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, ids);
            appContext.sendBroadcast(intent);
            dispatchedAny = true;
        }
        if (!dispatchedAny) {
            final Intent fallback = new Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE);
            fallback.setPackage(appContext.getPackageName());
            if (kind != null && !kind.isEmpty()) {
                fallback.putExtra(NveWidgetScheduler.EXTRA_WIDGET_KIND, kind);
            }
            appContext.sendBroadcast(fallback);
        }
    }

    /** Enumerates currently installed Android widget instances across registered providers. */
    public List<WidgetTypes.ActiveWidgetInfo> activeWidgets(long surfaceToken) {
        final List<WidgetTypes.ActiveWidgetInfo> out = new ArrayList<>();
        final AppWidgetManager mgr = AppWidgetManager.getInstance(appContext);
        if (mgr == null) return out;
        final Map<ComponentName, String> providers = NveWidgetConfigStore.registeredProviders();
        for (Map.Entry<ComponentName, String> entry : providers.entrySet()) {
            final ComponentName component = entry.getKey();
            final String kind = entry.getValue();
            final int[] ids = mgr.getAppWidgetIds(component);
            if (ids == null) continue;
            for (int id : ids) {
                final Bundle opts = mgr.getAppWidgetOptions(id);
                final int family = NveAppWidgetProvider.inferSingleFamily(opts);
                final String configId = NveWidgetConfigStore.loadConfigId(appContext, id);
                out.add(new WidgetTypes.ActiveWidgetInfo(kind, family, Integer.toString(id), configId));
            }
        }
        return out;
    }

    /** Returns {@code context.getFilesDir()/nve-widgets}. */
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

    // ---- Direct-FFI wire dispatch thunks matching WidgetsHybridJni.generated.cpp ---------------

    public byte[] _nveDispatchReloadTimelines(long surfaceToken, String kind) {
        final WireCodec.Writer w = new WireCodec.Writer();
        try {
            reloadTimelines(surfaceToken, kind);
            w.putI32(WireCodec.ModStatus.OK.code);
            return w.toByteArray();
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    public byte[] _nveDispatchActiveWidgets(long surfaceToken) {
        final WireCodec.Writer w = new WireCodec.Writer();
        try {
            final List<WidgetTypes.ActiveWidgetInfo> list = activeWidgets(surfaceToken);
            w.putI32(WireCodec.ModStatus.OK.code);
            w.putU32(list.size());
            for (WidgetTypes.ActiveWidgetInfo info : list) {
                WidgetWireCodec.encodeActiveWidgetInfo(w, info);
            }
            return w.toByteArray();
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    public byte[] _nveDispatchSharedContainerDir(long surfaceToken) {
        final WireCodec.Writer w = new WireCodec.Writer();
        try {
            final String dir = sharedContainerDir(surfaceToken);
            w.putI32(WireCodec.ModStatus.OK.code);
            final byte[] utf8 = WireCodec.utf8BytesStrict(dir);
            w.putRaw(utf8, 0, utf8.length);
            return w.toByteArray();
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    public byte[] _nveDispatchStartLiveActivity(long surfaceToken, byte[] reqWire) {
        try {
            startLiveActivity(surfaceToken, reqWire);
            return encodeError(WireCodec.ModStatus.UNSUPPORTED.code);
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    public byte[] _nveDispatchUpdateLiveActivity(long surfaceToken, byte[] reqWire) {
        try {
            updateLiveActivity(surfaceToken, reqWire);
            return encodeError(WireCodec.ModStatus.UNSUPPORTED.code);
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    public byte[] _nveDispatchEndLiveActivity(long surfaceToken, byte[] reqWire) {
        try {
            endLiveActivity(surfaceToken, reqWire);
            return encodeError(WireCodec.ModStatus.UNSUPPORTED.code);
        } catch (WireCodec.DirectException e) {
            return encodeError(e.statusCode());
        } catch (Throwable t) {
            return encodeError(WireCodec.ModStatus.INTERNAL_ERROR.code);
        }
    }

    private static byte[] encodeError(int statusCode) {
        final WireCodec.Writer w = new WireCodec.Writer(8);
        w.putI32(statusCode < 0 ? statusCode : WireCodec.ModStatus.INTERNAL_ERROR.code);
        return w.toByteArray();
    }
}
