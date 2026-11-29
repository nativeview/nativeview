#include "NveSystemEnvGtk.hpp"

#include <nve/host/ascii.hpp>
#include <nve/os_modules/ui_dispatch_gtk.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <algorithm>
#include <cmath>
#include <cstring>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#if defined(__unix__) || defined(__APPLE__)
#include <langinfo.h>
#endif

namespace nve::system_env_gtk {

struct GtkSystemEnvHost::State {
  struct PortalState {
    std::optional<nve::hybrid::RawColorScheme> color_scheme;
    std::optional<nve::hybrid::RawContrastLevel> contrast;
    std::optional<uint32_t> accent_rgba;
  };

  mutable std::mutex mu;
  NveDirectEventSink event_sink{nullptr, nullptr};
  NveSurfaceToken event_target{0u, 0u};
  double scale_factor = 1.0;
  PortalState portal;
  std::optional<nve::hybrid::RawThemeSnapshot> cached_theme;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale;
  GtkSettings* settings = nullptr;
  std::vector<gulong> setting_handlers;
  GDBusConnection* dbus_conn = nullptr;
  guint portal_sub_id = 0u;
  GCancellable* portal_cancellable = nullptr;
  bool watching = false;
};

namespace {

constexpr const char* kPortalBus = "org.freedesktop.portal.Desktop";
constexpr const char* kPortalPath = "/org/freedesktop/portal/desktop";
constexpr const char* kPortalSettingsIface = "org.freedesktop.portal.Settings";
constexpr const char* kAppearanceNs = "org.freedesktop.appearance";
constexpr uint32_t kDefaultGtkAccentRgba = 0x3584E4FFu;
constexpr gint kPortalTimeoutMs = 1500;

template <typename Fn>
GCallback to_gcallback(Fn fn) noexcept {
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

bool contains_ascii_dark(std::string_view s) noexcept {
  if (s.size() < 4u) return false;
  for (size_t i = 0u; i + 4u <= s.size(); ++i) {
    if (nve::host::ascii_iequals(s.substr(i, 4u), "dark")) return true;
  }
  return false;
}

bool detect_posix_24h_clock() noexcept {
#if defined(__unix__) || defined(__APPLE__)
  const char* fmt = nl_langinfo(T_FMT);
  if (fmt != nullptr && fmt[0] != '\0') {
    if (std::strstr(fmt, "%I") != nullptr || std::strstr(fmt, "%r") != nullptr ||
        std::strstr(fmt, "%l") != nullptr) {
      return false;
    }
    if (std::strstr(fmt, "%H") != nullptr || std::strstr(fmt, "%k") != nullptr ||
        std::strstr(fmt, "%R") != nullptr || std::strstr(fmt, "%T") != nullptr) {
      return true;
    }
  }
#endif
  return true;
}

GVariant* unwrap_variants(GVariant* v) noexcept {
  GVariant* cur = v;
  while (cur != nullptr && g_variant_is_of_type(cur, G_VARIANT_TYPE_VARIANT) != FALSE) {
    GVariant* next = g_variant_get_variant(cur);
    if (cur != v) g_variant_unref(cur);
    cur = next;
  }
  return cur;
}

void delete_weak_state(gpointer user_data) {
  delete static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
}

void destroy_weak_state_closure(gpointer user_data, GClosure* /*closure*/) {
  delete static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
}

void apply_portal_value_locked(
    GtkSystemEnvHost::State::PortalState& portal, std::string_view key, GVariant* value) {
  GVariant* inner = unwrap_variants(value);
  if (inner == nullptr) return;
  if (key == "color-scheme" && g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    const guint32 scheme = g_variant_get_uint32(inner);
    if (scheme == 1u) {
      portal.color_scheme = nve::hybrid::RawColorScheme::Dark;
    } else if (scheme == 2u) {
      portal.color_scheme = nve::hybrid::RawColorScheme::Light;
    } else {
      portal.color_scheme.reset();
    }
  } else if (key == "contrast" && g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    const guint32 contrast = g_variant_get_uint32(inner);
    portal.contrast =
        contrast == 1u ? nve::hybrid::RawContrastLevel::High : nve::hybrid::RawContrastLevel::Standard;
  } else if (key == "accent-color" && g_variant_is_of_type(inner, G_VARIANT_TYPE("(ddd)")) != FALSE) {
    double r = 0.0, g = 0.0, b = 0.0;
    g_variant_get(inner, "(ddd)", &r, &g, &b);
    if (std::isfinite(r) && std::isfinite(g) && std::isfinite(b) && r >= 0.0 && r <= 1.0 &&
        g >= 0.0 && g <= 1.0 && b >= 0.0 && b <= 1.0) {
      portal.accent_rgba = nve::system_env_cxx::pack_rgba8(
          static_cast<uint8_t>(std::round(r * 255.0)),
          static_cast<uint8_t>(std::round(g * 255.0)),
          static_cast<uint8_t>(std::round(b * 255.0)), 0xFFu);
    }
  }
  if (inner != value) g_variant_unref(inner);
}

/// Samples GTK settings + cached portal overrides on the GTK UI thread (must NOT hold `st.mu`
/// across GTK property calls to avoid lock inversion with GObject signal notifications).
nve::hybrid::RawThemeSnapshot sample_theme_on_ui_thread(GtkSystemEnvHost::State& st) {
  GtkSystemEnvHost::State::PortalState portal;
  double scale_factor = 1.0;
  GtkSettings* settings = nullptr;
  {
    std::lock_guard<std::mutex> lock(st.mu);
    portal = st.portal;
    scale_factor = st.scale_factor;
    settings = st.settings;
    if (settings != nullptr) g_object_ref(settings);
  }
  if (settings == nullptr) {
    if (GtkSettings* def = gtk_settings_get_default(); def != nullptr) {
      settings = GTK_SETTINGS(g_object_ref(def));
    }
  }

  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Light;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = portal.accent_rgba.value_or(kDefaultGtkAccentRgba);
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = nve::system_env_cxx::clamp_scale_factor_x100(scale_factor);

  bool scheme_resolved = false;
  if (portal.color_scheme.has_value()) {
    snap.colorScheme = *portal.color_scheme;
    scheme_resolved = true;
  }
  if (portal.contrast.has_value()) {
    snap.contrast = *portal.contrast;
  }

  if (settings != nullptr) {
    GObjectClass* klass = G_OBJECT_GET_CLASS(settings);
#if GTK_CHECK_VERSION(4, 20, 0)
    if (!scheme_resolved && g_object_class_find_property(klass, "gtk-interface-color-scheme") != nullptr) {
      GtkInterfaceColorScheme gtk_scheme = GTK_INTERFACE_COLOR_SCHEME_DEFAULT;
      g_object_get(settings, "gtk-interface-color-scheme", &gtk_scheme, nullptr);
      if (gtk_scheme == GTK_INTERFACE_COLOR_SCHEME_DARK) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
        scheme_resolved = true;
      } else if (gtk_scheme == GTK_INTERFACE_COLOR_SCHEME_LIGHT) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Light;
        scheme_resolved = true;
      }
    }
    if (!portal.contrast.has_value() &&
        g_object_class_find_property(klass, "gtk-interface-contrast") != nullptr) {
      GtkInterfaceContrast gtk_contrast = GTK_INTERFACE_CONTRAST_NO_PREFERENCE;
      g_object_get(settings, "gtk-interface-contrast", &gtk_contrast, nullptr);
      if (gtk_contrast == GTK_INTERFACE_CONTRAST_MORE) {
        snap.contrast = nve::hybrid::RawContrastLevel::High;
      }
    }
#endif
    if (!scheme_resolved) {
      gboolean prefer_dark = FALSE;
      g_object_get(settings, "gtk-application-prefer-dark-theme", &prefer_dark, nullptr);
      if (prefer_dark != FALSE) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
        scheme_resolved = true;
      } else {
        char* theme_name = nullptr;
        g_object_get(settings, "gtk-theme-name", &theme_name, nullptr);
        if (theme_name != nullptr) {
          if (contains_ascii_dark(theme_name)) {
            snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
            scheme_resolved = true;
          }
          g_free(theme_name);
        }
      }
    }

