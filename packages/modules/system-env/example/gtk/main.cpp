// Standalone GTK4 showcase for `nativeview-system-env` (`GtkSystemEnvHost`).
#include <cstring>
#include <exception>
#include <iostream>
#include <limits>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

#include <gtk/gtk.h>

#include <nv/system_env/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::system_env_gtk::GtkSystemEnvHost;
namespace sc = nv::system_env::showcase;

void drain_glib_events() {
  while (g_main_context_iteration(nullptr, FALSE)) {}
}

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  GtkTextBuffer* log_buffer = nullptr;
  GtkLabel* snapshot_label = nullptr;
  GtkSystemEnvHost* host = nullptr;

  void append_log(const std::string& line) {
    if (log_buffer == nullptr) return;
    GtkTextIter end{};
    gtk_text_buffer_get_end_iter(log_buffer, &end);
    const std::string text = line + "\n";
    gtk_text_buffer_insert(log_buffer, &end, text.c_str(), static_cast<int>(text.size()));
  }

  void safe_append_log(std::string_view prefix, const char* detail = nullptr) noexcept {
    try {
      std::string line(prefix);
      if (detail != nullptr) {
        line += detail;
      }
      append_log(line);
    } catch (...) {
    }
  }

  void refresh_snapshot_label() {
    if (snapshot_label == nullptr || host == nullptr) return;
    const auto theme = host->getTheme(sc::kSurface);
    const auto loc = host->getLocale(sc::kSurface);
    const std::string panel = sc::format_snapshot_panel(theme, loc);
    gtk_label_set_text(snapshot_label, panel.c_str());
  }

  static int32_t on_direct_event(
      void* ctx, NvSurfaceToken, NvHostServiceId service_id, uint32_t event_id, uint32_t,
      const uint8_t* ptr, size_t len) noexcept {
    if (ctx == nullptr || service_id != NV_MOD_SYSTEM_ENV_SERVICE_ID) {
      return NV_MOD_OK;
    }
    auto* self = static_cast<EventCollector*>(ctx);
    try {
      auto decoded = sc::decode_wire_event(event_id, ptr, len);
      self->append_log(decoded.summary);
      self->refresh_snapshot_label();
      self->events.push_back(std::move(decoded));
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_CODEC;
    }
  }
};

struct WireCapture {
  bool done = false;
  uint64_t req_id = 0u;
  int32_t status = -999;
  std::vector<uint8_t> bytes;
};

void on_wire_done(
    void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr, size_t len) noexcept {
  auto* cap = static_cast<WireCapture*>(ctx);
  if (cap == nullptr) return;
  try {
    cap->done = true;
    cap->req_id = req_id;
    cap->status = status;
    cap->bytes.clear();
    if (ptr != nullptr && len > 0u) {
      cap->bytes.assign(ptr, ptr + len);
    }
  } catch (...) {
    cap->done = true;
    cap->req_id = req_id;
    cap->status = NV_MOD_INTERNAL_ERROR;
    cap->bytes.clear();
  }
}

bool same_theme_snapshot(
    const nv::hybrid::RawThemeSnapshot& a, const nv::hybrid::RawThemeSnapshot& b) noexcept {
  return a.colorScheme == b.colorScheme && a.contrast == b.contrast &&
         a.reducedMotion == b.reducedMotion && a.reducedTransparency == b.reducedTransparency &&
         a.accentRgba == b.accentRgba && a.fontScaleX1000 == b.fontScaleX1000 &&
         a.scaleFactorX100 == b.scaleFactorX100;
}

