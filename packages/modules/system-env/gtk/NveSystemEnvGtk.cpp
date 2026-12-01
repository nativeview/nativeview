#include "NveSystemEnvGtk.hpp"

#include <linux/nve_system_env_linux_core.h>
#include <nve/host/ascii.hpp>
#include <nve/os_modules/glib_helpers.hpp>
#include <nve/os_modules/ui_dispatch_gtk.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <cmath>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace nve::system_env_gtk {

struct GtkSystemEnvHost::State {
  mutable std::mutex mu;
  NveDirectEventSink event_sink{nullptr, nullptr};
  NveSurfaceToken event_target{0u, 0u};
  double scale_factor = 1.0;
  std::optional<nve::hybrid::RawThemeSnapshot> cached_theme;
  std::optional<nve::hybrid::LocaleSnapshot> last_locale;
  GtkSettings* settings = nullptr;
  std::vector<gulong> setting_handlers;
  NveSystemEnvLinuxPortalWatcher* portal_watcher = nullptr;
  bool watching = false;
};

namespace {

constexpr uint32_t kDefaultGtkAccentRgba = 0x3584E4FFu;

using nve::os_modules::to_gcallback;

bool contains_ascii_dark(std::string_view s) noexcept {
  if (s.size() < 4u) return false;
  for (size_t i = 0u; i + 4u <= s.size(); ++i) {
    if (nve::host::ascii_iequals(s.substr(i, 4u), "dark")) return true;
  }
  return false;
}

void destroy_weak_state_closure(gpointer user_data, GClosure* /*closure*/) {
  delete static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
}

/// Samples canonical Linux portal state with thin `GtkSettings` fallback on the GTK UI thread.
nve::hybrid::RawThemeSnapshot sample_theme_on_ui_thread(GtkSystemEnvHost::State& st) {
  NveSystemEnvLinuxPortalState portal{};
  double scale_factor = 1.0;
  GtkSettings* settings = nullptr;
  NveSystemEnvLinuxPortalWatcher* watcher = nullptr;
  {
    std::lock_guard<std::mutex> lock(st.mu);
    scale_factor = st.scale_factor;
    watcher = st.portal_watcher;
    settings = st.settings;
    if (settings != nullptr) g_object_ref(settings);
  }
  if (watcher != nullptr) {
    nve_system_env_linux_portal_watcher_snapshot(watcher, &portal);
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
  snap.accentRgba = portal.has_accent ? portal.accent_rgba : kDefaultGtkAccentRgba;
  snap.fontScaleX1000 = 1000u;
  snap.scaleFactorX100 = nve::system_env_cxx::clamp_scale_factor_x100(scale_factor);

  bool scheme_resolved = false;
  if (portal.has_color_scheme) {
    snap.colorScheme = portal.color_scheme == 2u ? nve::hybrid::RawColorScheme::Dark
                                                 : nve::hybrid::RawColorScheme::Light;
    scheme_resolved = true;
  }
  if (portal.has_contrast) {
    snap.contrast = portal.contrast == 1u ? nve::hybrid::RawContrastLevel::High
                                          : nve::hybrid::RawContrastLevel::Standard;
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
    if (!portal.has_contrast &&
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
        snap.fontScaleX1000 =
            nve::system_env_cxx::clamp_font_scale_x1000(static_cast<double>(xft_dpi) / (1024.0 * 96.0));
      }
    }
    g_object_unref(settings);
  }

  if (!scheme_resolved) {
    if (const char* env_theme = g_getenv("GTK_THEME");
        env_theme != nullptr && contains_ascii_dark(env_theme)) {
      snap.colorScheme = nve::hybrid::RawColorScheme::Dark;
    }
  }
  return snap;
}

void push_theme_if_changed_on_ui_thread(
    const std::shared_ptr<GtkSystemEnvHost::State>& st, bool force) {
  if (st == nullptr) return;
  const auto snap = sample_theme_on_ui_thread(*st);
  (void)nve::system_env_cxx::push_theme_if_changed(
      st->mu, st->cached_theme, st->event_sink, st->event_target, snap, force);
}

void on_gtk_setting_notify(GObject*, GParamSpec*, gpointer user_data) {
  auto* weak = static_cast<std::weak_ptr<GtkSystemEnvHost::State>*>(user_data);
  if (weak == nullptr) return;
  if (auto st = weak->lock(); st != nullptr) {
    push_theme_if_changed_on_ui_thread(st, false);
  }
}

void on_portal_updated(void* ctx) {
  auto* st = static_cast<GtkSystemEnvHost::State*>(ctx);
  if (st == nullptr) return;
  const auto snap = sample_theme_on_ui_thread(*st);
  (void)nve::system_env_cxx::push_theme_if_changed(
      st->mu, st->cached_theme, st->event_sink, st->event_target, snap, false);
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
  NveSystemEnvLinuxPortalWatcher* watcher = nullptr;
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

    watcher = nve_system_env_linux_portal_watcher_create(&on_portal_updated, state_.get());
    state_->portal_watcher = watcher;
  }

  nve_system_env_linux_portal_watcher_start(watcher);

  if (emit_initial) {
    notify_theme_changed(true);
    notify_locale_changed(true);
  } else {
    const nve::hybrid::RawThemeSnapshot snap = sample_theme_on_ui_thread(*state_);
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->cached_theme = snap;
  }
}

void GtkSystemEnvHost::stop_watching() noexcept {
  GtkSettings* settings = nullptr;
  std::vector<gulong> handlers;
  NveSystemEnvLinuxPortalWatcher* watcher = nullptr;
  {
    std::lock_guard<std::mutex> lock(state_->mu);
    state_->watching = false;
    settings = state_->settings;
    state_->settings = nullptr;
    handlers.swap(state_->setting_handlers);
    watcher = state_->portal_watcher;
    state_->portal_watcher = nullptr;
    state_->event_sink = NveDirectEventSink{nullptr, nullptr};
  }
  nve_system_env_linux_portal_watcher_destroy(watcher);
  if (settings != nullptr) {
    for (const gulong id : handlers) {
      if (g_signal_handler_is_connected(settings, id) != FALSE) {
        g_signal_handler_disconnect(settings, id);
      }
    }
    g_object_unref(settings);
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
  nve::hybrid::LocaleSnapshot out{};
  nve_system_env_linux_get_locale(&nve::system_env_cxx::locale_snapshot_from_raw_cb, &out);
  return out;
}

void GtkSystemEnvHost::notify_theme_changed(bool force) {
  const auto st = state_;
  nve::os_modules::post_to_gtk_main(
      gate_, [st, force]() { push_theme_if_changed_on_ui_thread(st, force); }, []() {});
}

void GtkSystemEnvHost::notify_locale_changed(bool force) {
  const auto loc = getLocale(NveSurfaceToken{0u, 0u});
  (void)nve::system_env_cxx::push_locale_if_changed(
      state_->mu, state_->last_locale, state_->event_sink, state_->event_target, loc, force);
}

}  // namespace nve::system_env_gtk
