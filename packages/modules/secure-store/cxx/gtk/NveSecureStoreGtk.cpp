#include "NveSecureStoreGtk.hpp"

#include <gio/gio.h>
#include <nve/secure_store/secure_store_validate.hpp>

#include <cstring>
#include <string>
#include <vector>

namespace nve::secure_store_gtk {

namespace {

constexpr const char* kSecretsBus = "org.freedesktop.secrets";
constexpr const char* kSecretsPath = "/org/freedesktop/secrets";
constexpr const char* kDefaultCollection = "/org/freedesktop/secrets/aliases/default";
constexpr const char* kIfaceService = "org.freedesktop.Secret.Service";
constexpr const char* kIfaceCollection = "org.freedesktop.Secret.Collection";
constexpr const char* kIfaceItem = "org.freedesktop.Secret.Item";
constexpr const char* kIfaceSession = "org.freedesktop.Secret.Session";
constexpr gint kDbusTimeoutMs = 2000;

struct VariantGuard {
  GVariant* ptr = nullptr;
  ~VariantGuard() {
    if (ptr != nullptr) g_variant_unref(ptr);
  }
  VariantGuard() = default;
  explicit VariantGuard(GVariant* p) : ptr(p) {}
  VariantGuard(const VariantGuard&) = delete;
  VariantGuard& operator=(const VariantGuard&) = delete;
};

struct ObjectGuard {
  gpointer ptr = nullptr;
  ~ObjectGuard() {
    if (ptr != nullptr) g_object_unref(ptr);
  }
  ObjectGuard() = default;
  explicit ObjectGuard(gpointer p) : ptr(p) {}
  ObjectGuard(const ObjectGuard&) = delete;
  ObjectGuard& operator=(const ObjectGuard&) = delete;
};

struct ErrorGuard {
  GError* err = nullptr;
  ~ErrorGuard() {
    if (err != nullptr) g_error_free(err);
  }
  ErrorGuard() = default;
  ErrorGuard(const ErrorGuard&) = delete;
  ErrorGuard& operator=(const ErrorGuard&) = delete;
};

bool has_session_dbus_endpoint() noexcept {
  if (const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS"); addr != nullptr && addr[0] != '\0') {
    return true;
  }
  if (const char* runtime = g_getenv("XDG_RUNTIME_DIR"); runtime != nullptr && runtime[0] != '\0') {
    const std::string bus_path = std::string(runtime) + "/bus";
    return g_file_test(bus_path.c_str(), G_FILE_TEST_EXISTS) != FALSE;
  }
  return false;
}

bool is_service_unavailable_error(const GError* err) noexcept {
  if (err == nullptr) return false;
  if (err->domain == G_DBUS_ERROR) {
    return err->code == G_DBUS_ERROR_SERVICE_UNKNOWN ||
           err->code == G_DBUS_ERROR_NAME_HAS_NO_OWNER ||
           err->code == G_DBUS_ERROR_SPAWN_EXEC_FAILED ||
           err->code == G_DBUS_ERROR_SPAWN_CHILD_EXITED ||
           err->code == G_DBUS_ERROR_NO_SERVER ||
           err->code == G_DBUS_ERROR_DISCONNECTED ||
           err->code == G_DBUS_ERROR_UNKNOWN_OBJECT;
  }
  return err->domain == G_IO_ERROR &&
         (err->code == G_IO_ERROR_NOT_FOUND || err->code == G_IO_ERROR_CONNECTION_REFUSED ||
          err->code == G_IO_ERROR_CLOSED || err->code == G_IO_ERROR_TIMED_OUT);
}

[[noreturn]] void throw_dbus_error(const GError* err, const char* fallback_msg) {
  const std::string detail = (err != nullptr && err->message != nullptr) ? err->message : fallback_msg;
  if (is_service_unavailable_error(err)) {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, detail);
  }
  throw nve::host::DirectError(NVE_MOD_IO_ERROR, detail);
}

ObjectGuard connect_session_bus() {
  if (!has_session_dbus_endpoint()) {
    throw nve::host::DirectError(
        NVE_MOD_UNSUPPORTED, "org.freedesktop.secrets session D-Bus unavailable");
  }
  ErrorGuard err;
  GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, &err.err);
  if (conn == nullptr) {
    throw nve::host::DirectError(
        NVE_MOD_UNSUPPORTED,
        err.err && err.err->message ? err.err->message : "session D-Bus connection failed");
  }
  return ObjectGuard(conn);
}