int run_self_test() {
  // Exercise `GtkSystemEnvHost` directly without requiring an X11/Wayland display:
  // `sample_theme_on_ui_thread` gracefully handles `gtk_settings_get_default() == nullptr`,
  // and `getLocale` reads POSIX/GLib locale and timezone metadata directly.
  GtkSystemEnvHost host;

  const auto theme = host.getTheme(sc::kSurface);
  const auto locale = host.getLocale(sc::kSurface);
  std::string err;
  if (!sc::validate_theme_snapshot(theme, &err)) {
    std::cerr << "FAIL: initial theme snapshot invalid: " << err << "\n";
    return 1;
  }
  if (!sc::validate_locale_snapshot(locale, &err)) {
    std::cerr << "FAIL: initial locale snapshot invalid: " << err << "\n";
    return 1;
  }

  // Generated C-ABI registration + wire bridge round-trip (`GET_THEME`, `GET_LOCALE`, invalid).
  nv::hybrid::SystemEnvHostRegistration reg(host);
  WireCapture theme_wire{};
  if (nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
          reg.ops(), sc::kSurface, 201u, NV_MOD_SYSTEM_ENV_METHOD_GET_THEME, nullptr, 0u,
          &on_wire_done, &theme_wire) != NV_MOD_OK ||
      !theme_wire.done || theme_wire.status != NV_MOD_OK) {
    std::cerr << "FAIL: wire GET_THEME failed\n";
    return 1;
  }
  {
    nv::host::WireReader reader(theme_wire.bytes);
    const auto decoded = nv::hybrid::RawThemeSnapshot::decode_wire(reader);
    if (!reader.require_end() || !sc::validate_theme_snapshot(decoded, &err)) {
      std::cerr << "FAIL: wire GET_THEME decode invalid: " << err << "\n";
      return 1;
    }
  }
  WireCapture locale_wire{};
  if (nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
          reg.ops(), sc::kSurface, 202u, NV_MOD_SYSTEM_ENV_METHOD_GET_LOCALE, nullptr, 0u,
          &on_wire_done, &locale_wire) != NV_MOD_OK ||
      !locale_wire.done || locale_wire.status != NV_MOD_OK) {
    std::cerr << "FAIL: wire GET_LOCALE failed\n";
    return 1;
  }
  {
    nv::host::WireReader reader(locale_wire.bytes);
    const auto decoded = nv::hybrid::LocaleSnapshot::decode_wire(reader);
    if (!reader.require_end() || !sc::validate_locale_snapshot(decoded, &err)) {
      std::cerr << "FAIL: wire GET_LOCALE decode invalid: " << err << "\n";
      return 1;
    }
  }
  WireCapture bad_wire{};
  const int32_t bad_rc = nv::hybrid::SystemEnvHostRegistration::wire_to_direct_system_env(
      reg.ops(), sc::kSurface, 203u, 9999u, nullptr, 0u, &on_wire_done, &bad_wire);
  if (bad_rc != NV_MOD_UNSUPPORTED) {
    std::cerr << "FAIL: invalid method returned " << bad_rc << " (expected NV_MOD_UNSUPPORTED)\n";
    return 1;
  }

  // Subscription emits initial retained theme + locale wire events.
  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  host.start_watching(sink, sc::kSurface, true);
  drain_glib_events();
  if (collector.events.size() < 2u || !collector.events[0].theme.has_value() ||
      !collector.events[1].locale.has_value()) {
    std::cerr << "FAIL: start_watching did not emit initial theme + locale wire events\n";
    host.stop_watching();
    return 1;
  }

  // `set_scale_factor` emits `theme_changed`, deduplicates repeats, and ignores non-positive/NaN.
  const size_t before_scale = collector.events.size();
  host.set_scale_factor(2.0);
  drain_glib_events();
  std::optional<nv::hybrid::RawThemeSnapshot> scale_200_theme;
  for (size_t i = before_scale; i < collector.events.size(); ++i) {
    if (collector.events[i].theme.has_value()) {
      scale_200_theme = collector.events[i].theme;
    }
  }
  if (!scale_200_theme.has_value() || scale_200_theme->scaleFactorX100 != 200u) {
    std::cerr << "FAIL: set_scale_factor(2.0) did not emit themeChanged with scaleFactorX100=200\n";
    host.stop_watching();
    return 1;
  }

  const size_t after_scale = collector.events.size();
  host.set_scale_factor(2.0);
  host.set_scale_factor(0.0);
  host.set_scale_factor(-1.0);
  host.set_scale_factor(std::numeric_limits<double>::quiet_NaN());
  drain_glib_events();
  for (size_t i = after_scale; i < collector.events.size(); ++i) {
    if (collector.events[i].theme.has_value() &&
        (collector.events[i].theme->scaleFactorX100 != 200u ||
         same_theme_snapshot(*collector.events[i].theme, *scale_200_theme))) {
      std::cerr << "FAIL: duplicate or invalid scale factor emitted spurious themeChanged event\n";
      host.stop_watching();
      return 1;
    }
  }
  if (host.getTheme(sc::kSurface).scaleFactorX100 != 200u) {
    std::cerr << "FAIL: duplicate or invalid scale factor mutated scaleFactorX100\n";
    host.stop_watching();
    return 1;
  }

  // Unsubscribe suppresses subsequent events, and repeated start/stop drains cleanly.
  host.stop_watching();
  const size_t after_stop = collector.events.size();
  host.set_scale_factor(1.5);
  host.notify_theme_changed(true);
  host.notify_locale_changed(true);
  drain_glib_events();
  if (collector.events.size() != after_stop) {
    std::cerr << "FAIL: events emitted after stop_watching\n";
    return 1;
  }

  host.start_watching(sink, sc::kSurface, false);
  host.stop_watching();
  drain_glib_events();

  std::cout << "PASS: system_env_gtk_self_test (" << collector.events.size() << " wire events)\n";
  return 0;
}

