#include "nve_secure_store_linux_core.h"

#include <stdlib.h>
#include <string.h>

#if defined(NVE_SECURE_STORE_LINUX_HAS_GIO)
#include <gio/gio.h>
#endif

static int32_t validate_linux_key(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len) {
  if (service == NULL || service_len == 0u || account == NULL || account_len == 0u) {
    return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  }
  if (memchr(service, 0, service_len) != NULL || memchr(account, 0, account_len) != NULL) {
    return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  }
  return NVE_SECURE_STORE_LINUX_OK;
}

#if defined(NVE_SECURE_STORE_LINUX_HAS_GIO)

static const char kSecretsBus[] = "org.freedesktop.secrets";
static const char kSecretsPath[] = "/org/freedesktop/secrets";
static const char kDefaultCollection[] = "/org/freedesktop/secrets/aliases/default";
static const char kIfaceService[] = "org.freedesktop.Secret.Service";
static const char kIfaceCollection[] = "org.freedesktop.Secret.Collection";
static const char kIfaceItem[] = "org.freedesktop.Secret.Item";
static const char kIfaceSession[] = "org.freedesktop.Secret.Session";
static const gint kDbusTimeoutMs = 2000;

static char* dup_nul_terminated(const uint8_t* ptr, size_t len) {
  char* out = (char*)malloc(len + 1u);
  if (out == NULL) return NULL;
  if (len > 0u) memcpy(out, ptr, len);
  out[len] = '\0';
  return out;
}

static gboolean has_session_dbus_endpoint(void) {
  const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS");
  if (addr != NULL && addr[0] != '\0') return TRUE;
  const char* runtime = g_getenv("XDG_RUNTIME_DIR");
  if (runtime != NULL && runtime[0] != '\0') {
    gchar* bus_path = g_build_filename(runtime, "bus", NULL);
    const gboolean exists = bus_path != NULL && g_file_test(bus_path, G_FILE_TEST_EXISTS);
    g_free(bus_path);
    return exists;
  }
  return FALSE;
}

static int32_t map_dbus_error(const GError* err) {
  if (err == NULL) return NVE_SECURE_STORE_LINUX_IO_ERROR;
  if (err->domain == G_DBUS_ERROR) {
    switch (err->code) {
      case G_DBUS_ERROR_SERVICE_UNKNOWN:
      case G_DBUS_ERROR_NAME_HAS_NO_OWNER:
      case G_DBUS_ERROR_SPAWN_EXEC_FAILED:
      case G_DBUS_ERROR_SPAWN_CHILD_EXITED:
      case G_DBUS_ERROR_NO_SERVER:
      case G_DBUS_ERROR_DISCONNECTED:
      case G_DBUS_ERROR_UNKNOWN_OBJECT:
        return NVE_SECURE_STORE_LINUX_UNSUPPORTED;
      default:
        return NVE_SECURE_STORE_LINUX_IO_ERROR;
    }
  }
  if (err->domain == G_IO_ERROR &&
      (err->code == G_IO_ERROR_NOT_FOUND || err->code == G_IO_ERROR_CONNECTION_REFUSED ||
       err->code == G_IO_ERROR_CLOSED || err->code == G_IO_ERROR_TIMED_OUT)) {
    return NVE_SECURE_STORE_LINUX_UNSUPPORTED;
  }
  return NVE_SECURE_STORE_LINUX_IO_ERROR;
}

static GDBusConnection* connect_session_bus(int32_t* out_rc) {
  if (!has_session_dbus_endpoint()) {
    *out_rc = NVE_SECURE_STORE_LINUX_UNSUPPORTED;
    return NULL;
  }
  GError* err = NULL;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, &err);
  if (conn == NULL) {
    if (err != NULL) g_error_free(err);
    *out_rc = NVE_SECURE_STORE_LINUX_UNSUPPORTED;
    return NULL;
  }
  *out_rc = NVE_SECURE_STORE_LINUX_OK;
  return conn;
}

