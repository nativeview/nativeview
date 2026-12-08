// Standalone GTK4 showcase for `nativeview-app-scene` (`nv::app_scene::GtkAppSceneHost`).
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

#include <gtk/gtk.h>

#include <nv/app_scene/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::app_scene::GtkAppSceneHost;
using nv::app_scene::LayerShellMargins;
using nv::app_scene::SceneHostCallbacks;
namespace sc = nv::app_scene::showcase;

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  GtkTextBuffer* log_buffer = nullptr;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                 uint32_t event_id, uint32_t, const uint8_t* ptr,
                                 size_t len) noexcept {
    try {
      if (ctx == nullptr || service_id != NV_MOD_APP_SCENE_SERVICE_ID) return NV_MOD_OK;
      auto* self = static_cast<EventCollector*>(ctx);
      auto decoded = sc::decode_wire_event(event_id, ptr, len);
      if (self->log_buffer != nullptr) {
        GtkTextIter end{};
        gtk_text_buffer_get_end_iter(self->log_buffer, &end);
        const std::string line = "[wire] " + decoded.summary + "\n";
        gtk_text_buffer_insert(self->log_buffer, &end, line.c_str(),
                               static_cast<int>(line.size()));
      }
      self->events.push_back(std::move(decoded));
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_INTERNAL_ERROR;
    }
  }
};

