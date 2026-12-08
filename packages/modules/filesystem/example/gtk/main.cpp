// Standalone GTK4 showcase for `nativeview-filesystem` (`GtkFilesystemHost`).
#include <atomic>
#include <cstring>
#include <exception>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

#include <gtk/gtk.h>

#include <nv/filesystem/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::filesystem_gtk::GtkFilesystemHost;
namespace sc = nv::filesystem::showcase;

void drain_glib_events() {
  while (g_main_context_iteration(nullptr, FALSE)) {}
}

int run_self_test() {
  // Exercise `GtkFilesystemHost` standard paths, sandbox temp-dir I/O, filter sanitization,
  // generated C-ABI/wire validation, and async cancellation without requiring an X11/Wayland
  // display.
  auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
  GtkFilesystemHost host(nullptr, gate);

  // 1. Resolve all 6 StandardPathKind directories via GLib XDG helpers.
  std::string temp_dir;
  for (const auto& entry : sc::kStandardPaths) {
    const std::string resolved = host.standardPath(sc::kSurface, entry.kind);
    if (resolved.empty()) {
      std::cerr << "FAIL: standardPath(" << entry.label << ") returned empty string\n";
      return 1;
    }
    if (entry.kind == nv::hybrid::StandardPathKind::Temp) {
      temp_dir = resolved;
    }
  }

  // 2. Sandboxed write / read / list / delete round-trip under Temp (cleaned on scope exit).
  std::string detail;
  if (!sc::run_sandbox_file_roundtrip(std::filesystem::path(temp_dir), "gtk", &detail)) {
    std::cerr << "FAIL: temp sandbox round-trip failed: " << detail << "\n";
    return 1;
  }

  // 3. Extension sanitization + generated C-ABI / wire validation probes.
  if (!sc::verify_extension_sanitization_probes(&detail)) {
    std::cerr << "FAIL: extension sanitization probe failed: " << detail << "\n";
    return 1;
  }
  if (!sc::verify_wire_and_enum_probes(host, &detail)) {
    std::cerr << "FAIL: wire/enum probe failed: " << detail << "\n";
    return 1;
  }

#if GTK_CHECK_VERSION(4, 10, 0)
  // 4. Off-thread async pickFiles/saveFile queued onto GMainContext + cancel before dispatch
  //    completes deterministically with NV_MOD_CANCELLED even with no GUI display.
  std::atomic<int32_t> pick_status{0};
  std::atomic<bool> pick_done{false};
  std::atomic<int32_t> save_status{0};
  std::atomic<bool> save_done{false};
  std::thread worker([&]() {
    host.pickFiles(sc::kSurface, 701u, sc::make_pick_options(temp_dir, true, false),
                   [&](int32_t st, std::vector<std::string>) {
                     pick_status.store(st, std::memory_order_release);
                     pick_done.store(true, std::memory_order_release);
                   });
    host.cancel(sc::kSurface, 701u);

    host.saveFile(sc::kSurface, 702u, sc::make_save_options(temp_dir),
                  [&](int32_t st, std::optional<std::string>) {
                    save_status.store(st, std::memory_order_release);
                    save_done.store(true, std::memory_order_release);
                  });
    host.cancel(sc::kSurface, 702u);
  });
  worker.join();
  drain_glib_events();
  if (!pick_done.load(std::memory_order_acquire) ||
      pick_status.load(std::memory_order_acquire) != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: async pickFiles cancel returned status="
              << pick_status.load(std::memory_order_acquire) << "\n";
    return 1;
  }
  if (!save_done.load(std::memory_order_acquire) ||
      save_status.load(std::memory_order_acquire) != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: async saveFile cancel returned status="
              << save_status.load(std::memory_order_acquire) << "\n";
    return 1;
  }

  // 5. Closed UiDispatchGate aborts pickFiles/saveFile synchronously with NV_MOD_CANCELLED.
  gate->close();
  int32_t closed_pick = 0;
  int32_t closed_save = 0;
  host.pickFiles(sc::kSurface, 703u, sc::make_pick_options(temp_dir),
                 [&](int32_t st, std::vector<std::string>) { closed_pick = st; });
  host.saveFile(sc::kSurface, 704u, sc::make_save_options(temp_dir),
                [&](int32_t st, std::optional<std::string>) { closed_save = st; });
  if (closed_pick != NV_MOD_CANCELLED || closed_save != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: closed gate did not abort with NV_MOD_CANCELLED (" << closed_pick << ", "
              << closed_save << ")\n";
    return 1;
  }
#else
  // GTK < 4.10 lacks GtkFileDialog; verify pickFiles/saveFile report NV_MOD_UNSUPPORTED.
  int32_t unsup_pick = 0;
  int32_t unsup_save = 0;
  host.pickFiles(sc::kSurface, 701u, sc::make_pick_options(temp_dir, true, false),
                 [&](int32_t st, std::vector<std::string>) { unsup_pick = st; });
  host.saveFile(sc::kSurface, 702u, sc::make_save_options(temp_dir),
                [&](int32_t st, std::optional<std::string>) { unsup_save = st; });
  if (unsup_pick != NV_MOD_UNSUPPORTED || unsup_save != NV_MOD_UNSUPPORTED) {
    std::cerr << "FAIL: GTK < 4.10 did not report NV_MOD_UNSUPPORTED (" << unsup_pick << ", "
              << unsup_save << ")\n";
    return 1;
  }
#endif

  std::cout << "PASS: filesystem_gtk_self_test (" << detail << ")\n";
  return 0;
}

struct GuiState {
  std::unique_ptr<GtkFilesystemHost> host;
  GtkLabel* paths_label = nullptr;
  GtkTextBuffer* log_buffer = nullptr;
  uint64_t next_request_id = 1u;
  uint64_t active_request_id = 0u;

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

  void refresh_paths() {
    if (paths_label == nullptr || host == nullptr) return;
    const std::string text = sc::format_standard_paths(*host);
    gtk_label_set_text(paths_label, text.c_str());
  }
};

void on_refresh(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    st->refresh_paths();
    st->append_log("standardPath -> refreshed all 6 kinds");
  } catch (const std::exception& err) {
    st->safe_append_log("standardPath -> ", err.what());
  } catch (...) {
    st->safe_append_log("standardPath -> unknown error");
  }
}

