#include "NveSystemEnvGtk.hpp"

#include <nve/host/ascii.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <algorithm>
#include <cmath>
#include <cstring>
#include <string>

#if defined(__unix__) || defined(__APPLE__)
#include <langinfo.h>
#endif

namespace nve::system_env_gtk {

namespace {

constexpr const char* kPortalBus = "org.freedesktop.portal.Desktop";
constexpr const char* kPortalPath = "/org/freedesktop/portal/desktop";
constexpr const char* kPortalSettingsIface = "org.freedesktop.portal.Settings";
constexpr const char* kAppearanceNs = "org.freedesktop.appearance";
constexpr uint32_t kDefaultGtkAccentRgba = 0x3584E4FFu;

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

}  // namespace

GtkSystemEnvHost::GtkSystemEnvHost() = default;

GtkSystemEnvHost::~GtkSystemEnvHost() { stop_watching(); }

void GtkSystemEnvHost::on_gtk_setting_notify(GObject*, GParamSpec*, gpointer user_data) {
  auto* self = static_cast<GtkSystemEnvHost*>(user_data);
  if (self != nullptr) self->notify_theme_changed(false);
}

void GtkSystemEnvHost::on_portal_setting_changed(
    GDBusConnection*,
    const gchar*,
    const gchar*,
    const gchar*,
    const gchar*,
    GVariant* parameters,
    gpointer user_data) {
  auto* self = static_cast<GtkSystemEnvHost*>(user_data);
  if (self == nullptr || parameters == nullptr) return;
  if (g_variant_is_of_type(parameters, G_VARIANT_TYPE("(ssv)")) == FALSE) return;
  const char* ns = nullptr;
  const char* key = nullptr;
  GVariant* val = nullptr;
  g_variant_get(parameters, "(&s&sv)", &ns, &key, &val);
  if (ns != nullptr && key != nullptr && std::strcmp(ns, kAppearanceNs) == 0 && val != nullptr) {
    {
      std::lock_guard<std::mutex> lock(self->mu_);
      self->apply_portal_value_locked(key, val);
    }
    self->notify_theme_changed(false);
  }
  if (val != nullptr) g_variant_unref(val);
}

void GtkSystemEnvHost::apply_portal_value_locked(std::string_view key, GVariant* value) {
  GVariant* inner = unwrap_variants(value);
  if (inner == nullptr) return;
  if (key == "color-scheme" && g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    const guint32 scheme = g_variant_get_uint32(inner);
    if (scheme == 1u) {
      portal_.color_scheme = nve::hybrid::RawColorScheme::Dark;
    } else if (scheme == 2u) {
      portal_.color_scheme = nve::hybrid::RawColorScheme::Light;
    } else {
      portal_.color_scheme.reset();
    }
  } else if (key == "contrast" && g_variant_is_of_type(inner, G_VARIANT_TYPE_UINT32) != FALSE) {
    const guint32 contrast = g_variant_get_uint32(inner);
    portal_.contrast =
        contrast == 1u ? nve::hybrid::RawContrastLevel::High : nve::hybrid::RawContrastLevel::Standard;
  } else if (key == "accent-color" && g_variant_is_of_type(inner, G_VARIANT_TYPE("(ddd)")) != FALSE) {
    double r = 0.0, g = 0.0, b = 0.0;
    g_variant_get(inner, "(ddd)", &r, &g, &b);
    if (std::isfinite(r) && std::isfinite(g) && std::isfinite(b) && r >= 0.0 && r <= 1.0 &&
        g >= 0.0 && g <= 1.0 && b >= 0.0 && b <= 1.0) {
      portal_.accent_rgba = nve::system_env_cxx::pack_rgba8(
          static_cast<uint8_t>(std::round(r * 255.0)),
          static_cast<uint8_t>(std::round(g * 255.0)),
          static_cast<uint8_t>(std::round(b * 255.0)), 0xFFu);
    }
  }
  if (inner != value) g_variant_unref(inner);
}

void GtkSystemEnvHost::query_portal_initial_locked() {
  if (dbus_conn_ == nullptr) return;
  for (const char* key : {"color-scheme", "contrast", "accent-color"}) {
    GVariant* reply = g_dbus_connection_call_sync(
        dbus_conn_, kPortalBus, kPortalPath, kPortalSettingsIface, "ReadOne",
        g_variant_new("(ss)", kAppearanceNs, key), G_VARIANT_TYPE("(v)"),
        G_DBUS_CALL_FLAGS_NONE, 500, nullptr, nullptr);
    if (reply != nullptr) {
      GVariant* val = nullptr;
      g_variant_get(reply, "(v)", &val);
      if (val != nullptr) {
        apply_portal_value_locked(key, val);
        g_variant_unref(val);
      }
      g_variant_unref(reply);
    }
  }
}

void GtkSystemEnvHost::start_watching(
    NveDirectEventSink sink, NveSurfaceToken target, bool emit_initial) {
  stop_watching();
  {
    std::lock_guard<std::mutex> lock(mu_);
    event_sink_ = sink;
    event_target_ = nve::host::canonicalize_surface_token(target);

    if (GtkSettings* s = gtk_settings_get_default(); s != nullptr) {
      settings_ = GTK_SETTINGS(g_object_ref(s));
      GObjectClass* klass = G_OBJECT_GET_CLASS(settings_);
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
          const gulong id = g_signal_connect(
              settings_, sig.c_str(), to_gcallback(&GtkSystemEnvHost::on_gtk_setting_notify), this);
          if (id != 0u) setting_handlers_.push_back(id);
        }
      }
    }

