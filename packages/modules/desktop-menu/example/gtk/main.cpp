// Standalone GTK4 showcase for `nativeview-desktop-menu` (`GtkDesktopMenuHost`).
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#include <gtk/gtk.h>

#include <nv/desktop_menu/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::desktop_menu::GtkDesktopMenuHost;
namespace sc = nv::desktop_menu::showcase;

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  GtkTextBuffer* log_buffer = nullptr;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                 uint32_t event_id, uint32_t, const uint8_t* ptr, size_t len) {
    try {
      if (ctx == nullptr || service_id != NV_MOD_DESKTOP_MENU_SERVICE_ID) {
        return NV_MOD_OK;
      }
      auto* self = static_cast<EventCollector*>(ctx);
      auto decoded = sc::decode_wire_event(event_id, ptr, len);
      if (self->log_buffer != nullptr) {
        GtkTextIter end{};
        gtk_text_buffer_get_end_iter(self->log_buffer, &end);
        const std::string line = decoded.summary + "\n";
        gtk_text_buffer_insert(self->log_buffer, &end, line.c_str(), static_cast<int>(line.size()));
      }
      self->events.push_back(std::move(decoded));
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_INTERNAL_ERROR;
    }
  }
};

void drain_glib_events() {
  while (g_main_context_iteration(nullptr, FALSE)) {}
}

