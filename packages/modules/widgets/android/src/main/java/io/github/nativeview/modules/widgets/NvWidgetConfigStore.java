package io.github.nativeview.modules.widgets;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProviderInfo;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.os.Build;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * {@link SharedPreferences}-backed persistence for Android {@code appWidgetId -> (kind, configId)}
 * and {@code ComponentName -> kind} mappings so cold-started receivers and hosts discover installed
 * {@link NvAppWidgetProvider}s across process death.
 */
public final class NvWidgetConfigStore {
    private static final String PREFS_NAME = "nv_widgets_config_store";
    private static final String KEY_CONFIG_PREFIX = "cfg_";
    private static final String KEY_KIND_PREFIX = "kind_";
    private static final String KEY_PROVIDER_PREFIX = "prov_";

    private static final Map<ComponentName, String> REGISTERED_PROVIDERS =
            Collections.synchronizedMap(new LinkedHashMap<>());

    private NvWidgetConfigStore() {}

    /** Registers a widget provider component with its logical widget {@code kind} in process memory. */
    public static void registerProvider(ComponentName component, String kind) {
        if (component != null && kind != null && !kind.isEmpty()) {
            REGISTERED_PROVIDERS.put(component, kind);
        }
    }

    /** Registers and persists a widget provider component with its logical widget {@code kind}. */
    public static void registerProvider(Context context, ComponentName component, String kind) {
        registerProvider(component, kind);
        if (context != null && component != null && kind != null && !kind.isEmpty()) {
            prefs(context).edit().putString(KEY_PROVIDER_PREFIX + component.flattenToString(), kind).apply();
        }
    }

    /** Clears process-level provider registrations (intended for cold-process tests). */
    public static void clearRegisteredProviders() {
        REGISTERED_PROVIDERS.clear();
    }

    /** Returns an immutable snapshot of in-memory registered {@code (ComponentName -> kind)} providers. */
    public static Map<ComponentName, String> registeredProviders() {
        synchronized (REGISTERED_PROVIDERS) {
            return Collections.unmodifiableMap(new LinkedHashMap<>(REGISTERED_PROVIDERS));
        }
    }