    if (has_session_dbus_endpoint()) {
      GDBusConnection* conn = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, nullptr);
      if (conn != nullptr) {
        dbus_conn_ = conn;
        query_portal_initial_locked();
        portal_sub_id_ = g_dbus_connection_signal_subscribe(
            dbus_conn_, kPortalBus, kPortalSettingsIface, "SettingChanged", kPortalPath,
            kAppearanceNs, G_DBUS_SIGNAL_FLAGS_NONE, &GtkSystemEnvHost::on_portal_setting_changed,
            this, nullptr);
      }
    }
  }
  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  }
}

void GtkSystemEnvHost::stop_watching() noexcept {
  GtkSettings* settings = nullptr;
  std::vector<gulong> handlers;
  GDBusConnection* conn = nullptr;
  guint sub_id = 0u;
  {
    std::lock_guard<std::mutex> lock(mu_);
    settings = settings_;
    settings_ = nullptr;
    handlers.swap(setting_handlers_);
    conn = dbus_conn_;
    dbus_conn_ = nullptr;
    sub_id = portal_sub_id_;
    portal_sub_id_ = 0u;
    event_sink_ = NveDirectEventSink{nullptr, nullptr};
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
    std::lock_guard<std::mutex> lock(mu_);
    scale_factor_ = scale_factor;
  }
  notify_theme_changed(false);
}