    if (g_object_class_find_property(klass, "gtk-enable-animations") != nullptr) {
      gboolean enable_anim = TRUE;
      g_object_get(settings, "gtk-enable-animations", &enable_anim, nullptr);
      snap.reducedMotion = (enable_anim == FALSE);
    }

    if (g_object_class_find_property(klass, "gtk-xft-dpi") != nullptr) {
      gint xft_dpi = -1;
      g_object_get(settings, "gtk-xft-dpi", &xft_dpi, nullptr);
      if (xft_dpi > 0) {
        const double factor = static_cast<double>(xft_dpi) / (1024.0 * 96.0);
        snap.fontScaleX1000 = nve::system_env_cxx::clamp_font_scale_x1000(factor);
      }
    }
    g_object_unref(settings);
  }

  if (!scheme_resolved) {
    if (const char* env_theme = g_getenv("GTK_THEME"); env_theme != nullptr && contains_ascii_dark(env_theme)) {
      snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
    }
  }
  return snap;
}

void push_theme_if_changed_on_ui_thread(const std::shared_ptr<GtkSystemEnvHost::State>& st, bool force) {
  if (st == nullptr) return;
  const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread(*st);
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(st->mu);
    if (!force && st->cached_theme.has_value() &&
        nve::system_env_cxx::theme_snapshots_equal(*st->cached_theme, snap)) {
      return;
    }
    st->cached_theme = snap;
    sink = st->event_sink;
    target = st->event_target;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, target, snap);
  }
}