void on_sandbox(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    const std::string temp_dir =
        st->host->standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Temp);
    std::string detail;
    const bool ok =
        sc::run_sandbox_file_roundtrip(std::filesystem::path(temp_dir), "gtk_gui", &detail);
    st->append_log(std::string("sandbox -> ") + (ok ? "OK: " : "FAIL: ") + detail);
  } catch (const std::exception& err) {
    st->safe_append_log("sandbox -> ", err.what());
  } catch (...) {
    st->safe_append_log("sandbox -> unknown error");
  }
}

void on_pick(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    const std::string initial_dir =
        st->host->standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Documents);
    const uint64_t req = st->next_request_id++;
    st->active_request_id = req;
    st->host->pickFiles(sc::kSurface, req, sc::make_pick_options(initial_dir, true, false),
                        [st, req](int32_t status, std::vector<std::string> files) {
                          try {
                            if (st->active_request_id == req) {
                              st->active_request_id = 0u;
                            }
                            std::string msg = "pickFiles(req=" + std::to_string(req) +
                                              ") -> status=" + std::to_string(status) +
                                              ", count=" + std::to_string(files.size());
                            for (const auto& f : files) msg += "\n  " + f;
                            st->append_log(msg);
                          } catch (...) {
                          }
                        });
  } catch (const std::exception& err) {
    st->safe_append_log("pickFiles -> ", err.what());
  } catch (...) {
    st->safe_append_log("pickFiles -> unknown error");
  }
}

void on_save(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    const std::string initial_dir =
        st->host->standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Documents);
    const uint64_t req = st->next_request_id++;
    st->active_request_id = req;
    st->host->saveFile(sc::kSurface, req, sc::make_save_options(initial_dir),
                       [st, req](int32_t status, std::optional<std::string> path) {
                         try {
                           if (st->active_request_id == req) {
                             st->active_request_id = 0u;
                           }
                           const std::string msg =
                               "saveFile(req=" + std::to_string(req) +
                               ") -> status=" + std::to_string(status) +
                               ", path=" + (path.has_value() ? *path : std::string("(none)"));
                           st->append_log(msg);
                         } catch (...) {
                         }
                       });
  } catch (const std::exception& err) {
    st->safe_append_log("saveFile -> ", err.what());
  } catch (...) {
    st->safe_append_log("saveFile -> unknown error");
  }
}

