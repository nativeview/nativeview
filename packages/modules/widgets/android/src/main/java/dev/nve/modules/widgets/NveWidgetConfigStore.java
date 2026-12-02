package dev.nve.modules.widgets;

import android.content.ComponentName;
import android.content.Context;
import android.content.SharedPreferences;
import java.nio.charset.StandardCharsets;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * {@link SharedPreferences}-backed persistence for Android {@code appWidgetId -> (kind, configId)}
 * mappings and process-registered {@link NveAppWidgetProvider} components.
 */
public final class NveWidgetConfigStore {
    private static final String PREFS_NAME = "nve_widgets_config_store";
    private static final String KEY_CONFIG_PREFIX = "cfg_";
    private static final String KEY_KIND_PREFIX = "kind_";

    private static final Map<ComponentName, String> REGISTERED_PROVIDERS =
            Collections.synchronizedMap(new LinkedHashMap<>());

    private NveWidgetConfigStore() {}

    /** Registers a widget provider component with its logical widget {@code kind}. */
    public static void registerProvider(ComponentName component, String kind) {
        if (component != null && kind != null && !kind.isEmpty()) {
            REGISTERED_PROVIDERS.put(component, kind);
        }
    }

    /** Clears process-level provider registrations (intended for tests). */
    public static void clearRegisteredProviders() {
        REGISTERED_PROVIDERS.clear();
    }

    /** Returns an immutable snapshot of registered {@code (ComponentName -> kind)} providers. */
    public static Map<ComponentName, String> registeredProviders() {
        synchronized (REGISTERED_PROVIDERS) {
            return Collections.unmodifiableMap(new LinkedHashMap<>(REGISTERED_PROVIDERS));
        }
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