static int32_t open_plain_session(GDBusConnection* conn, gchar** out_path) {
  *out_path = NULL;
  GError* err = NULL;
  GVariant* args = g_variant_new("(sv)", "plain", g_variant_new_string(""));
  GVariant* reply = g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "OpenSession", args,
      G_VARIANT_TYPE("(vo)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
  if (reply == NULL) {
    const int32_t rc = map_dbus_error(err);
    if (err != NULL) g_error_free(err);
    return rc;
  }
  GVariant* out_val = NULL;
  const char* session_path = NULL;
  g_variant_get(reply, "(v&o)", &out_val, &session_path);
  if (out_val != NULL) g_variant_unref(out_val);
  if (session_path == NULL || session_path[0] == '\0') {
    g_variant_unref(reply);
    return NVE_SECURE_STORE_LINUX_IO_ERROR;
  }
  *out_path = g_strdup(session_path);
  g_variant_unref(reply);
  return (*out_path != NULL) ? NVE_SECURE_STORE_LINUX_OK : NVE_SECURE_STORE_LINUX_INTERNAL_ERROR;
}

static void close_plain_session(GDBusConnection* conn, gchar* session_path) {
  if (conn != NULL && session_path != NULL && session_path[0] != '\0') {
    GVariant* r = g_dbus_connection_call_sync(
        conn, kSecretsBus, session_path, kIfaceSession, "Close", NULL, NULL,
        G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, NULL);
    if (r != NULL) g_variant_unref(r);
  }
  g_free(session_path);
}

static GVariant* build_attributes_dict(const char* service, const char* account) {
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("a{ss}"));
  g_variant_builder_add(&b, "{ss}", "nve_app", "nve");
  g_variant_builder_add(&b, "{ss}", "service", service);
  g_variant_builder_add(&b, "{ss}", "account", account);
  return g_variant_builder_end(&b);
}

static int32_t search_items(
    GDBusConnection* conn,
    const char* service,
    const char* account,
    GPtrArray** out_unlocked,
    GPtrArray** out_locked) {
  *out_unlocked = g_ptr_array_new_with_free_func(g_free);
  *out_locked = g_ptr_array_new_with_free_func(g_free);
  GError* err = NULL;
  GVariant* attrs = build_attributes_dict(service, account);
  GVariant* params = g_variant_new("(@a{ss})", attrs);
  GVariant* reply = g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "SearchItems", params,
      G_VARIANT_TYPE("(aoao)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
  if (reply == NULL) {
    const int32_t rc = map_dbus_error(err);
    if (err != NULL) g_error_free(err);
    g_ptr_array_unref(*out_unlocked);
    g_ptr_array_unref(*out_locked);
    *out_unlocked = NULL;
    *out_locked = NULL;
    return rc;
  }
  GVariantIter* unlocked_it = NULL;
  GVariantIter* locked_it = NULL;
  g_variant_get(reply, "(aoao)", &unlocked_it, &locked_it);
  const char* path = NULL;
  if (unlocked_it != NULL) {
    while (g_variant_iter_loop(unlocked_it, "&o", &path)) {
      if (path != NULL) g_ptr_array_add(*out_unlocked, g_strdup(path));
    }
    g_variant_iter_free(unlocked_it);
  }
  if (locked_it != NULL) {
    while (g_variant_iter_loop(locked_it, "&o", &path)) {
      if (path != NULL) g_ptr_array_add(*out_locked, g_strdup(path));
    }
    g_variant_iter_free(locked_it);
  }
  g_variant_unref(reply);
  return NVE_SECURE_STORE_LINUX_OK;
}

static gboolean is_noop_prompt_path(const char* prompt) {
  return prompt == NULL || prompt[0] == '\0' || strcmp(prompt, "/") == 0;
}

static int32_t try_unlock_object(GDBusConnection* conn, const char* object_path, gboolean* out_unlocked) {
  *out_unlocked = FALSE;
  if (conn == NULL || object_path == NULL || object_path[0] == '\0') {
    return NVE_SECURE_STORE_LINUX_OK;
  }
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("ao"));
  g_variant_builder_add(&b, "o", object_path);
  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "Unlock",
      g_variant_new("(@ao)", g_variant_builder_end(&b)), G_VARIANT_TYPE("(aoo)"),
      G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
  if (reply == NULL) {
    const int32_t rc = map_dbus_error(err);
    if (err != NULL) g_error_free(err);
    return rc;
  }
  GVariantIter* unlocked_it = NULL;
  const char* prompt = NULL;
  g_variant_get(reply, "(ao&o)", &unlocked_it, &prompt);
  gboolean unlocked = FALSE;
  const char* p = NULL;
  if (unlocked_it != NULL) {
    while (g_variant_iter_loop(unlocked_it, "&o", &p)) {
      if (p != NULL && p[0] != '\0' && strcmp(p, "/") != 0) unlocked = TRUE;
    }
    g_variant_iter_free(unlocked_it);
  }
  *out_unlocked = unlocked && is_noop_prompt_path(prompt);
  g_variant_unref(reply);
  return NVE_SECURE_STORE_LINUX_OK;
}

