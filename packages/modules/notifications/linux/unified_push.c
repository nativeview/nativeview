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

static void nv_linux_collect_names(GDBusConnection* bus, const char* method, GPtrArray* out,
                                   GCancellable* cancel) {
  GVariant* reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", method, NULL,
      G_VARIANT_TYPE("(as)"), G_DBUS_CALL_FLAGS_NONE, 1500, cancel, NULL);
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
  nv_linux_collect_names(bus, "ListNames", names, host->bus_cancel);
  nv_linux_collect_names(bus, "ListActivatableNames", names, host->bus_cancel);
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

/* Persisted state is keyed by the stable application id (never by a unique bus name). */
static gchar* nv_linux_push_state_path(const char* app_id) {
  if (app_id == NULL) return NULL;
  gchar* file = g_strconcat(app_id, ".state", NULL);
  gchar* path = g_build_filename(g_get_user_data_dir(), "nativeview", "unifiedpush", file, NULL);
  g_free(file);
  return path;
}

int nv_linux_up_token_valid(const char* token) {
  return token != NULL &&
         nv_notif_validate_identifier((const uint8_t*)token, strlen(token), NV_LINUX_UP_TOKEN_MAX_BYTES);
}

int nv_linux_up_endpoint_valid(const char* endpoint) {
  if (endpoint == NULL) return 0;
  const size_t len = strlen(endpoint);
  if (len > NV_LINUX_UP_ENDPOINT_MAX_BYTES ||
      !nv_notif_validate_url((const uint8_t*)endpoint, len)) {
    return 0;
  }
  /* Push endpoints are HTTP(S) URLs with a host (`http://` only for local test distributors). */
  const char* host = g_str_has_prefix(endpoint, "https://") ? endpoint + 8
                     : g_str_has_prefix(endpoint, "http://") ? endpoint + 7 : NULL;
  return host != NULL && host[0] != '\0' && host[0] != '/' && host[0] != '?' && host[0] != '#';
}

int nv_linux_up_distributor_valid(const char* name) {
  return name != NULL && g_str_has_prefix(name, NV_LINUX_UP_DISTRIBUTOR_PREFIX) &&
         name[strlen(NV_LINUX_UP_DISTRIBUTOR_PREFIX)] != '\0' && g_dbus_is_name(name) &&
         !g_dbus_is_unique_name(name);
}

/* Persists `token\nendpoint\ndistributor\n` from a snapshot taken under `mu`; the disk I/O runs
 * outside the lock (only the worker thread writes the state file). */
void nv_linux_push_save(NvNotificationsLinuxHost* host) {
  pthread_mutex_lock(&host->mu);
  gchar* path = nv_linux_push_state_path(host->push.app_id);
  gchar* contents = (path != NULL && host->push.token != NULL)
                        ? g_strdup_printf("%s\n%s\n%s\n", host->push.token,
                                          host->push.endpoint != NULL ? host->push.endpoint : "",
                                          host->push.distributor != NULL ? host->push.distributor : "")
                        : NULL;
  pthread_mutex_unlock(&host->mu);
  if (path == NULL) return;
  if (contents == NULL) {
    (void)g_remove(path);
  } else {
    gchar* dir = g_path_get_dirname(path);
    (void)g_mkdir_with_parents(dir, 0700);
    (void)g_file_set_contents_full(path, contents, -1, G_FILE_SET_CONTENTS_CONSISTENT, 0600, NULL);
    g_free(dir);
  }
  g_free(contents);
  g_free(path);
}

/* Stable connector service name: Flatpak id, `GApplication` id, then a desktop id that is a valid
 * well-known bus name. NULL falls back to the connection's unique name at registration. */
static gchar* nv_linux_push_service_name(NvNotificationsLinuxHost* host) {
  const char* flatpak = g_getenv("FLATPAK_ID");
  if (flatpak != NULL && g_application_id_is_valid(flatpak)) return g_strdup(flatpak);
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
  GBytes* raw = nv_linux_read_file(path, NV_LINUX_UP_STATE_MAX_BYTES);
  gchar** lines = NULL;
  if (raw != NULL) {
    gsize len = 0u;
    const gchar* data = (const gchar*)g_bytes_get_data(raw, &len);
    if (g_utf8_validate_len(data, len, NULL) && memchr(data, 0, len) == NULL) {
      gchar* text = g_strndup(data, len);
      lines = g_strsplit(text, "\n", 4);
      g_free(text);
    }
    g_bytes_unref(raw);
  }
  /* Every field is re-validated: the file is user-writable and feeds D-Bus calls. */
  const int ok = lines != NULL && g_strv_length(lines) >= 3u && nv_linux_up_token_valid(lines[0]) &&
                 (lines[1][0] == '\0' || nv_linux_up_endpoint_valid(lines[1])) &&
                 (lines[2][0] == '\0' || nv_linux_up_distributor_valid(lines[2]));
  pthread_mutex_lock(&host->mu);
  host->push.app_id = service;
  host->push.service = g_strdup(service);
  if (ok) {
    host->push.token = g_strdup(lines[0]);
    host->push.endpoint = lines[1][0] != '\0' ? g_strdup(lines[1]) : NULL;
    host->push.distributor = lines[2][0] != '\0' ? g_strdup(lines[2]) : NULL;
  }
  pthread_mutex_unlock(&host->mu);
  g_strfreev(lines);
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