nve::hybrid::RawThemeSnapshot GtkSystemEnvHost::sample_theme_locked() const {
  nve::hybrid::RawThemeSnapshot snap{};
  snap.colorScheme = nve::hybrid::RawColorScheme::Light;
  snap.contrast = nve::hybrid::RawContrastLevel::Standard;
  snap.reducedMotion = false;
  snap.reducedTransparency = false;
  snap.accentRgba = portal_.accent_rgba.value_or(kDefaultGtkAccentRgba);
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = nve::system_env_cxx::clamp_scale_factor_x100(scale_factor_);

  bool scheme_resolved = false;
  if (portal_.color_scheme.has_value()) {
    snap.colorScheme = *portal_.color_scheme;
    scheme_resolved = true;
  }
  if (portal_.contrast.has_value()) {
    snap.contrast = *portal_.contrast;
  }

  GtkSettings* s = settings_ != nullptr ? settings_ : gtk_settings_get_default();
  if (s != nullptr) {
    GObjectClass* klass = G_OBJECT_GET_CLASS(s);
#if GTK_CHECK_VERSION(4, 20, 0)
    if (!scheme_resolved && g_object_class_find_property(klass, "gtk-interface-color-scheme") != nullptr) {
      GtkInterfaceColorScheme gtk_scheme = GTK_INTERFACE_COLOR_SCHEME_DEFAULT;
      g_object_get(s, "gtk-interface-color-scheme", &gtk_scheme, nullptr);
      if (gtk_scheme == GTK_INTERFACE_COLOR_SCHEME_DARK) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
        scheme_resolved = true;
      } else if (gtk_scheme == GTK_INTERFACE_COLOR_SCHEME_LIGHT) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Light;
        scheme_resolved = true;
      }
    }
    if (!portal_.contrast.has_value() &&
        g_object_class_find_property(klass, "gtk-interface-contrast") != nullptr) {
      GtkInterfaceContrast gtk_contrast = GTK_INTERFACE_CONTRAST_NO_PREFERENCE;
      g_object_get(s, "gtk-interface-contrast", &gtk_contrast, nullptr);
      if (gtk_contrast == GTK_INTERFACE_CONTRAST_MORE) {
        snap.contrast = nve::hybrid::RawContrastLevel::High;
      }
    }
#endif
    if (!scheme_resolved) {
      gboolean prefer_dark = FALSE;
      g_object_get(s, "gtk-application-prefer-dark-theme", &prefer_dark, nullptr);
      if (prefer_dark != FALSE) {
        snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
        scheme_resolved = true;
      } else {
        char* theme_name = nullptr;
        g_object_get(s, "gtk-theme-name", &theme_name, nullptr);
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
      g_object_get(s, "gtk-enable-animations", &enable_anim, nullptr);
      snap.reducedMotion = (enable_anim == FALSE);
    }

    if (g_object_class_find_property(klass, "gtk-xft-dpi") != nullptr) {
      gint xft_dpi = -1;
      g_object_get(s, "gtk-xft-dpi", &xft_dpi, nullptr);
      if (xft_dpi > 0) {
        const double factor = static_cast<double>(xft_dpi) / (1024.0 * 96.0);
        snap.fontScaleX1000 = nve::system_env_cxx::clamp_font_scale_x1000(factor);
      }
    }
  }

  if (!scheme_resolved) {
    if (const char* env_theme = g_getenv("GTK_THEME"); env_theme != nullptr && contains_ascii_dark(env_theme)) {
      snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
    }
  }
  return snap;
}

nve::hybrid::RawThemeSnapshot GtkSystemEnvHost::getTheme(NveSurfaceToken /*surface*/) {
  std::lock_guard<std::mutex> lock(mu_);
  return sample_theme_locked();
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
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  nve::hybrid::RawThemeSnapshot snap{};
  {
    std::lock_guard<std::mutex> lock(mu_);
    snap = sample_theme_locked();
    if (!force && last_theme_.has_value() &&
        nve::system_env_cxx::theme_snapshots_equal(*last_theme_, snap)) {
      return;
    }
    last_theme_ = snap;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushThemeChanged(sink, target, snap);
  }
}

void GtkSystemEnvHost::notify_locale_changed(bool force) {
  const nve::hybrid::LocaleSnapshot loc = getLocale(NveSurfaceToken{0u, 0u});
  NveDirectEventSink sink{nullptr, nullptr};
  NveSurfaceToken target{0u, 0u};
  {
    std::lock_guard<std::mutex> lock(mu_);
    if (!force && last_locale_.has_value() &&
        nve::system_env_cxx::locale_snapshots_equal(*last_locale_, loc)) {
      return;
    }
    last_locale_ = loc;
    sink = event_sink_;
    target = event_target_;
  }
  if (sink.emit_fn != nullptr) {
    (void)nve::hybrid::SystemEnvHostRegistration::pushLocaleChanged(sink, target, loc);
  }
}

}  // namespace nve::system_env_gtk
