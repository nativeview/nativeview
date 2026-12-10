/* UnifiedPush D-Bus (spec DBUS_0.3.0) message builders, distributor discovery, and the persisted
 * connector registration (`$XDG_DATA_HOME/nativeview/unifiedpush/<service>.state`). */
#if defined(NV_NOTIFICATIONS_LINUX_HAS_GIO)

#include "internal.h"

#include <glib/gstdio.h>
#include <string.h>

GVariant* nv_linux_up_build_register(const char* service, const char* token,
                                     const char* description, const char* vapid) {
  GVariantBuilder args;
  g_variant_builder_init(&args, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&args, "{sv}", "service", g_variant_new_string(service));
  g_variant_builder_add(&args, "{sv}", "token", g_variant_new_string(token));
  if (description != NULL && description[0] != '\0') {
    g_variant_builder_add(&args, "{sv}", "description", g_variant_new_string(description));
  }
  if (vapid != NULL && vapid[0] != '\0') {
    g_variant_builder_add(&args, "{sv}", "vapid", g_variant_new_string(vapid));
  }
  return g_variant_new("(a{sv})", &args);
}

const gchar* nv_linux_dict_str(GVariant* dict, const char* key) {
  const gchar* out = NULL;
  if (dict == NULL || !g_variant_lookup(dict, key, "&s", &out)) return NULL;
  return out;
}

GBytes* nv_linux_dict_bytes(GVariant* dict, const char* key) {
  if (dict == NULL) return NULL;
  GVariant* value = g_variant_lookup_value(dict, key, G_VARIANT_TYPE_BYTESTRING);
  if (value == NULL) return NULL;
  GBytes* bytes = g_variant_get_data_as_bytes(value);
  g_variant_unref(value);
  return bytes;
}

int32_t nv_linux_up_parse_register_reply(GVariant* reply) {
  if (reply == NULL || !g_variant_is_of_type(reply, G_VARIANT_TYPE("(a{sv})"))) {
    return NV_NOTIFICATIONS_LINUX_IO_ERROR;
  }
  GVariant* dict = g_variant_get_child_value(reply, 0);
  const gchar* success = nv_linux_dict_str(dict, "success");
  const gchar* reason = nv_linux_dict_str(dict, "reason");
  int32_t rc = NV_NOTIFICATIONS_LINUX_IO_ERROR;
  if (g_strcmp0(success, "REGISTRATION_SUCCEEDED") == 0) {
    rc = NV_NOTIFICATIONS_LINUX_OK;
  } else if (g_strcmp0(reason, "VAPID_REQUIRED") == 0) {
    rc = NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  } else if (g_strcmp0(reason, "UNAUTHORIZED") == 0 || g_strcmp0(reason, "ACTION_REQUIRED") == 0) {
    rc = NV_NOTIFICATIONS_LINUX_PERMISSION_DENIED;
  }
  g_variant_unref(dict);
  return rc;
}

gchar* nv_linux_up_pick_distributor(const gchar* const* names, const char* env_choice,
                                    const char* preferred) {
  const gchar* first = NULL;
  size_t count = 0u;
  int env_ok = 0;
  int preferred_ok = 0;
  for (const gchar* const* n = names; n != NULL && *n != NULL; ++n) {
    if (!g_str_has_prefix(*n, NV_LINUX_UP_DISTRIBUTOR_PREFIX)) continue;
    ++count;
    if (first == NULL || strcmp(*n, first) < 0) first = *n;
    if (env_choice != NULL && strcmp(*n, env_choice) == 0) env_ok = 1;
    if (preferred != NULL && strcmp(*n, preferred) == 0) preferred_ok = 1;
  }
  if (count == 0u) return NULL;
  if (count > 1u && env_ok) return g_strdup(env_choice);
  if (count > 1u && preferred_ok) return g_strdup(preferred);
  return g_strdup(first);
}

static void nv_linux_collect_names(GDBusConnection* bus, const char* method, GPtrArray* out) {
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", method, NULL,
      G_VARIANT_TYPE("(as)"), G_DBUS_CALL_FLAGS_NONE, 1500, NULL, NULL);
  if (reply == NULL) return;
  GVariantIter* iter = NULL;
  const gchar* name = NULL;
  g_variant_get(reply, "(as)", &iter);
  while (g_variant_iter_next(iter, "&s", &name)) {
    if (g_str_has_prefix(name, NV_LINUX_UP_DISTRIBUTOR_PREFIX)) g_ptr_array_add(out, g_strdup(name));
  }
  g_variant_iter_free(iter);
  g_variant_unref(reply);
}