    /**
     * Discovers all known providers for this app package across process death by merging:
     * in-memory registrations, persisted {@link SharedPreferences} provider mappings, and OS-installed
     * providers from {@link AppWidgetManager} (API 26+) / {@link PackageManager} (API 24–25).
     */
    public static Map<ComponentName, String> discoverProviders(Context context) {
        final Map<ComponentName, String> out = new LinkedHashMap<>();
        synchronized (REGISTERED_PROVIDERS) {
            out.putAll(REGISTERED_PROVIDERS);
        }
        if (context == null) {
            return Collections.unmodifiableMap(out);
        }
        final SharedPreferences sp = prefs(context);
        for (Map.Entry<String, ?> entry : sp.getAll().entrySet()) {
            final String k = entry.getKey();
            if (k != null && k.startsWith(KEY_PROVIDER_PREFIX) && entry.getValue() instanceof String) {
                final ComponentName cn = ComponentName.unflattenFromString(k.substring(KEY_PROVIDER_PREFIX.length()));
                final String kind = (String) entry.getValue();
                if (cn != null && !kind.isEmpty()) {
                    out.putIfAbsent(cn, kind);
                }
            }
        }
        final String pkg = context.getPackageName();
        final AppWidgetManager mgr = AppWidgetManager.getInstance(context);
        if (mgr != null && Build.VERSION.SDK_INT >= 26) {
            final List<AppWidgetProviderInfo> infos = mgr.getInstalledProvidersForPackage(pkg, null);
            if (infos != null) {
                for (AppWidgetProviderInfo info : infos) {
                    if (info != null && info.provider != null) {
                        out.putIfAbsent(info.provider, inferKindForProvider(context, mgr, info.provider));
                    }
                }
            }
        } else if (context.getPackageManager() != null) {
            final Intent query = new Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE);
            query.setPackage(pkg);
            final List<ResolveInfo> resolved = context.getPackageManager().queryBroadcastReceivers(query, 0);
            if (resolved != null) {
                for (ResolveInfo ri : resolved) {
                    if (ri != null && ri.activityInfo != null) {
                        final ComponentName cn = new ComponentName(ri.activityInfo.packageName, ri.activityInfo.name);
                        out.putIfAbsent(cn, inferKindForProvider(context, mgr, cn));
                    }
                }
            }
        }
        return Collections.unmodifiableMap(out);
    }

    private static String inferKindForProvider(Context context, AppWidgetManager mgr, ComponentName provider) {
        final String persisted = prefs(context).getString(KEY_PROVIDER_PREFIX + provider.flattenToString(), null);
        if (persisted != null && !persisted.isEmpty()) {
            return persisted;
        }
        if (mgr != null) {
            final int[] ids = mgr.getAppWidgetIds(provider);
            if (ids != null) {
                for (int id : ids) {
                    final String kind = loadWidgetKind(context, id, null);
                    if (kind != null && !kind.isEmpty()) return kind;
                }
            }
        }
        return "default";
    }

    /** Migrates stored widget kind and config id when Android restores widgets under new IDs. */
    public static void migrateWidgetId(Context context, int oldWidgetId, int newWidgetId) {
        if (context == null || oldWidgetId == newWidgetId) return;
        final SharedPreferences sp = prefs(context);
        final String cfg = sp.getString(KEY_CONFIG_PREFIX + oldWidgetId, null);
        final String kind = sp.getString(KEY_KIND_PREFIX + oldWidgetId, null);
        final SharedPreferences.Editor ed = sp.edit();
        if (cfg != null) ed.putString(KEY_CONFIG_PREFIX + newWidgetId, cfg);
        if (kind != null) ed.putString(KEY_KIND_PREFIX + newWidgetId, kind);
        ed.remove(KEY_CONFIG_PREFIX + oldWidgetId).remove(KEY_KIND_PREFIX + oldWidgetId).apply();
    }

    /** Persists the selected v1 configuration entity id for {@code appWidgetId}. */
    public static void saveConfigId(Context context, int appWidgetId, String configId) {
        final SharedPreferences.Editor ed = prefs(context).edit();
        if (configId == null) {
            ed.remove(KEY_CONFIG_PREFIX + appWidgetId);
        } else {
            ed.putString(KEY_CONFIG_PREFIX + appWidgetId, configId);
        }
        ed.apply();
    }

    /** Loads the persisted configuration entity id for {@code appWidgetId}, or {@code null}. */
    public static String loadConfigId(Context context, int appWidgetId) {
        return prefs(context).getString(KEY_CONFIG_PREFIX + appWidgetId, null);
    }

    /** Returns UTF-8 config bytes for {@code appWidgetId} (empty array when unconfigured). */
    public static byte[] loadConfigBytes(Context context, int appWidgetId) {
        final String id = loadConfigId(context, appWidgetId);
        return (id == null || id.isEmpty()) ? new byte[0] : id.getBytes(StandardCharsets.UTF_8);
    }

    /** Persists the logical widget {@code kind} associated with {@code appWidgetId}. */
    public static void saveWidgetKind(Context context, int appWidgetId, String kind) {
        if (kind == null || kind.isEmpty()) return;
        prefs(context).edit().putString(KEY_KIND_PREFIX + appWidgetId, kind).apply();
    }

    /** Loads the logical widget {@code kind} associated with {@code appWidgetId}, or {@code fallback}. */
    public static String loadWidgetKind(Context context, int appWidgetId, String fallback) {
        return prefs(context).getString(KEY_KIND_PREFIX + appWidgetId, fallback);
    }

    /** Deletes stored state for {@code appWidgetId} when a widget is removed from the launcher. */
    public static void removeWidget(Context context, int appWidgetId) {
        prefs(context)
                .edit()
                .remove(KEY_CONFIG_PREFIX + appWidgetId)
                .remove(KEY_KIND_PREFIX + appWidgetId)
                .apply();
    }

    private static SharedPreferences prefs(Context context) {
        final Context app = context.getApplicationContext();
        return (app != null ? app : context).getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
    }
}