int run_self_test() {
  // Isolate Linux D-Bus and X11 in-process so direct `--self-test` invocations never connect
  // to a live session bus or autolaunch `dbus-launch` outside CTest.
  g_unsetenv("DBUS_SESSION_BUS_ADDRESS");
  g_unsetenv("XDG_RUNTIME_DIR");
  g_unsetenv("DISPLAY");

  auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  GtkAppSceneHost host({nullptr, nullptr}, nullptr, gate);
  host.set_target_surface(sc::kSurface);
  host.set_event_sink(sink);
  host.register_root_surface(static_cast<uint8_t>(nv::hybrid::AppPresence::Standard), 760, 480,
                             "Root", /*open_in_wm=*/true);

  // 1. Direct-FFI ops table + retained snapshots.
  nv::hybrid::AppSceneHostRegistration reg(host);
  const auto* ops = reg.ops();
  if (ops == nullptr || ops->interface_id != NV_MOD_APP_SCENE_SERVICE_ID ||
      ops->schema_hash != NV_MOD_APP_SCENE_SCHEMA_HASH) {
    std::cerr << "FAIL: AppSceneHostRegistration ops mismatch\n";
    return 1;
  }
  if (!sc::has_event_id(collector.events, NV_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED) ||
      !sc::has_event_id(collector.events, NV_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED)) {
    std::cerr << "FAIL: retained DisplaysChanged/PresenceChanged snapshots missing\n";
    return 1;
  }

  // 2. Capabilities + headless display enumeration + layer-shell margin calculation.
  const auto caps = host.capabilities(sc::kSurface);
  if (!caps.supportsMultiSurface || !caps.supportsAccessoryMode || !caps.supportsAnchoredFlyout ||
      !caps.supportsSheet || caps.supportsPip) {
    std::cerr << "FAIL: unexpected GtkAppSceneHost capabilities\n";
    return 1;
  }
  const auto displays = host.listDisplays(sc::kSurface);
  if (displays.empty() || displays[0].scaleFactor <= 0.0f) {
    std::cerr << "FAIL: listDisplays returned invalid display list\n";
    return 1;
  }

  const LayerShellMargins top_m = GtkAppSceneHost::compute_layer_shell_margins(
      nv::hybrid::ScreenRect{100.0f, 40.0f, 320.0f, 220.0f}, 0, 0, 1920, 1080,
      nv::hybrid::FlyoutEdge::Top);
  const LayerShellMargins bot_m = GtkAppSceneHost::compute_layer_shell_margins(
      nv::hybrid::ScreenRect{100.0f, 40.0f, 320.0f, 220.0f}, 0, 0, 1920, 1080,
      nv::hybrid::FlyoutEdge::Bottom);
  if (top_m.left != 100 || top_m.vertical_edge != 3 || top_m.vertical_margin != 820 ||
      bot_m.left != 100 || bot_m.vertical_edge != 2 || bot_m.vertical_margin != 40) {
    std::cerr << "FAIL: compute_layer_shell_margins geometry mismatch\n";
    return 1;
  }

  // 3. Multi-surface callbacks + lifecycle + wire events (headless without display server).
  std::unordered_map<uint32_t, std::string> realized_titles;
  std::unordered_map<uint32_t, nv::hybrid::FlyoutEdge> flyout_edges;
  size_t hibernate_calls = 0u;
  size_t show_calls = 0u;
  size_t focus_calls = 0u;
  size_t normal_bounds_calls = 0u;
  size_t flyout_bounds_calls = 0u;
  size_t state_calls = 0u;
  nv::hybrid::SceneState last_state = nv::hybrid::SceneState::Normal;
  SceneHostCallbacks cb{};
  cb.on_realize_surface = [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
                              const nv::hybrid::ScreenRect&) {
    realized_titles[sid] = spec.title;
    if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
      flyout_edges[sid] = spec.preferredEdge;
    }
  };
  cb.on_show_surface = [&](uint32_t, const nv::hybrid::ScreenRect&) { ++show_calls; };
  cb.on_hibernate_surface = [&](uint32_t) { ++hibernate_calls; };
  cb.on_close_surface = [&](uint32_t sid) {
    realized_titles.erase(sid);
    flyout_edges.erase(sid);
  };
  cb.on_focus_surface = [&](uint32_t) { ++focus_calls; };
  cb.on_set_title = [&](uint32_t sid, std::string_view title) {
    realized_titles[sid] = std::string(title);
  };
  cb.on_set_bounds = [&](uint32_t sid, const nv::hybrid::ScreenRect&) {
    if (flyout_edges.contains(sid)) {
      ++flyout_bounds_calls;
    } else {
      ++normal_bounds_calls;
    }
  };
  cb.on_set_state = [&](uint32_t, nv::hybrid::SceneState state) {
    ++state_calls;
    last_state = state;
  };
  host.set_callbacks(std::move(cb));

  const uint32_t settings_id = host.openSurface(sc::kSurface, sc::make_secondary_spec());
  const uint32_t reused_id = host.openSurface(sc::kSurface, sc::make_secondary_spec());
  if (settings_id == 0u || reused_id != settings_id || !realized_titles.contains(settings_id) ||
      focus_calls != 1u || flyout_edges.contains(settings_id)) {
    std::cerr << "FAIL: secondary singleton open/reuse/focus mismatch\n";
    return 1;
  }
  host.setSurfaceTitle(sc::kSurface, settings_id, "Updated GTK Settings");
  if (realized_titles[settings_id] != "Updated GTK Settings") {
    std::cerr << "FAIL: on_set_title callback did not fire\n";
    return 1;
  }
  host.setSurfaceBounds(sc::kSurface, settings_id,
                        nv::hybrid::ScreenRect{40.0f, 60.0f, 460.0f, 320.0f});
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Maximized);
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Fullscreen);
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Normal);
  if (normal_bounds_calls != 1u || flyout_bounds_calls != 0u || state_calls != 3u ||
      last_state != nv::hybrid::SceneState::Normal) {
    std::cerr << "FAIL: on_set_bounds / on_set_state callbacks did not dispatch cleanly\n";
    return 1;
  }

  // 4. Anchored flyout toggle -> reanchor -> hibernate -> wake -> outside dismiss.
  const auto flyout_spec = sc::make_flyout_spec();
  const auto flyout_opt = host.toggleSurface(sc::kSurface, flyout_spec);
  if (!flyout_opt.has_value() || !flyout_edges.contains(*flyout_opt)) {
    std::cerr << "FAIL: toggleSurface did not open flyout\n";
    return 1;
  }
  const uint32_t flyout_id = *flyout_opt;
  const auto reanchor =
      sc::make_reanchor_spec(flyout_id, nv::hybrid::ScreenRect{540.0f, 0.0f, 24.0f, 24.0f});
  flyout_edges[flyout_id] = reanchor.preferredEdge;
  host.reanchorFlyout(sc::kSurface, reanchor);
  if (flyout_bounds_calls != 1u) {
    std::cerr << "FAIL: reanchorFlyout did not route through flyout on_set_bounds\n";
    return 1;
  }
  if (host.toggleSurface(sc::kSurface, flyout_spec).has_value() || hibernate_calls != 1u) {
    std::cerr << "FAIL: second toggleSurface did not hibernate flyout\n";
    return 1;
  }
  const auto woken = host.toggleSurface(sc::kSurface, flyout_spec);
  if (!woken.has_value() || *woken != flyout_id || show_calls != 1u) {
    std::cerr << "FAIL: third toggleSurface did not wake flyout\n";
    return 1;
  }
  host.notify_flyout_dismissed(flyout_id, nv::hybrid::SurfaceLifecycleKind::DismissedOutside);
  if (!sc::has_lifecycle_event(collector.events, flyout_id,
                               nv::hybrid::SurfaceLifecycleKind::DismissedOutside)) {
    std::cerr << "FAIL: DismissedOutside wire event missing\n";
    return 1;
  }

  // 5. Sheet open + non-forced close veto handshake.
  const uint32_t sheet_id = host.openSurface(sc::kSurface, sc::make_sheet_spec(settings_id));
  host.closeSurface(sc::kSurface, sheet_id, /*force=*/false);
  if (!sc::has_lifecycle_event(collector.events, sheet_id,
                               nv::hybrid::SurfaceLifecycleKind::CloseRequested)) {
    std::cerr << "FAIL: CloseRequested wire event missing\n";
    return 1;
  }
  host.respondCloseRequest(sc::kSurface, sheet_id, /*allow=*/true);
  if (realized_titles.contains(sheet_id) ||
      !sc::has_lifecycle_event(collector.events, sheet_id, nv::hybrid::SurfaceLifecycleKind::Closed)) {
    std::cerr << "FAIL: respondCloseRequest(allow=true) did not close sheet\n";
    return 1;
  }

  // 6. AppPresence cycling + honest headless badge NV_MOD_UNSUPPORTED.
  host.setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Accessory);
  if (host.effective_presence() != nv::hybrid::AppPresence::Accessory ||
      host.should_exit_on_last_window_closed()) {
    std::cerr << "FAIL: Accessory presence state mismatch\n";
    return 1;
  }
  host.setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Standard);
  if (host.effective_presence() != nv::hybrid::AppPresence::Standard) {
    std::cerr << "FAIL: Standard presence state mismatch\n";
    return 1;
  }

  std::string detail;
  if (!sc::expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { host.setAppBadge(sc::kSurface, std::string("5")); },
          "headless setAppBadge", &detail)) {
    std::cerr << "FAIL: " << detail << "\n";
    return 1;
  }

  // 7. Policy validation probes (all NV_MOD_INVALID_ARG).
  if (!sc::verify_policy_validation_probes(host, &detail)) {
    std::cerr << "FAIL: policy validation probe failed: " << detail << "\n";
    return 1;
  }

  host.closeSurface(sc::kSurface, flyout_id, /*force=*/true);
  host.closeSurface(sc::kSurface, settings_id, /*force=*/true);
  host.shutdown();
  gate->close();

  std::cout << "PASS: app_scene_gtk_self_test (" << collector.events.size() << " wire events; "
            << detail << ")\n";
  return 0;
}