void on_gtk_setting_notify(GObject*, GParamSpec*, gpointer user_data) {
  auto* weak = static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
  if (weak == nullptr) return;
  if (auto st = weak->lock(); st != nullptr) {
    push_theme_if_changed_on_ui_thread(st, false);
  }
}

void on_portal_setting_changed(
    GDBusConnection*,
    const gchar*,
    const gchar*,
    const gchar*,
    const gchar*,
    GVariant* parameters,
    gpointer user_data) {
  auto* weak = static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
  if (weak == nullptr || parameters == nullptr) return;
  auto st = weak->lock();
  if (st == nullptr) return;
  if (g_variant_is_of_type(parameters, G_VARIANT_TYPE("(ssv)")) == FALSE) return;
  const char* ns = nullptr;
  const char* key = nullptr;
  GVariant* val = nullptr;
  g_variant_get(parameters, "(&s&sv)", &ns, &key, &val);
  if (ns != nullptr && key != nullptr && std::strcmp(ns, kAppearanceNs) == 0 && val != nullptr) {
    bool active = false;
    {
      std::lock_guard<std::mutex> lock(st->mu);
      active = st->watching;
      if (active) apply_portal_value_locked(st->portal, key, val);
    }
    if (active) push_theme_if_changed_on_ui_thread(st, false);
  }
  if (val != nullptr) g_variant_unref(val);
}

struct PortalReadCtx {
  std::weak_ptr<GtkSystemEnvHost::State> state;
  std::string key;
  bool tried_v1_fallback = false;
  GCancellable* cancellable = nullptr;

  ~PortalReadCtx() {
    if (cancellable != nullptr) g_object_unref(cancellable);
  }
};

void start_portal_read(
    GDBusConnection* conn,
    const std::weak_ptr<GtkSystemEnvHost::State>& weak_state,
    GCancellable* cancellable,
    std::string key,
    bool use_v1_read);

void on_portal_read_ready(GObject* source, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<PortalReadCtx> ctx(static_cast<PortalReadCtx*>(user_data));
  GError* err = nullptr;
  GVariant* reply = g_dbus_connection_call_finish(G_DBUS_CONNECTION(source), res, &err);
  auto st = ctx->state.lock();
  if (err != nullptr) {
    const bool unknown_method =
        g_error_matches(err, G_DBUS_ERROR, G_DBUS_ERROR_UNKNOWN_METHOD) != FALSE;
    const bool cancelled = g_error_matches(err, G_IO_ERROR, G_IO_ERROR_CANCELLED) != FALSE;
    g_error_free(err);
    if (reply != nullptr) g_variant_unref(reply);
    // Fallback from portal v2 `ReadOne` (xdg-desktop-portal >= 1.18) to v1 `Read`.
    if (!cancelled && unknown_method && !ctx->tried_v1_fallback && st != nullptr) {
      bool still_watching = false;
      {
        std::lock_guard<std::mutex> lock(st->mu);
        still_watching = st->watching;
      }
      if (still_watching) {
        start_portal_read(
            G_DBUS_CONNECTION(source), ctx->state, ctx->cancellable, std::move(ctx->key), true);
      }
    }
    return;
  }
  if (reply == nullptr) return;
  if (st != nullptr) {
    GVariant* val = nullptr;
    g_variant_get(reply, "(v)", &val);
    if (val != nullptr) {
      bool active = false;
      {
        std::lock_guard<std::mutex> lock(st->mu);
        active = st->watching;
        if (active) apply_portal_value_locked(st->portal, ctx->key, val);
      }
      g_variant_unref(val);
      if (active) push_theme_if_changed_on_ui_thread(st, false);
    }
  }
  g_variant_unref(reply);
}