int run_self_test() {
  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  GtkDesktopMenuHost host(sink, nullptr);
  const NvSurfaceToken surface{sc::kSurfaceId, 1u};
  host.set_target_surface(surface);

  const auto caps = host.capabilities(surface);
  if (!caps.hasAppMenuBar || !caps.hasWindowMenuBar || !caps.hasNativeContextMenu) {
    std::cerr << "FAIL: unexpected GtkDesktopMenuHost capabilities\n";
    host.shutdown();
    return 1;
  }

  host.setAppMenu(surface, sc::build_sample_app_menu());
  if (host.app_menu_model() == nullptr || host.action_for_item(sc::kNewItemId) == nullptr ||
      host.action_for_item(sc::kWordWrapItemId) == nullptr) {
    std::cerr << "FAIL: expected GMenu / GSimpleAction objects were not built\n";
    host.shutdown();
    return 1;
  }

  // Activate real GSimpleAction and verify generated wire MenuActionEvent decoding.
  if (!host.activate_item_action(sc::kNewItemId)) {
    std::cerr << "FAIL: activate_item_action(kNewItemId) returned false\n";
    host.shutdown();
    return 1;
  }
  drain_glib_events();
  if (collector.events.empty() || collector.events.back().item_id != sc::kNewItemId) {
    std::cerr << "FAIL: GSimpleAction activation did not emit expected MenuActionEvent\n";
    host.shutdown();
    return 1;
  }

  // O(1) updateItem mutates label, enabled, and checked state in place.
  nv::hybrid::MenuItemPatch patch{};
  patch.itemId = sc::kWordWrapItemId;
  patch.label = "Soft Word Wrap";
  patch.checked = false;
  patch.enabled = false;
  host.updateItem(surface, patch);
  if (host.item_label(sc::kWordWrapItemId) != "Soft Word Wrap" ||
      host.item_checked(sc::kWordWrapItemId) || host.item_enabled(sc::kWordWrapItemId)) {
    std::cerr << "FAIL: updateItem did not mutate GTK action record\n";
    host.shutdown();
    return 1;
  }

  // Radio group mutual exclusion via real GSimpleAction activation.
  if (!host.activate_item_action(sc::kThemeDarkId)) {
    std::cerr << "FAIL: activate_item_action(kThemeDarkId) returned false\n";
    host.shutdown();
    return 1;
  }
  drain_glib_events();
  if (!host.item_checked(sc::kThemeDarkId) || host.item_checked(sc::kThemeLightId)) {
    std::cerr << "FAIL: GTK radio group mutual exclusion failed\n";
    host.shutdown();
    return 1;
  }

  // Per-window menu bar model coverage.
  host.setWindowMenu(surface, sc::kSurfaceId, sc::build_sample_app_menu());
  if (host.window_menu_model(sc::kSurfaceId) == nullptr) {
    std::cerr << "FAIL: setWindowMenu did not build window GMenuModel\n";
    host.shutdown();
    return 1;
  }

  // Embedded NUL label must be rejected with exact NV_MOD_INVALID_ARG.
  bool rejected_nul = false;
  try {
    host.setAppMenu(surface, sc::build_embedded_nul_menu());
  } catch (const nv::host::DirectError& err) {
    rejected_nul = (err.code() == NV_MOD_INVALID_ARG);
  }
  if (!rejected_nul) {
    std::cerr << "FAIL: embedded NUL label was not rejected with NV_MOD_INVALID_ARG\n";
    host.shutdown();
    return 1;
  }

  // Context menu request exercises GMenu construction and headless contextMenuClosed wire delivery.
  nv::hybrid::ContextMenuRequest ctx_req{};
  ctx_req.requestId = 42u;
  ctx_req.surfaceId = sc::kSurfaceId;
  ctx_req.x = 64.0f;
  ctx_req.y = 48.0f;
  ctx_req.items = sc::build_sample_context_menu();
  const size_t before_ctx = collector.events.size();
  host.showContextMenu(surface, ctx_req);
  drain_glib_events();
  bool saw_ctx_closed = false;
  for (size_t i = before_ctx; i < collector.events.size(); ++i) {
    if (collector.events[i].event_id == NV_MOD_DESKTOP_MENU_EVENT_CONTEXT_MENU_CLOSED &&
        collector.events[i].request_id == 42u) {
      saw_ctx_closed = true;
      break;
    }
  }
  if (!saw_ctx_closed) {
    std::cerr << "FAIL: headless showContextMenu did not emit contextMenuClosed(req=42)\n";
    host.shutdown();
    return 1;
  }

  // StatusNotifierItem tray lifecycle: OK with live D-Bus watcher or honest NV_MOD_UNSUPPORTED.
  bool tray_installed = false;
  try {
    host.setTrayIcon(surface, sc::build_sample_tray_spec());
    tray_installed = true;
  } catch (const nv::host::DirectError& err) {
    if (err.code() != NV_MOD_UNSUPPORTED) {
      std::cerr << "FAIL: setTrayIcon failed with unexpected status " << err.code() << "\n";
      host.shutdown();
      return 1;
    }
  }
  nv::hybrid::TrayIconPatch tray_patch{};
  tray_patch.trayId = sc::kTrayId;
  tray_patch.tooltip = "NativeView GTK4 Tray Updated";
  if (tray_installed) {
    host.updateTrayIcon(surface, tray_patch);
    host.removeTrayIcon(surface, sc::kTrayId);
  } else {
    bool rejected_update = false;
    try {
      host.updateTrayIcon(surface, tray_patch);
    } catch (const nv::host::DirectError& err) {
      rejected_update = (err.code() == NV_MOD_NOT_FOUND || err.code() == NV_MOD_UNSUPPORTED);
    }
    if (!rejected_update) {
      std::cerr << "FAIL: updateTrayIcon without tray did not reject cleanly\n";
      host.shutdown();
      return 1;
    }
    bool rejected_remove = false;
    try {
      host.removeTrayIcon(surface, sc::kTrayId);
    } catch (const nv::host::DirectError& err) {
      rejected_remove = (err.code() == NV_MOD_NOT_FOUND || err.code() == NV_MOD_UNSUPPORTED);
    }
    if (!rejected_remove) {
      std::cerr << "FAIL: removeTrayIcon without tray did not reject cleanly\n";
      host.shutdown();
      return 1;
    }
  }

  host.shutdown();
  drain_glib_events();
  std::cout << "PASS: desktop_menu_gtk_self_test (" << collector.events.size() << " wire events)\n";
  return 0;
}

