// GLib / GObject helpers shared by GTK4 hosts and the GTK / GIO OS module leaves (no GTK
// dependency: the Qt leaves reuse them with GIO only on Linux).
#pragma once

#include <glib-object.h>
#include <glib.h>

#include <type_traits>

namespace nve::os_modules {

/// Casts a typed C callback to GLib's `GCallback` without `-Wcast-function-type`.
template <typename Fn>
  requires(std::is_pointer_v<Fn> && std::is_function_v<std::remove_pointer_t<Fn>>)
[[nodiscard]] inline GCallback to_gcallback(Fn fn) noexcept {
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wcast-function-type"
#endif
  const GCallback cb = G_CALLBACK(fn);
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif
  return cb;
}

/// `true` when a D-Bus session bus is reachable without autolaunching one:
/// `DBUS_SESSION_BUS_ADDRESS` is set, or `$XDG_RUNTIME_DIR/bus` exists.
[[nodiscard]] inline bool has_session_dbus_endpoint() noexcept {
  if (const char* addr = g_getenv("DBUS_SESSION_BUS_ADDRESS"); addr != nullptr && addr[0] != '\0') {
    return true;
  }
  if (const char* runtime = g_getenv("XDG_RUNTIME_DIR"); runtime != nullptr && runtime[0] != '\0') {
    gchar* bus_path = g_build_filename(runtime, "bus", nullptr);
    const bool exists = bus_path != nullptr && g_file_test(bus_path, G_FILE_TEST_EXISTS) != FALSE;
    g_free(bus_path);
    return exists;
  }
  return false;
}

}  // namespace nve::os_modules