struct GuiState {
  EventCollector collector{};
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate =
      std::make_shared<nv::os_modules::UiDispatchGate>();
  std::unique_ptr<GtkAppSceneHost> host;
  GtkApplication* app = nullptr;
  GtkWindow* root_window = nullptr;
  GtkLabel* status_label = nullptr;
  std::unordered_map<uint32_t, GtkWindow*> child_windows;
  std::unordered_map<uint32_t, nv::hybrid::FlyoutEdge> flyout_edges;
  uint32_t flyout_sid = 0u;
  bool reanchor_alt = false;

  void append_log(const std::string& line) noexcept {
    try {
      if (collector.log_buffer == nullptr) return;
      GtkTextIter end{};
      gtk_text_buffer_get_end_iter(collector.log_buffer, &end);
      const std::string text = line + "\n";
      gtk_text_buffer_insert(collector.log_buffer, &end, text.c_str(),
                             static_cast<int>(text.size()));
    } catch (...) {
    }
  }

  void refresh_status() noexcept {
    try {
      if (status_label == nullptr || host == nullptr) return;
      const auto caps = host->capabilities(sc::kSurface);
      const auto displays = host->listDisplays(sc::kSurface);
      const std::string text =
          "presence=" + std::string(sc::presence_name(host->effective_presence())) +
          " | held=" + (host->holds_application() ? "yes" : "no") +
          " | open=" + std::to_string(host->open_surface_count()) + "\n" +
          sc::format_capabilities(caps) + "\n" + sc::format_displays(displays);
      gtk_label_set_text(status_label, text.c_str());
    } catch (...) {
    }
  }