struct GuiState {
  std::unique_ptr<GtkSystemEnvHost> host;
  EventCollector collector{};
  GtkButton* toggle_btn = nullptr;
  bool subscribed = false;
  double current_scale = 1.0;
};

void on_refresh(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    st->collector.refresh_snapshot_label();
    st->collector.append_log("refresh -> snapshot updated");
  } catch (const std::exception& err) {
    st->collector.safe_append_log("refresh -> ", err.what());
  } catch (...) {
    st->collector.safe_append_log("refresh -> unknown error");
  }
}

void on_toggle_subscription(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    if (st->subscribed) {
      st->host->stop_watching();
      st->subscribed = false;
      if (st->toggle_btn != nullptr) {
        gtk_button_set_label(st->toggle_btn, "Start Subscription");
      }
      st->collector.append_log("subscription -> stopped");
    } else {
      NvDirectEventSink sink{&st->collector, &EventCollector::on_direct_event};
      st->host->start_watching(sink, sc::kSurface, true);
      st->subscribed = true;
      if (st->toggle_btn != nullptr) {
        gtk_button_set_label(st->toggle_btn, "Stop Subscription");
      }
      st->collector.append_log("subscription -> started");
    }
  } catch (const std::exception& err) {
    st->collector.safe_append_log("subscription -> ", err.what());
  } catch (...) {
    st->collector.safe_append_log("subscription -> unknown error");
  }
}

void on_toggle_scale(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    st->current_scale = (st->current_scale < 1.5) ? 2.0 : 1.0;
    st->host->set_scale_factor(st->current_scale);
    st->collector.refresh_snapshot_label();
  } catch (const std::exception& err) {
    st->collector.safe_append_log("set_scale_factor -> ", err.what());
  } catch (...) {
    st->collector.safe_append_log("set_scale_factor -> unknown error");
  }
}

void on_force_locale(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    st->host->notify_locale_changed(true);
  } catch (const std::exception& err) {
    st->collector.safe_append_log("notify_locale_changed -> ", err.what());
  } catch (...) {
    st->collector.safe_append_log("notify_locale_changed -> unknown error");
  }
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    if (st->host != nullptr) {
      st->host->stop_watching();
    }
  } catch (...) {
  }
  st->collector.snapshot_label = nullptr;
  st->collector.log_buffer = nullptr;
  st->collector.host = nullptr;
  st->toggle_btn = nullptr;
  st->subscribed = false;
  st->host.reset();
}