gchar* nv_linux_push_distributor(NvNotificationsLinuxHost* host, GDBusConnection* bus) {
  GPtrArray* names = g_ptr_array_new_with_free_func(g_free);
  nv_linux_collect_names(bus, "ListNames", names);
  nv_linux_collect_names(bus, "ListActivatableNames", names);
  g_ptr_array_add(names, NULL);
  pthread_mutex_lock(&host->mu);
  gchar* preferred = g_strdup(host->push.distributor);
  pthread_mutex_unlock(&host->mu);
  gchar* pick = nv_linux_up_pick_distributor((const gchar* const*)names->pdata,
                                             g_getenv("UNIFIEDPUSH_DISTRIBUTOR"), preferred);
  g_free(preferred);
  g_ptr_array_unref(names);
  return pick;
}

/* Persisted state is only meaningful for a stable well-known service name. */
static gchar* nv_linux_push_state_path(const char* service) {
  if (service == NULL || g_dbus_is_unique_name(service)) return NULL;
  gchar* file = g_strconcat(service, ".state", NULL);
  gchar* path = g_build_filename(g_get_user_data_dir(), "nativeview", "unifiedpush", file, NULL);
  g_free(file);
  return path;
}

/* Persists `token\nendpoint\ndistributor\n` (caller holds `mu`). */
void nv_linux_push_save_locked(NvNotificationsLinuxHost* host) {
  gchar* path = nv_linux_push_state_path(host->push.service);
  if (path == NULL) return;
  if (host->push.token == NULL) {
    (void)g_remove(path);
  } else {
    gchar* dir = g_path_get_dirname(path);
    (void)g_mkdir_with_parents(dir, 0700);
    gchar* contents = g_strdup_printf(
        "%s\n%s\n%s\n", host->push.token, host->push.endpoint != NULL ? host->push.endpoint : "",
        host->push.distributor != NULL ? host->push.distributor : "");
    (void)g_file_set_contents_full(path, contents, -1, G_FILE_SET_CONTENTS_CONSISTENT, 0600, NULL);
    g_free(contents);
    g_free(dir);
  }
  g_free(path);
}

static gchar* nv_linux_nonempty_dup(const gchar* s) {
  return (s != NULL && s[0] != '\0') ? g_strdup(s) : NULL;
}

/* Stable connector service name: Flatpak id, `GApplication` id, then a desktop id that is a valid
 * well-known bus name. NULL falls back to the connection's unique name at registration. */
static gchar* nv_linux_push_service_name(NvNotificationsLinuxHost* host) {
  const char* flatpak = g_getenv("FLATPAK_ID");
  if (flatpak != NULL && g_dbus_is_name(flatpak) && !g_dbus_is_unique_name(flatpak)) {
    return g_strdup(flatpak);
  }
  GApplication* app = g_application_get_default();
  const char* app_id = app != NULL ? g_application_get_application_id(app) : NULL;
  if (app_id != NULL && g_application_id_is_valid(app_id)) return g_strdup(app_id);
  if (host->desktop_id != NULL && g_application_id_is_valid(host->desktop_id)) {
    return g_strdup(host->desktop_id);
  }
  return NULL;
}

void nv_linux_push_init(NvNotificationsLinuxHost* host, GDBusConnection* bus) {
  (void)bus;
  gchar* service = nv_linux_push_service_name(host);
  gchar* path = nv_linux_push_state_path(service);
  gchar* contents = NULL;
  gchar** lines = NULL;
  if (path != NULL && g_file_get_contents(path, &contents, NULL, NULL)) {
    lines = g_strsplit(contents, "\n", 4);
  }
  pthread_mutex_lock(&host->mu);
  host->push.service = service;
  if (lines != NULL && lines[0] != NULL && lines[0][0] != '\0' && strlen(lines[0]) <= 100u) {
    host->push.token = g_strdup(lines[0]);
    if (lines[1] != NULL) host->push.endpoint = nv_linux_nonempty_dup(lines[1]);
    if (lines[1] != NULL && lines[2] != NULL) host->push.distributor = nv_linux_nonempty_dup(lines[2]);
  }
  pthread_mutex_unlock(&host->mu);
  g_strfreev(lines);
  g_free(contents);
  g_free(path);
}

int32_t nv_notifications_linux_current_push(NvNotificationsLinuxHost* host,
                                            NvNotifCPushEndpointCb visit, void* ctx) {
  if (host == NULL || visit == NULL) return NV_NOTIFICATIONS_LINUX_INVALID_ARG;
  GDBusConnection* bus = nv_linux_acquire_bus(host);
  if (bus == NULL) return NV_NOTIFICATIONS_LINUX_NOT_FOUND;
  g_object_unref(bus);
  pthread_mutex_lock(&host->mu);
  gchar* endpoint = g_strdup(host->push.endpoint);
  pthread_mutex_unlock(&host->mu);
  if (endpoint == NULL) return NV_NOTIFICATIONS_LINUX_NOT_FOUND;
  visit(ctx, NV_NOTIFICATIONS_LINUX_OK, (const uint8_t*)endpoint, strlen(endpoint));
  g_free(endpoint);
  return NV_NOTIFICATIONS_LINUX_OK;
}

#endif /* NV_NOTIFICATIONS_LINUX_HAS_GIO */