static int32_t invoke_create_item(
    GDBusConnection* conn,
    const char* session_path,
    const char* label,
    const char* service,
    const char* account,
    const uint8_t* secret,
    size_t secret_len,
    gboolean* out_needs_unlock) {
  *out_needs_unlock = FALSE;
  GVariantBuilder props;
  g_variant_builder_init(&props, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&props, "{sv}", "org.freedesktop.Secret.Item.Label",
                        g_variant_new_string(label));
  g_variant_builder_add(&props, "{sv}", "org.freedesktop.Secret.Item.Attributes",
                        build_attributes_dict(service, account));

  GVariant* empty_params = g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, NULL, 0u, 1u);
  GVariant* secret_val = g_variant_new_fixed_array(
      G_VARIANT_TYPE_BYTE, secret_len > 0u ? secret : NULL, (gsize)secret_len, 1u);
  GVariant* secret_struct = g_variant_new(
      "(o@ay@ays)", session_path, empty_params, secret_val, "application/octet-stream");

  GError* err = NULL;
  GVariant* reply = g_dbus_connection_call_sync(
      conn, kSecretsBus, kDefaultCollection, kIfaceCollection, "CreateItem",
      g_variant_new("(@a{sv}@(oayays)b)", g_variant_builder_end(&props), secret_struct, TRUE),
      G_VARIANT_TYPE("(oo)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
  if (reply == NULL) {
    const int32_t rc = map_dbus_error(err);
    if (err != NULL) g_error_free(err);
    return rc;
  }
  const char* item_path = NULL;
  const char* prompt_path = NULL;
  g_variant_get(reply, "(&o&o)", &item_path, &prompt_path);
  *out_needs_unlock = is_noop_prompt_path(item_path) || !is_noop_prompt_path(prompt_path);
  g_variant_unref(reply);
  return NVE_SECURE_STORE_LINUX_OK;
}

int32_t nve_secure_store_linux_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_linux_bytes_cb on_bytes,
    void* ctx) {
  if (on_bytes == NULL) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;

  GDBusConnection* conn = connect_session_bus(&rc);
  if (conn == NULL) return rc;

  char* svc = dup_nul_terminated(service, service_len);
  char* acc = dup_nul_terminated(account, account_len);
  gchar* session_path = NULL;
  GPtrArray* unlocked = NULL;
  GPtrArray* locked = NULL;

  if (svc == NULL || acc == NULL) {
    rc = NVE_SECURE_STORE_LINUX_INTERNAL_ERROR;
    goto cleanup;
  }

  rc = open_plain_session(conn, &session_path);
  if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;

  rc = search_items(conn, svc, acc, &unlocked, &locked);
  if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;

  const char* item_path = NULL;
  if (unlocked->len > 0u) {
    item_path = (const char*)g_ptr_array_index(unlocked, 0u);
  } else if (locked->len > 0u) {
    const char* locked_path = (const char*)g_ptr_array_index(locked, 0u);
    gboolean did_unlock = FALSE;
    rc = try_unlock_object(conn, locked_path, &did_unlock);
    if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;
    if (!did_unlock) {
      rc = NVE_SECURE_STORE_LINUX_PERMISSION_DENIED;
      goto cleanup;
    }
    item_path = locked_path;
  } else {
    rc = NVE_SECURE_STORE_LINUX_OK_NONE;
    goto cleanup;
  }

  GError* err = NULL;
  GVariant* secret_reply = g_dbus_connection_call_sync(
      conn, kSecretsBus, item_path, kIfaceItem, "GetSecret",
      g_variant_new("(o)", session_path), G_VARIANT_TYPE("((oayays))"),
      G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
  if (secret_reply == NULL) {
    rc = map_dbus_error(err);
    if (err != NULL) g_error_free(err);
    goto cleanup;
  }

  GVariant* tuple = g_variant_get_child_value(secret_reply, 0u);
  GVariant* value_bytes = g_variant_get_child_value(tuple, 2u);
  gsize n_bytes = 0u;
  gconstpointer raw = g_variant_get_fixed_array(value_bytes, &n_bytes, sizeof(uint8_t));
  static const uint8_t kEmpty = 0u;
  on_bytes(ctx, (raw != NULL && n_bytes > 0u) ? (const uint8_t*)raw : &kEmpty, (size_t)n_bytes);

  g_variant_unref(value_bytes);
  g_variant_unref(tuple);
  g_variant_unref(secret_reply);
  rc = NVE_SECURE_STORE_LINUX_OK;

cleanup:
  if (unlocked != NULL) g_ptr_array_unref(unlocked);
  if (locked != NULL) g_ptr_array_unref(locked);
  close_plain_session(conn, session_path);
  free(acc);
  free(svc);
  g_object_unref(conn);
  return rc;
}

int32_t nve_secure_store_linux_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len) {
  if (secret == NULL && secret_len > 0u) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;

  GDBusConnection* conn = connect_session_bus(&rc);
  if (conn == NULL) return rc;

  char* svc = dup_nul_terminated(service, service_len);
  char* acc = dup_nul_terminated(account, account_len);
  gchar* label = NULL;
  gchar* session_path = NULL;

  if (svc == NULL || acc == NULL) {
    rc = NVE_SECURE_STORE_LINUX_INTERNAL_ERROR;
    goto cleanup;
  }
  label = g_strdup_printf("nve:%s/%s", svc, acc);
  if (label == NULL) {
    rc = NVE_SECURE_STORE_LINUX_INTERNAL_ERROR;
    goto cleanup;
  }

  rc = open_plain_session(conn, &session_path);
  if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;

  gboolean needs_unlock = FALSE;
  rc = invoke_create_item(
      conn, session_path, label, svc, acc, secret, secret_len, &needs_unlock);
  if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;

  if (needs_unlock) {
    gboolean did_unlock = FALSE;
    rc = try_unlock_object(conn, kDefaultCollection, &did_unlock);
    if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;
    if (!did_unlock) {
      rc = NVE_SECURE_STORE_LINUX_PERMISSION_DENIED;
      goto cleanup;
    }
    rc = invoke_create_item(
        conn, session_path, label, svc, acc, secret, secret_len, &needs_unlock);
    if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;
    if (needs_unlock) {
      rc = NVE_SECURE_STORE_LINUX_PERMISSION_DENIED;
      goto cleanup;
    }
  }
  rc = NVE_SECURE_STORE_LINUX_OK;

cleanup:
  close_plain_session(conn, session_path);
  g_free(label);
  free(acc);
  free(svc);
  g_object_unref(conn);
  return rc;
}