void start_portal_read(
    GDBusConnection* conn,
    const std::weak_ptr<GtkSystemEnvHost::State>& weak_state,
    GCancellable* cancellable,
    std::string key,
    bool use_v1_read) {
  auto* ctx = new PortalReadCtx{
      weak_state,
      key,
      use_v1_read,
      cancellable != nullptr ? G_CANCELLABLE(g_object_ref(cancellable)) : nullptr,
  };
  g_dbus_connection_call(
      conn, kPortalBus, kPortalPath, kPortalSettingsIface, use_v1_read ? "Read" : "ReadOne",
      g_variant_new("(ss)", kAppearanceNs, key.c_str()), G_VARIANT_TYPE("(v)"),
      G_DBUS_CALL_FLAGS_NONE, kPortalTimeoutMs, cancellable, &on_portal_read_ready, ctx);
}

struct BusGetCtx {
  std::weak_ptr<GtkSystemEnvHost::State> state;
  GCancellable* cancellable = nullptr;

  ~BusGetCtx() {
    if (cancellable != nullptr) g_object_unref(cancellable);
  }
};

void on_session_bus_ready(GObject*, GAsyncResult* res, gpointer user_data) {
  std::unique_ptr<BusGetCtx> ctx(static_cast<BusGetCtx*>(user_data));
  GError* err = nullptr;
  GDBusConnection* conn = g_bus_get_finish(res, &err);
  if (err != nullptr) {
    g_error_free(err);
    if (conn != nullptr) g_object_unref(conn);
    return;
  }
  if (conn == nullptr) return;
  struct ConnGuard {
    GDBusConnection* c;
    ~ConnGuard() { if (c != nullptr) g_object_unref(c); }
  } conn_guard{conn};  // keeps local ref alive across setup even if `stop_watching()` runs concurrently

  auto st = ctx->state.lock();
  if (st == nullptr) return;

  bool attach = false;
  {
    std::lock_guard<std::mutex> lock(st->mu);
    if (st->watching && st->portal_cancellable == ctx->cancellable && st->dbus_conn == nullptr) {
      st->dbus_conn = G_DBUS_CONNECTION(g_object_ref(conn));
      attach = true;
    }
  }
  if (!attach) return;

  const guint sub_id = g_dbus_connection_signal_subscribe(
      conn, kPortalBus, kPortalSettingsIface, "SettingChanged", kPortalPath, kAppearanceNs,
      G_DBUS_SIGNAL_FLAGS_NONE, &on_portal_setting_changed,
      new std::weak_ptr<GtkSystemEnvHost::State>(st), &delete_weak_state);
  bool keep_sub = false;
  {
    std::lock_guard<std::mutex> lock(st->mu);
    if (st->watching && st->dbus_conn == conn) {
      st->portal_sub_id = sub_id;
      keep_sub = true;
    }
  }
  if (!keep_sub) {
    g_dbus_connection_signal_unsubscribe(conn, sub_id);
    return;
  }

  for (const char* key : {"color-scheme", "contrast", "accent-color"}) {
    start_portal_read(conn, st, ctx->cancellable, key, false);
  }
}

}  // namespace

GtkSystemEnvHost::GtkSystemEnvHost(std::shared_ptr<nve::os_modules::UiDispatchGate> gate)
    : gate_(gate != nullptr ? std::move(gate) : std::make_shared<nve::os_modules::UiDispatchGate>()),
      state_(std::make_shared<State>()) {}

void GtkSystemEnvHost::set_dispatch_gate(
    std::shared_ptr<nve::os_modules::UiDispatchGate> gate) noexcept {
  if (gate != nullptr) gate_ = std::move(gate);
}

GtkSystemEnvHost::~GtkSystemEnvHost() { stop_watching(); }

void GtkSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  stop_watching();
  GCancellable* portal_cancel = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->watching = true;
    state_->event_sink = sink;
    state_->event_target = nve::host::canonicalize_surface_token(target);

    if (GtkSettings* s = gtk_settings_get_default(); s != nullptr) {
      state_->settings = GTK_SETTINGS(g_object_ref(s));
      GObjectClass* klass = G_OBJECT_GET_CLASS(state_->settings);
      const char* props[] = {
          "gtk-theme-name",
          "gtk-application-prefer-dark-theme",
          "gtk-enable-animations",
          "gtk-xft-dpi",
          "gtk-interface-color-scheme",
          "gtk-interface-contrast",
      };
      for (const char* prop : props) {
        if (g_object_class_find_property(klass, prop) != nullptr) {
          const std::string sig = std::string("notify::") + prop;
          const gulong id = g_signal_connect_data(
              state_->settings, sig.c_str(), to_gcallback(&on_gtk_setting_notify),
              new std::weak_ptr<State>(state_), &destroy_weak_state_closure,
              static_cast<GConnectFlags>(0));
          if (id != 0u) state_->setting_handlers.push_back(id);
        }
      }
    }

    if (has_session_dbus_endpoint()) {
      state_->portal_cancellable = g_cancellable_new();
      portal_cancel = G_CANCELLABLE(g_object_ref(state_->portal_cancellable));
    }
  }

  // Non-blocking async portal attachment & initial `ReadOne` (with v1 `Read` fallback).
  if (portal_cancel != nullptr) {
    auto* ctx = new BusGetCtx{state_, portal_cancel};
    g_bus_get(G_BUS_TYPE_SESSION, portal_cancel, &on_session_bus_ready, ctx);
  }

  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  } else {
    // Seed cached_theme on UI thread so off-thread `getTheme()` never needs a UI-thread hop.
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread(*state_);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
}