struct SecretSessionGuard {
  GDBusConnection* conn = nullptr;
  std::string path;

  SecretSessionGuard(GDBusConnection* c, std::string p) : conn(c), path(std::move(p)) {}
  ~SecretSessionGuard() {
    if (conn != nullptr && !path.empty()) {
      GVariant* r = g_dbus_connection_call_sync(
          conn, kSecretsBus, path.c_str(), kIfaceSession, "Close", nullptr, nullptr,
          G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, nullptr);
      if (r != nullptr) g_variant_unref(r);
    }
  }
  SecretSessionGuard(const SecretSessionGuard&) = delete;
  SecretSessionGuard& operator=(const SecretSessionGuard&) = delete;
};

SecretSessionGuard open_plain_session(GDBusConnection* conn) {
  ErrorGuard err;
  GVariant* args = g_variant_new("(sv)", "plain", g_variant_new_string(""));
  VariantGuard reply(g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "OpenSession", args,
      G_VARIANT_TYPE("(vo)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
  if (reply.ptr == nullptr) {
    throw_dbus_error(err.err, "org.freedesktop.secrets OpenSession failed");
  }
  GVariant* out_val = nullptr;
  const char* session_path = nullptr;
  g_variant_get(reply.ptr, "(v&o)", &out_val, &session_path);
  if (out_val != nullptr) g_variant_unref(out_val);
  if (session_path == nullptr || session_path[0] == '\0') {
    throw nve::host::DirectError(NVE_MOD_IO_ERROR, "empty Secret Service session path");
  }
  return SecretSessionGuard(conn, std::string(session_path));
}

GVariant* build_attributes_dict(std::string_view service, std::string_view account) {
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("a{ss}"));
  const std::string svc(service);
  const std::string acc(account);
  g_variant_builder_add(&b, "{ss}", "nve_app", "nve");
  g_variant_builder_add(&b, "{ss}", "service", svc.c_str());
  g_variant_builder_add(&b, "{ss}", "account", acc.c_str());
  return g_variant_builder_end(&b);
}

struct SearchResult {
  std::vector<std::string> unlocked;
  std::vector<std::string> locked;
};

SearchResult search_items(GDBusConnection* conn, std::string_view service, std::string_view account) {
  ErrorGuard err;
  GVariant* attrs = build_attributes_dict(service, account);
  GVariant* params = g_variant_new("(@a{ss})", attrs);
  VariantGuard reply(g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "SearchItems", params,
      G_VARIANT_TYPE("(aoao)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
  if (reply.ptr == nullptr) {
    throw_dbus_error(err.err, "Secret Service SearchItems failed");
  }
  SearchResult out;
  GVariantIter* unlocked_it = nullptr;
  GVariantIter* locked_it = nullptr;
  g_variant_get(reply.ptr, "(aoao)", &unlocked_it, &locked_it);
  const char* path = nullptr;
  if (unlocked_it != nullptr) {
    while (g_variant_iter_loop(unlocked_it, "&o", &path)) {
      if (path != nullptr) out.unlocked.emplace_back(path);
    }
    g_variant_iter_free(unlocked_it);
  }
  if (locked_it != nullptr) {
    while (g_variant_iter_loop(locked_it, "&o", &path)) {
      if (path != nullptr) out.locked.emplace_back(path);
    }
    g_variant_iter_free(locked_it);
  }
  return out;
}

bool is_noop_prompt_path(const char* prompt) noexcept {
  return prompt == nullptr || prompt[0] == '\0' || std::strcmp(prompt, "/") == 0;
}

bool try_unlock_object(GDBusConnection* conn, const char* object_path) {
  if (conn == nullptr || object_path == nullptr || object_path[0] == '\0') return false;
  GVariantBuilder b;
  g_variant_builder_init(&b, G_VARIANT_TYPE("ao"));
  g_variant_builder_add(&b, "o", object_path);
  ErrorGuard err;
  VariantGuard unlock_reply(g_dbus_connection_call_sync(
      conn, kSecretsBus, kSecretsPath, kIfaceService, "Unlock",
      g_variant_new("(@ao)", g_variant_builder_end(&b)), G_VARIANT_TYPE("(aoo)"),
      G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
  if (unlock_reply.ptr == nullptr) {
    throw_dbus_error(err.err, "Secret Service Unlock failed");
  }
  GVariantIter* unlocked_it = nullptr;
  const char* prompt = nullptr;
  g_variant_get(unlock_reply.ptr, "(ao&o)", &unlocked_it, &prompt);
  bool unlocked = false;
  const char* p = nullptr;
  if (unlocked_it != nullptr) {
    while (g_variant_iter_loop(unlocked_it, "&o", &p)) {
      // `Service.Unlock` resolves alias paths (e.g. `/org/freedesktop/secrets/aliases/default`) to
      // canonical collection paths (e.g. `/org/freedesktop/secrets/collection/login`), so any
      // non-empty canonical path paired with a noop prompt confirms unlock succeeded.
      if (p != nullptr && p[0] != '\0' && std::strcmp(p, "/") != 0) unlocked = true;
    }
    g_variant_iter_free(unlocked_it);
  }
  return unlocked && is_noop_prompt_path(prompt);
}

}  // namespace

std::optional<std::vector<uint8_t>> GtkSecureStoreHost::get(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  ObjectGuard conn_guard = connect_session_bus();
  auto* conn = G_DBUS_CONNECTION(conn_guard.ptr);
  SecretSessionGuard session = open_plain_session(conn);

  const SearchResult found = search_items(conn, service, account);
  std::string item_path;
  if (!found.unlocked.empty()) {
    item_path = found.unlocked.front();
  } else if (!found.locked.empty()) {
    // Attempt non-interactive unlock of the locked item.
    if (!try_unlock_object(conn, found.locked.front().c_str())) {
      throw nve::host::DirectError(
          NVE_MOD_PERMISSION_DENIED, "Secret Service keyring is locked and requires interactive unlock");
    }
    item_path = found.locked.front();
  } else {
    return std::nullopt;
  }

  ErrorGuard err;
  VariantGuard secret_reply(g_dbus_connection_call_sync(
      conn, kSecretsBus, item_path.c_str(), kIfaceItem, "GetSecret",
      g_variant_new("(o)", session.path.c_str()), G_VARIANT_TYPE("((oayays))"),
      G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
  if (secret_reply.ptr == nullptr) {
    throw_dbus_error(err.err, "Secret Service GetSecret failed");
  }

  VariantGuard tuple(g_variant_get_child_value(secret_reply.ptr, 0u));
  VariantGuard value_bytes(g_variant_get_child_value(tuple.ptr, 2u));
  gsize n_bytes = 0u;
  const gconstpointer raw = g_variant_get_fixed_array(value_bytes.ptr, &n_bytes, sizeof(uint8_t));
  std::vector<uint8_t> out;
  if (raw != nullptr && n_bytes > 0u) {
    out.resize(n_bytes);
    std::memcpy(out.data(), raw, n_bytes);
  }
  return out;
}

void GtkSecureStoreHost::set(
    NveSurfaceToken /*surface*/,
    std::string_view service,
    std::string_view account,
    std::span<const uint8_t> secret) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  ObjectGuard conn_guard = connect_session_bus();
  auto* conn = G_DBUS_CONNECTION(conn_guard.ptr);
  SecretSessionGuard session = open_plain_session(conn);

  const std::string label = "nve:" + std::string(service) + "/" + std::string(account);
  const auto invoke_create = [&]() -> std::pair<std::string, std::string> {
    GVariantBuilder props;
    g_variant_builder_init(&props, G_VARIANT_TYPE("a{sv}"));
    g_variant_builder_add(&props, "{sv}", "org.freedesktop.Secret.Item.Label",
                          g_variant_new_string(label.c_str()));
    g_variant_builder_add(&props, "{sv}", "org.freedesktop.Secret.Item.Attributes",
                          build_attributes_dict(service, account));

    GVariant* empty_params = g_variant_new_fixed_array(G_VARIANT_TYPE_BYTE, nullptr, 0u, 1u);
    GVariant* secret_val = g_variant_new_fixed_array(
        G_VARIANT_TYPE_BYTE, secret.empty() ? nullptr : secret.data(), secret.size(), 1u);
    GVariant* secret_struct = g_variant_new(
        "(o@ay@ays)", session.path.c_str(), empty_params, secret_val, "application/octet-stream");

    ErrorGuard err;
    VariantGuard reply(g_dbus_connection_call_sync(
        conn, kSecretsBus, kDefaultCollection, kIfaceCollection, "CreateItem",
        g_variant_new("(@a{sv}@(oayays)b)", g_variant_builder_end(&props), secret_struct, TRUE),
        G_VARIANT_TYPE("(oo)"), G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
    if (reply.ptr == nullptr) {
      throw_dbus_error(err.err, "Secret Service CreateItem failed");
    }
    const char* item_path = nullptr;
    const char* prompt_path = nullptr;
    g_variant_get(reply.ptr, "(&o&o)", &item_path, &prompt_path);
    return {item_path ? std::string(item_path) : std::string(),
            prompt_path ? std::string(prompt_path) : std::string()};
  };

  auto [item_path, prompt_path] = invoke_create();
  if (is_noop_prompt_path(item_path.c_str()) || !is_noop_prompt_path(prompt_path.c_str())) {
    if (!try_unlock_object(conn, kDefaultCollection)) {
      throw nve::host::DirectError(
          NVE_MOD_PERMISSION_DENIED,
          "Secret Service default collection is locked and requires interactive unlock");
    }
    std::tie(item_path, prompt_path) = invoke_create();
    if (is_noop_prompt_path(item_path.c_str()) || !is_noop_prompt_path(prompt_path.c_str())) {
      throw nve::host::DirectError(
          NVE_MOD_PERMISSION_DENIED,
          "Secret Service CreateItem requires interactive unlock prompt");
    }
  }
}

bool GtkSecureStoreHost::delete_(
    NveSurfaceToken /*surface*/, std::string_view service, std::string_view account) {
  nve::secure_store_cxx::validate_secure_store_key(service, account);
  ObjectGuard conn_guard = connect_session_bus();
  auto* conn = G_DBUS_CONNECTION(conn_guard.ptr);
  const SearchResult found = search_items(conn, service, account);
  if (found.unlocked.empty() && found.locked.empty()) return false;

  std::vector<std::string> targets;
  targets.reserve(found.unlocked.size() + found.locked.size());
  targets.insert(targets.end(), found.unlocked.begin(), found.unlocked.end());
  for (const std::string& locked_path : found.locked) {
    if (!try_unlock_object(conn, locked_path.c_str())) {
      throw nve::host::DirectError(
          NVE_MOD_PERMISSION_DENIED,
          "Secret Service item is locked and requires interactive unlock");
    }
    targets.push_back(locked_path);
  }

  bool deleted_any = false;
  for (const std::string& path : targets) {
    ErrorGuard err;
    VariantGuard reply(g_dbus_connection_call_sync(
        conn, kSecretsBus, path.c_str(), kIfaceItem, "Delete", nullptr, G_VARIANT_TYPE("(o)"),
        G_DBUS_CALL_FLAGS_NONE, kDbusTimeoutMs, nullptr, &err.err));
    if (reply.ptr == nullptr) {
      throw_dbus_error(err.err, "Secret Service Item.Delete failed");
    }
    const char* prompt_path = nullptr;
    g_variant_get(reply.ptr, "(&o)", &prompt_path);
    if (!is_noop_prompt_path(prompt_path)) {
      throw nve::host::DirectError(
          NVE_MOD_PERMISSION_DENIED,
          "Secret Service Item.Delete requires interactive unlock prompt");
    }
    deleted_any = true;
  }
  return deleted_any;
}

}  // namespace nve::secure_store_gtk