  void close_children() noexcept {
    try {
      auto copy = std::move(child_windows);
      child_windows.clear();
      flyout_edges.clear();
      flyout_sid = 0u;
      for (auto& [_, win] : copy) {
        if (win != nullptr) gtk_window_destroy(win);
      }
    } catch (...) {
    }
  }

  void clear_widgets() noexcept {
    root_window = nullptr;
    status_label = nullptr;
    collector.log_buffer = nullptr;
  }
};

template <class Fn>
void run_gui_action(GuiState* st, const char* op_name, Fn&& fn) noexcept {
  if (st == nullptr || st->host == nullptr) return;
  try {
    fn(*st);
    st->refresh_status();
  } catch (const nv::host::DirectError& err) {
    st->append_log(std::string(op_name) + " -> status=" + std::to_string(err.code()) + " (" +
                   err.what() + ")");
  } catch (const std::exception& err) {
    st->append_log(std::string(op_name) + " -> " + err.what());
  } catch (...) {
    st->append_log(std::string(op_name) + " -> unknown error");
  }
}

void on_open_settings(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "openSurface", [](GuiState& st) {
    const uint32_t sid = st.host->openSurface(sc::kSurface, sc::make_secondary_spec());
    st.append_log("openSurface(settings) -> sid=" + std::to_string(sid));
  });
}

void on_toggle_flyout(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "toggleSurface", [](GuiState& st) {
    const auto res = st.host->toggleSurface(sc::kSurface, sc::make_flyout_spec());
    if (res.has_value()) {
      st.flyout_sid = *res;
      st.append_log("toggleSurface(popover) -> shown sid=" + std::to_string(*res));
    } else {
      st.append_log("toggleSurface(popover) -> hibernated/hidden");
    }
  });
}

void on_reanchor(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "reanchorFlyout", [](GuiState& st) {
    if (st.flyout_sid == 0u) {
      st.append_log("reanchorFlyout -> open flyout first");
      return;
    }
    st.reanchor_alt = !st.reanchor_alt;
    const nv::hybrid::ScreenRect anchor =
        st.reanchor_alt ? nv::hybrid::ScreenRect{560.0f, 0.0f, 28.0f, 24.0f}
                        : nv::hybrid::ScreenRect{260.0f, 0.0f, 28.0f, 24.0f};
    const auto spec = sc::make_reanchor_spec(st.flyout_sid, anchor);
    st.flyout_edges[st.flyout_sid] = spec.preferredEdge;
    st.host->reanchorFlyout(sc::kSurface, spec);
  });
}

void on_cycle_presence(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "setAppPresence", [](GuiState& st) {
    const auto next = sc::next_presence(st.host->effective_presence());
    st.host->setAppPresence(sc::kSurface, next);
  });
}

void on_set_badge(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "setAppBadge", [](GuiState& st) {
    st.host->setAppBadge(sc::kSurface, std::string("4"));
    st.append_log("setAppBadge -> OK");
  });
}

void on_probes(GtkButton*, gpointer data) noexcept {
  run_gui_action(static_cast<GuiState*>(data), "probes", [](GuiState& st) {
    std::string detail;
    const bool ok = sc::verify_policy_validation_probes(*st.host, &detail);
    st.append_log(std::string("probes -> ") + (ok ? "PASS: " : "FAIL: ") + detail);
  });
}

void on_window_destroy(GtkWidget*, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  st->clear_widgets();
  st->close_children();
  if (st->host != nullptr) {
    try {
      if (st->host->effective_presence() != nv::hybrid::AppPresence::Standard) {
        st->host->setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Standard);
      }
    } catch (...) {
    }
  }
  if (st->app != nullptr) {
    g_application_quit(G_APPLICATION(st->app));
  }
}

void on_child_window_destroy(GtkWidget* w, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  try {
    uint32_t closed_sid = 0u;
    for (auto it = st->child_windows.begin(); it != st->child_windows.end(); ++it) {
      if (GTK_WIDGET(it->second) == w) {
        closed_sid = it->first;
        st->child_windows.erase(it);
        break;
      }
    }
    if (closed_sid != 0u) {
      st->flyout_edges.erase(closed_sid);
      if (st->flyout_sid == closed_sid) st->flyout_sid = 0u;
      if (st->host != nullptr) {
        st->host->notify_surface_closed_external(closed_sid);
        st->refresh_status();
      }
    }
  } catch (...) {
  }
}