struct GuiState {
  EventCollector collector{};
  std::unique_ptr<GtkDesktopMenuHost> host;
  GtkWidget* window = nullptr;
  GtkWidget* tray_btn = nullptr;
  NvSurfaceToken surface{sc::kSurfaceId, 1u};
  bool word_wrap = true;
  bool tray_installed = false;
  uint64_t next_ctx_id = 1u;

  void append_log(const std::string& line) {
    if (collector.log_buffer == nullptr) return;
    GtkTextIter end{};
    gtk_text_buffer_get_end_iter(collector.log_buffer, &end);
    const std::string text = line + "\n";
    gtk_text_buffer_insert(collector.log_buffer, &end, text.c_str(), static_cast<int>(text.size()));
  }
};

void on_toggle_wrap(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->host) return;
  try {
    const bool next_wrap = !st->word_wrap;
    nv::hybrid::MenuItemPatch patch{};
    patch.itemId = sc::kWordWrapItemId;
    patch.checked = next_wrap;
    patch.label = next_wrap ? "Word Wrap (On)" : "Word Wrap (Off)";
    st->host->updateItem(st->surface, patch);
    st->word_wrap = next_wrap;
    st->append_log("updateItem -> " + *patch.label);
  } catch (const nv::host::DirectError& err) {
    st->append_log("updateItem -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("updateItem -> error: ") + err.what());
  } catch (...) {
    st->append_log("updateItem -> unknown error");
  }
}

void on_show_context(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->host) return;
  try {
    nv::hybrid::ContextMenuRequest req{};
    req.requestId = st->next_ctx_id++;
    req.surfaceId = sc::kSurfaceId;
    req.x = 120.0f;
    req.y = 120.0f;
    req.items = sc::build_sample_context_menu();
    st->host->showContextMenu(st->surface, req);
  } catch (const nv::host::DirectError& err) {
    st->append_log("showContextMenu -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("showContextMenu -> error: ") + err.what());
  } catch (...) {
    st->append_log("showContextMenu -> unknown error");
  }
}

void on_toggle_tray(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->host) return;
  try {
    if (!st->tray_installed) {
      st->host->setTrayIcon(st->surface, sc::build_sample_tray_spec());
      st->tray_installed = true;
      if (st->tray_btn != nullptr) {
        gtk_button_set_label(GTK_BUTTON(st->tray_btn), "Remove Tray Icon");
      }
      st->append_log("setTrayIcon -> OK");
    } else {
      st->host->removeTrayIcon(st->surface, sc::kTrayId);
      st->tray_installed = false;
      if (st->tray_btn != nullptr) {
        gtk_button_set_label(GTK_BUTTON(st->tray_btn), "Install Tray Icon");
      }
      st->append_log("removeTrayIcon -> OK");
    }
  } catch (const nv::host::DirectError& err) {
    st->append_log("tray -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("tray -> error: ") + err.what());
  } catch (...) {
    st->append_log("tray -> unknown error");
  }
}

void on_probe_nul(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->host) return;
  try {
    st->host->setAppMenu(st->surface, sc::build_embedded_nul_menu());
    st->append_log("probe -> UNEXPECTED OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("probe -> rejected status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("probe -> error: ") + err.what());
  } catch (...) {
    st->append_log("probe -> unknown error");
  }
}

void on_text_view_destroy(GtkWidget*, gpointer user_data) {
  try {
    auto* st = static_cast<GuiState*>(user_data);
    if (st != nullptr) {
      st->collector.log_buffer = nullptr;
    }
  } catch (...) {
  }
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  try {
    auto* st = static_cast<GuiState*>(user_data);
    if (st == nullptr) return;
    st->collector.log_buffer = nullptr;
    st->window = nullptr;
    st->tray_btn = nullptr;
    if (st->host) {
      st->host->detach_window(sc::kSurfaceId);
    }
  } catch (const std::exception& err) {
    std::cerr << "on_window_destroy error: " << err.what() << "\n";
  } catch (...) {
  }
}