void on_activate(GtkApplication* app, gpointer user_data) {
  if (app == nullptr || user_data == nullptr) return;
  GtkWidget* window = nullptr;
  try {
    if (GtkWindow* existing = gtk_application_get_active_window(app)) {
      gtk_window_present(existing);
      return;
    }

    auto* st = static_cast<GuiState*>(user_data);
    st->host = std::make_unique<GtkSystemEnvHost>();
    st->collector.host = st->host.get();

    window = gtk_application_window_new(app);
    gtk_window_set_title(GTK_WINDOW(window), "NV SystemEnv GTK4 Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 740, 520);
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new(
            "GtkSystemEnvHost: org.freedesktop.portal.Settings + GtkSettings + POSIX locale"));

    GtkWidget* snapshot = gtk_label_new("");
    gtk_label_set_xalign(GTK_LABEL(snapshot), 0.0f);
    gtk_label_set_selectable(GTK_LABEL(snapshot), TRUE);
    st->collector.snapshot_label = GTK_LABEL(snapshot);
    gtk_box_append(GTK_BOX(root), snapshot);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget* refresh_btn = gtk_button_new_with_label("Refresh Snapshot");
    GtkWidget* toggle_btn = gtk_button_new_with_label("Stop Subscription");
    GtkWidget* scale_btn = gtk_button_new_with_label("Toggle Scale (1x/2x)");
    GtkWidget* locale_btn = gtk_button_new_with_label("Emit Locale Event");
    st->toggle_btn = GTK_BUTTON(toggle_btn);
    g_signal_connect(refresh_btn, "clicked", G_CALLBACK(on_refresh), st);
    g_signal_connect(toggle_btn, "clicked", G_CALLBACK(on_toggle_subscription), st);
    g_signal_connect(scale_btn, "clicked", G_CALLBACK(on_toggle_scale), st);
    g_signal_connect(locale_btn, "clicked", G_CALLBACK(on_force_locale), st);
    gtk_box_append(GTK_BOX(row), refresh_btn);
    gtk_box_append(GTK_BOX(row), toggle_btn);
    gtk_box_append(GTK_BOX(row), scale_btn);
    gtk_box_append(GTK_BOX(row), locale_btn);
    gtk_box_append(GTK_BOX(root), row);

    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    gtk_widget_set_vexpand(text_view, TRUE);
    st->collector.log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    gtk_box_append(GTK_BOX(root), text_view);

    gtk_window_set_child(GTK_WINDOW(window), root);

    try {
      NvDirectEventSink sink{&st->collector, &EventCollector::on_direct_event};
      st->host->start_watching(sink, sc::kSurface, true);
      st->subscribed = true;
    } catch (const std::exception& err) {
      st->subscribed = false;
      if (st->toggle_btn != nullptr) {
        gtk_button_set_label(st->toggle_btn, "Start Subscription");
      }
      std::cerr << "initial start_watching error: " << err.what() << "\n";
      st->collector.safe_append_log("initial start_watching -> ", err.what());
    } catch (...) {
      st->subscribed = false;
      if (st->toggle_btn != nullptr) {
        gtk_button_set_label(st->toggle_btn, "Start Subscription");
      }
      std::cerr << "initial start_watching unknown error\n";
      st->collector.safe_append_log("initial start_watching -> unknown error");
    }

    try {
      st->collector.refresh_snapshot_label();
    } catch (const std::exception& err) {
      std::cerr << "initial refresh_snapshot_label error: " << err.what() << "\n";
      st->collector.safe_append_log("initial refresh_snapshot_label -> ", err.what());
    } catch (...) {
      std::cerr << "initial refresh_snapshot_label unknown error\n";
      st->collector.safe_append_log("initial refresh_snapshot_label -> unknown error");
    }

    gtk_window_present(GTK_WINDOW(window));
  } catch (const std::exception& err) {
    try {
      std::cerr << "on_activate error: " << err.what() << "\n";
    } catch (...) {
    }
    if (window != nullptr) {
      gtk_window_destroy(GTK_WINDOW(window));
    }
  } catch (...) {
    try {
      std::cerr << "on_activate unknown error\n";
    } catch (...) {
    }
    if (window != nullptr) {
      gtk_window_destroy(GTK_WINDOW(window));
    }
  }
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.systemenv.gtk", G_APPLICATION_DEFAULT_FLAGS);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  if (state.host != nullptr) {
    state.host->stop_watching();
    state.host.reset();
  }
  g_object_unref(app);
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test();
    }
  }
  return run_gui(argc, argv);
}