void on_app_shutdown(GApplication*, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  st->clear_widgets();
  st->close_children();
  if (st->host != nullptr) {
    st->host->shutdown();
    st->host.reset();
  }
  st->app = nullptr;
  st->gate->close();
}

void on_activate(GtkApplication* app, gpointer data) noexcept {
  auto* st = static_cast<GuiState*>(data);
  if (st == nullptr) return;
  if (st->root_window != nullptr) {
    gtk_window_present(st->root_window);
    return;
  }
  GtkWidget* window = nullptr;
  try {
    window = gtk_application_window_new(app);
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);
    gtk_window_set_title(GTK_WINDOW(window), "NV AppScene GTK4 Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 820, 540);
    st->root_window = GTK_WINDOW(window);

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_margin_top(root, 12);
    gtk_widget_set_margin_bottom(root, 12);
    gtk_widget_set_margin_start(root, 12);
    gtk_widget_set_margin_end(root, 12);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new(
            "GtkAppSceneHost: capabilities, monitors, AppPresence hold, multi-surface lifecycle"));

    GtkWidget* status = gtk_label_new("");
    gtk_label_set_xalign(GTK_LABEL(status), 0.0f);
    gtk_label_set_selectable(GTK_LABEL(status), TRUE);
    st->status_label = GTK_LABEL(status);
    gtk_box_append(GTK_BOX(root), status);

    GtkWidget* btn_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    auto add_btn = [&](const char* label, GCallback cb) {
      GtkWidget* btn = gtk_button_new_with_label(label);
      g_signal_connect(btn, "clicked", cb, st);
      gtk_box_append(GTK_BOX(btn_row), btn);
    };
    add_btn("Open Settings", G_CALLBACK(on_open_settings));
    add_btn("Toggle Flyout", G_CALLBACK(on_toggle_flyout));
    add_btn("Reanchor Flyout", G_CALLBACK(on_reanchor));
    add_btn("Cycle Presence", G_CALLBACK(on_cycle_presence));
    add_btn("Set Badge", G_CALLBACK(on_set_badge));
    add_btn("Probe Invalid", G_CALLBACK(on_probes));
    gtk_box_append(GTK_BOX(root), btn_row);

    GtkWidget* scrolled = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scrolled, TRUE);
    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    st->collector.log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), text_view);
    gtk_box_append(GTK_BOX(root), scrolled);

    gtk_window_set_child(GTK_WINDOW(window), root);

    st->host = std::make_unique<GtkAppSceneHost>(
        NvDirectEventSink{nullptr, nullptr}, app, st->gate);
    SceneHostCallbacks cb{};
    cb.on_realize_surface = [st](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
                                 const nv::hybrid::ScreenRect& b) {
      GtkWidget* child = gtk_window_new();
      gtk_window_set_title(GTK_WINDOW(child),
                           (spec.title.empty() ? spec.surfaceKey : spec.title).c_str());
      gtk_window_set_default_size(GTK_WINDOW(child),
                                  std::max(1, static_cast<int>(std::lround(b.width))),
                                  std::max(1, static_cast<int>(std::lround(b.height))));
      if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
        st->flyout_edges[sid] = spec.preferredEdge;
        (void)GtkAppSceneHost::configure_flyout_window(GTK_WINDOW(child), b, spec.preferredEdge);
      } else if (spec.role == nv::hybrid::SurfaceRole::Sheet && st->root_window != nullptr) {
        gtk_window_set_transient_for(GTK_WINDOW(child), st->root_window);
        gtk_window_set_modal(GTK_WINDOW(child), TRUE);
      }
      const std::string caption = "Surface #" + std::to_string(sid) + " (" + spec.surfaceKey + ")";
      gtk_window_set_child(GTK_WINDOW(child), gtk_label_new(caption.c_str()));
      g_signal_connect(child, "destroy", G_CALLBACK(on_child_window_destroy), st);
      st->child_windows[sid] = GTK_WINDOW(child);
      gtk_window_present(GTK_WINDOW(child));
    };
    cb.on_show_surface = [st](uint32_t sid, const nv::hybrid::ScreenRect& b) {
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end() && it->second) {
        if (auto fit = st->flyout_edges.find(sid); fit != st->flyout_edges.end()) {
          (void)GtkAppSceneHost::update_flyout_position(it->second, b, fit->second);
        } else {
          gtk_window_set_default_size(it->second,
                                      std::max(1, static_cast<int>(std::lround(b.width))),
                                      std::max(1, static_cast<int>(std::lround(b.height))));
        }
        gtk_widget_set_visible(GTK_WIDGET(it->second), TRUE);
        gtk_window_present(it->second);
      }
    };
    cb.on_hibernate_surface = [st](uint32_t sid) {
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end() && it->second) {
        gtk_widget_set_visible(GTK_WIDGET(it->second), FALSE);
      }
    };
    cb.on_close_surface = [st](uint32_t sid) {
      st->flyout_edges.erase(sid);
      if (st->flyout_sid == sid) st->flyout_sid = 0u;
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end()) {
        GtkWindow* w = it->second;
        st->child_windows.erase(it);
        if (w != nullptr) gtk_window_destroy(w);
      }
    };
    cb.on_focus_surface = [st](uint32_t sid) {
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end() && it->second) {
        gtk_widget_set_visible(GTK_WIDGET(it->second), TRUE);
        gtk_window_present(it->second);
      }
    };
    cb.on_set_title = [st](uint32_t sid, std::string_view title) {
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end() && it->second) {
        const std::string copy(title);
        gtk_window_set_title(it->second, copy.c_str());
      }
    };
    cb.on_set_bounds = [st](uint32_t sid, const nv::hybrid::ScreenRect& b) {
      if (auto it = st->child_windows.find(sid); it != st->child_windows.end() && it->second) {
        if (auto fit = st->flyout_edges.find(sid); fit != st->flyout_edges.end()) {
          (void)GtkAppSceneHost::update_flyout_position(it->second, b, fit->second);
        } else {
          gtk_window_set_default_size(it->second,
                                      std::max(1, static_cast<int>(std::lround(b.width))),
                                      std::max(1, static_cast<int>(std::lround(b.height))));
        }
      }
    };
    cb.on_set_state = [st](uint32_t sid, nv::hybrid::SceneState state) {
      auto it = st->child_windows.find(sid);
      if (it == st->child_windows.end() || it->second == nullptr) return;
      switch (state) {
        case nv::hybrid::SceneState::Minimized:
          gtk_window_minimize(it->second);
          break;
        case nv::hybrid::SceneState::Maximized:
          gtk_window_unfullscreen(it->second);
          gtk_window_maximize(it->second);
          break;
        case nv::hybrid::SceneState::Fullscreen:
          gtk_window_fullscreen(it->second);
          break;
        case nv::hybrid::SceneState::Normal:
          gtk_window_unfullscreen(it->second);
          gtk_window_unmaximize(it->second);
          gtk_window_present(it->second);
          break;
        case nv::hybrid::SceneState::Hibernated:
          gtk_widget_set_visible(GTK_WIDGET(it->second), FALSE);
          break;
      }
    };
    st->host->set_callbacks(std::move(cb));
    st->host->set_target_surface(sc::kSurface);
    st->host->set_event_sink(
        NvDirectEventSink{&st->collector, &EventCollector::on_direct_event});
    st->host->register_root_surface(static_cast<uint8_t>(nv::hybrid::AppPresence::Standard), 820,
                                    540, "NV AppScene GTK4 Showcase", /*open_in_wm=*/true);

    st->refresh_status();
    gtk_window_present(GTK_WINDOW(window));
  } catch (const std::exception& err) {
    try {
      std::cerr << "on_activate error: " << err.what() << "\n";
    } catch (...) {
    }
    if (window != nullptr) gtk_window_destroy(GTK_WINDOW(window));
  } catch (...) {
    try {
      std::cerr << "on_activate unknown error\n";
    } catch (...) {
    }
    if (window != nullptr) gtk_window_destroy(GTK_WINDOW(window));
  }
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.appscene.gtk", G_APPLICATION_NON_UNIQUE);
  state.app = app;
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_app_shutdown), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  on_app_shutdown(G_APPLICATION(app), &state);
  g_object_unref(app);
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) return run_self_test();
  }
  return run_gui(argc, argv);
}