int32_t nve_secure_store_linux_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted) {
  if (out_deleted == NULL) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  *out_deleted = 0u;
  int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;

  GDBusConnection* conn = connect_session_bus(&rc);
  if (conn == NULL) return rc;

  char* svc = dup_nul_terminated(service, service_len);
  char* acc = dup_nul_terminated(account, account_len);
  GPtrArray* unlocked = NULL;
  GPtrArray* locked = NULL;
  GPtrArray* targets = NULL;

  if (svc == NULL || acc == NULL) {
    rc = NVE_SECURE_STORE_LINUX_INTERNAL_ERROR;
    goto cleanup;
  }

  rc = search_items(conn, svc, acc, &unlocked, &locked);
  if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;

  if (unlocked->len == 0u && locked->len == 0u) {
    rc = NVE_SECURE_STORE_LINUX_OK;
    goto cleanup;
  }

  targets = g_ptr_array_new();
  for (guint i = 0u; i < unlocked->len; ++i) {
    g_ptr_array_add(targets, g_ptr_array_index(unlocked, i));
  }
  for (guint i = 0u; i < locked->len; ++i) {
    const char* locked_path = (const char*)g_ptr_array_index(locked, i);
    gboolean did_unlock = FALSE;
    rc = try_unlock_object(conn, locked_path, &did_unlock);
    if (rc != NVE_SECURE_STORE_LINUX_OK) goto cleanup;
    if (!did_unlock) {
      rc = NVE_SECURE_STORE_LINUX_PERMISSION_DENIED;
      goto cleanup;
    }
    g_ptr_array_add(targets, (gpointer)locked_path);
  }

  for (guint i = 0u; i < targets->len; ++i) {
    const char* path = (const char*)g_ptr_array_index(targets, i);
    GError* err = NULL;
    GVariant* reply = g_dbus_connection_call_sync(
        conn, kSecretsBus, path, kIfaceItem, "Delete", NULL, G_VARIANT_TYPE("(o)"),
        G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, NULL, &err);
    if (reply == NULL) {
      rc = map_dbus_error(err);
      if (err != NULL) g_error_free(err);
      goto cleanup;
    }
    const char* prompt_path = NULL;
    g_variant_get(reply, "(&o)", &prompt_path);
    const gboolean needs_prompt = !is_noop_prompt_path(prompt_path);
    g_variant_unref(reply);
    if (needs_prompt) {
      rc = NVE_SECURE_STORE_LINUX_PERMISSION_DENIED;
      goto cleanup;
    }
    *out_deleted = 1u;
  }
  rc = NVE_SECURE_STORE_LINUX_OK;

cleanup:
  if (targets != NULL) g_ptr_array_unref(targets);
  if (unlocked != NULL) g_ptr_array_unref(unlocked);
  if (locked != NULL) g_ptr_array_unref(locked);
  free(acc);
  free(svc);
  g_object_unref(conn);
  return rc;
}

#else

int32_t nve_secure_store_linux_get(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    nve_secure_store_linux_bytes_cb on_bytes,
    void* ctx) {
  (void)ctx;
  if (on_bytes == NULL) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  const int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;
  return NVE_SECURE_STORE_LINUX_UNSUPPORTED;
}

int32_t nve_secure_store_linux_set(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    const uint8_t* secret,
    size_t secret_len) {
  if (secret == NULL && secret_len > 0u) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  const int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;
  return NVE_SECURE_STORE_LINUX_UNSUPPORTED;
}

int32_t nve_secure_store_linux_delete(
    const uint8_t* service,
    size_t service_len,
    const uint8_t* account,
    size_t account_len,
    uint8_t* out_deleted) {
  if (out_deleted == NULL) return NVE_SECURE_STORE_LINUX_INVALID_ARG;
  *out_deleted = 0u;
  const int32_t rc = validate_linux_key(service, service_len, account, account_len);
  if (rc != NVE_SECURE_STORE_LINUX_OK) return rc;
  return NVE_SECURE_STORE_LINUX_UNSUPPORTED;
}

#endif