void on_cancel(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    if (st->active_request_id != 0u) {
      st->host->cancel(sc::kSurface, st->active_request_id);
      st->append_log("cancel -> req=" + std::to_string(st->active_request_id));
      st->active_request_id = 0u;
    } else {
      st->append_log("cancel -> no active request");
    }
  } catch (const std::exception& err) {
    st->safe_append_log("cancel -> ", err.what());
  } catch (...) {
    st->safe_append_log("cancel -> unknown error");
  }
}

void on_probes(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->host == nullptr) return;
  try {
    std::string detail;
    if (!sc::verify_extension_sanitization_probes(&detail)) {
      st->append_log("probes -> FAIL: " + detail);
      return;
    }
    if (!sc::verify_wire_and_enum_probes(*st->host, &detail)) {
      st->append_log("probes -> FAIL: " + detail);
      return;
    }
    st->append_log("probes -> PASS: extension sanitization + NV_MOD_INVALID_ARG/CODEC/UNSUPPORTED");
  } catch (const std::exception& err) {
    st->safe_append_log("probes -> ", err.what());
  } catch (...) {
    st->safe_append_log("probes -> unknown error");
  }
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    st->paths_label = nullptr;
    st->log_buffer = nullptr;
    st->active_request_id = 0u;
    st->host.reset();
  } catch (...) {
  }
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

    window = gtk_application_window_new(app);
    gtk_window_set_title(GTK_WINDOW(window), "NV Filesystem GTK4 Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 780, 520);
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);

    st->host = std::make_unique<GtkFilesystemHost>(GTK_WINDOW(window));

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new(
            "GtkFilesystemHost: GLib XDG standard paths + async GtkFileDialog + validation probes"));

    GtkWidget* paths = gtk_label_new("");
    gtk_label_set_xalign(GTK_LABEL(paths), 0.0f);
    gtk_label_set_selectable(GTK_LABEL(paths), TRUE);
    st->paths_label = GTK_LABEL(paths);
    gtk_box_append(GTK_BOX(root), paths);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget* refresh_btn = gtk_button_new_with_label("Refresh Paths");
    GtkWidget* sandbox_btn = gtk_button_new_with_label("Temp File Round-Trip");
    GtkWidget* pick_btn = gtk_button_new_with_label("Open File Picker");
    GtkWidget* save_btn = gtk_button_new_with_label("Save File Dialog");
    GtkWidget* cancel_btn = gtk_button_new_with_label("Cancel Active Dialog");
    GtkWidget* probes_btn = gtk_button_new_with_label("Run Validation Probes");
    g_signal_connect(refresh_btn, "clicked", G_CALLBACK(on_refresh), st);
    g_signal_connect(sandbox_btn, "clicked", G_CALLBACK(on_sandbox), st);
    g_signal_connect(pick_btn, "clicked", G_CALLBACK(on_pick), st);
    g_signal_connect(save_btn, "clicked", G_CALLBACK(on_save), st);
    g_signal_connect(cancel_btn, "clicked", G_CALLBACK(on_cancel), st);
    g_signal_connect(probes_btn, "clicked", G_CALLBACK(on_probes), st);
    gtk_box_append(GTK_BOX(row), refresh_btn);
    gtk_box_append(GTK_BOX(row), sandbox_btn);
    gtk_box_append(GTK_BOX(row), pick_btn);
    gtk_box_append(GTK_BOX(row), save_btn);
    gtk_box_append(GTK_BOX(row), cancel_btn);
    gtk_box_append(GTK_BOX(row), probes_btn);
    gtk_box_append(GTK_BOX(root), row);

    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    gtk_widget_set_vexpand(text_view, TRUE);
    st->log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    gtk_box_append(GTK_BOX(root), text_view);

    gtk_window_set_child(GTK_WINDOW(window), root);
    try {
      st->refresh_paths();
    } catch (const std::exception& err) {
      std::cerr << "initial refresh_paths error: " << err.what() << "\n";
      st->safe_append_log("initial refresh_paths -> ", err.what());
    } catch (...) {
      std::cerr << "initial refresh_paths unknown error\n";
      st->safe_append_log("initial refresh_paths -> unknown error");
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
      gtk_application_new("io.github.nativeview.filesystem.gtk", G_APPLICATION_DEFAULT_FLAGS);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  state.host.reset();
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