void GtkSystemEnvHost::stop_watching() noexcept {
  GtkSettings* settings = nullptr;
  std::vector<gulong> handlers;
  GDBusConnection* conn = nullptr;
  guint sub_id = 0u;
  GCancellable* cancel = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->watching = false;
    settings = state_->settings;
    state_->settings = nullptr;
    handlers.swap(state_->setting_handlers);
    conn = state_->dbus_conn;
    state_->dbus_conn = nullptr;
    sub_id = state_->portal_sub_id;
    state_->portal_sub_id = 0u;
    cancel = state_->portal_cancellable;
    state_->portal_cancellable = nullptr;
    state_->event_sink = NveDirectEventSink{nullptr, nullptr};
  }
  if (cancel != nullptr) {
    g_cancellable_cancel(cancel);
    g_object_unref(cancel);
  }
  if (settings != nullptr) {
    for (const gulong id : handlers) {
      if (g_signal_handler_is_connected(settings, id) != FALSE) {
        g_signal_handler_disconnect(settings, id);
      }
    }
    g_object_unref(settings);
  }
  if (conn != nullptr) {
    if (sub_id != 0u) g_dbus_connection_signal_unsubscribe(conn, sub_id);
    g_object_unref(conn);
  }
}

void GtkSystemEnvHost::set_scale_factor(double scale_factor) {
  if (!std::isfinite(scale_factor) || scale_factor <= 0.0) return;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->scale_factor = scale_factor;
  }
  notify_theme_changed(false);
}

nve::hybrid::RawThemeSnapshot GtkSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  if (nve::os_modules::is_on_gtk_main_thread(*gate_)) {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread(*state_);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
    return snap;
  }
  // Lock-only fast path for off-thread callers (`nve pair`, worker threads): zero UI-thread hop.
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (state_->cached_theme.has_value()) return *state_->cached_theme;
  }
  const auto st = state_;
  return nve::os_modules::run_sync_on_gtk_main(gate_, [st]() {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread(*st);
    std::lock_guard<std::mutex> lock(st->mu);
    st->cached_theme = snap;
    return snap;
  });
}

nve::hybrid::LocaleSnapshot GtkSystemEnvHost::getLocale(NveSurfaceToken /*surface*/) {
  std::string raw;
  for (const char* env_key : {"LC_ALL", "LC_MESSAGES", "LANG"}) {
    if (const char* v = g_getenv(env_key); v != nullptr && v[0] != '\0') {
      raw = v;
      break;
    }
  }
  if (raw.empty()) {
    const char* const* langs = g_get_language_names();
    if (langs != nullptr && langs[0] != nullptr && langs[0][0] != '\0') {
      raw = langs[0];
    }
  }

  std::string tz;
  if (const char* env_tz = g_getenv("TZ"); env_tz != nullptr && env_tz[0] != '\0') {
    tz = env_tz;
  } else {
    GTimeZone* local_tz = g_time_zone_new_local();
    if (local_tz != nullptr) {
      if (const char* id = g_time_zone_get_identifier(local_tz); id != nullptr && id[0] != '\0') {
        tz = id;
      }
      g_time_zone_unref(local_tz);
    }
  }

  return nve::system_env_cxx::parse_locale_tag(raw, tz, detect_posix_24h_clock());
}

void GtkSystemEnvHost::notify_theme_changed(bool force) {
  const auto st = state_;
  nve::os_modules::post_to_gtk_main(
      gate_, [st, force]() { push_theme_if_changed_on_ui_thread(st, force); }, []() {});
}

void GtkSystemEnvHost::notify_locale_changed(bool force) {
  const nve::hybrid::LocaleSnapshot loc = getLocale(NveSurfaceToken{0u, 0u});
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    if (!force && state_->last_locale.has_value() &&
        nve::system_env_cxx::locale_snapshots_equal(*state_->last_locale, loc)) {
      return;
    }
    state_->last_locale = loc;
    sink = state_->event_sink;
    target = state_->event_target;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(sink, target, loc);
  }
}

}  // namespace nve::system_env_gtk