void on_shutdown(GApplication*, gpointer user_data) {
  try {
    auto* st = static_cast<GuiState*>(user_data);
    if (st == nullptr) return;
    st->collector.log_buffer = nullptr;
    st->window = nullptr;
    st->tray_btn = nullptr;
    st->tray_installed = false;
    if (st->host) {
      st->host->shutdown();
      st->host.reset();
    }
  } catch (const std::exception& err) {
    std::cerr << "on_shutdown error: " << err.what() << "\n";
  } catch (...) {
  }
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    if (st->window != nullptr) {
      gtk_window_present(GTK_WINDOW(st->window));
      return;
    }

    GtkWidget* window = gtk_application_window_new(app);
    st->window = window;
    gtk_window_set_title(GTK_WINDOW(window), "NV DesktopMenu GTK4 Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 720, 480);

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    GtkWidget* menu_bar_box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_box_append(GTK_BOX(root), menu_bar_box);

    GtkWidget* header = gtk_label_new(
        "GtkDesktopMenuHost: GMenu + GSimpleAction + O(1) updateItem + GtkPopoverMenu + SNI");
    gtk_box_append(GTK_BOX(root), header);

    GtkWidget* btn_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget* toggle_btn = gtk_button_new_with_label("Toggle Word Wrap (O(1))");
    GtkWidget* ctx_btn = gtk_button_new_with_label("Show Context Menu");
    GtkWidget* tray_btn = gtk_button_new_with_label("Install Tray Icon");
    GtkWidget* probe_btn = gtk_button_new_with_label("Probe Embedded NUL");
    st->tray_btn = tray_btn;
    g_signal_connect(toggle_btn, "clicked", G_CALLBACK(on_toggle_wrap), st);
    g_signal_connect(ctx_btn, "clicked", G_CALLBACK(on_show_context), st);
    g_signal_connect(tray_btn, "clicked", G_CALLBACK(on_toggle_tray), st);
    g_signal_connect(probe_btn, "clicked", G_CALLBACK(on_probe_nul), st);
    gtk_box_append(GTK_BOX(btn_row), toggle_btn);
    gtk_box_append(GTK_BOX(btn_row), ctx_btn);
    gtk_box_append(GTK_BOX(btn_row), tray_btn);
    gtk_box_append(GTK_BOX(btn_row), probe_btn);
    gtk_box_append(GTK_BOX(root), btn_row);

    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    gtk_widget_set_vexpand(text_view, TRUE);
    st->collector.log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    g_signal_connect(text_view, "destroy", G_CALLBACK(on_text_view_destroy), st);
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);
    gtk_box_append(GTK_BOX(root), text_view);

    gtk_window_set_child(GTK_WINDOW(window), root);

    if (!st->host) {
      NvDirectEventSink sink{&st->collector, &EventCollector::on_direct_event};
      st->host = std::make_unique<GtkDesktopMenuHost>(sink, app);
      st->host->set_target_surface(st->surface);
    }
    st->host->attach_window(sc::kSurfaceId, window, root, menu_bar_box);
    st->host->setAppMenu(st->surface, sc::build_sample_app_menu());
    st->host->setWindowMenu(st->surface, sc::kSurfaceId, sc::build_sample_app_menu());

    gtk_window_present(GTK_WINDOW(window));
  } catch (const nv::host::DirectError& err) {
    std::cerr << "on_activate DirectError: status=" << err.code() << " " << err.what() << "\n";
  } catch (const std::exception& err) {
    std::cerr << "on_activate error: " << err.what() << "\n";
  } catch (...) {
    std::cerr << "on_activate unknown error\n";
  }
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.desktopmenu.gtk", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_shutdown), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  if (state.host) {
    state.host->shutdown();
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
