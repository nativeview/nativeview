// Standalone GTK4 showcase for `nativeview-clipboard` (`GtkClipboardHost`).
#include <atomic>
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <unordered_set>
#include <vector>

#include <gtk/gtk.h>

#include <nv/clipboard/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::clipboard_gtk::GtkClipboardHost;
namespace sc = nv::clipboard::showcase;

int run_self_test_impl() {
  // Exercise single-source validation, async cancellation tombstones, and honest headless
  // display checks without touching any desktop pasteboard (`display == nullptr`).
  GtkClipboardHost host(nullptr);

  if (!sc::expect_status([&] { host.writeText(sc::kSurface, sc::make_nul_text()); },
                         NV_MOD_INVALID_ARG, "nul_text")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeImagePng(sc::kSurface, sc::make_invalid_png()); },
                         NV_MOD_INVALID_ARG, "bad_png")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeFiles(sc::kSurface, {}); },
                         NV_MOD_INVALID_ARG, "empty_files")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeFiles(sc::kSurface, sc::make_over_cap_files()); },
                         NV_MOD_INVALID_ARG, "over_cap_files")) {
    return 1;
  }
  if (!sc::expect_status(
          [&] { host.writeRich(sc::kSurface, nv::hybrid::RichClipboardPayload{}); },
          NV_MOD_INVALID_ARG, "empty_rich")) {
    return 1;
  }

  // When no GdkDisplay is initialized, display-backed operations fail honestly with NV_MOD_UNSUPPORTED.
  if (!sc::expect_status([&] { host.writeText(sc::kSurface, "headless check"); },
                         NV_MOD_UNSUPPORTED, "headless_write_text")) {
    return 1;
  }
  if (!sc::expect_status([&] { (void)host.readText(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_read_text")) {
    return 1;
  }
  if (!sc::expect_status([&] { (void)host.hasText(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_has_text")) {
    return 1;
  }
  if (!sc::expect_status(
          [&] { (void)host.hasFormat(sc::kSurface, nv::hybrid::ClipboardFormat::ImagePng); },
          NV_MOD_UNSUPPORTED, "headless_has_format_png")) {
    return 1;
  }
  if (!sc::expect_status([&] { (void)host.readRich(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_read_rich")) {
    return 1;
  }
  if (!sc::expect_status([&] { (void)host.readImagePng(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_read_png")) {
    return 1;
  }
  if (!sc::expect_status([&] { (void)host.readFiles(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_read_files")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.clear(sc::kSurface); },
                         NV_MOD_UNSUPPORTED, "headless_clear")) {
    return 1;
  }

  // Async validation and pre-cancel tombstone paths work without a display.
  int32_t async_nul_status = 0;
  host.writeTextAsync(sc::kSurface, 101u, sc::make_nul_text(),
                      [&](int32_t status) { async_nul_status = status; });
  if (async_nul_status != NV_MOD_INVALID_ARG) {
    std::cerr << "FAIL: writeTextAsync(NUL) returned status=" << async_nul_status << "\n";
    return 1;
  }

  int32_t cancelled_status = 0;
  host.cancel(sc::kSurface, 202u);
  host.writeTextAsync(sc::kSurface, 202u, "cancelled before start",
                      [&](int32_t status) { cancelled_status = status; });
  if (cancelled_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: pre-cancelled writeTextAsync returned status=" << cancelled_status << "\n";
    return 1;
  }

  std::cout << "PASS: clipboard_gtk_self_test\n";
  return 0;
}

int run_self_test() noexcept {
  try {
    return run_self_test_impl();
  } catch (const nv::host::DirectError& err) {
    std::cerr << "FAIL: unexpected DirectError status=" << err.code() << " (" << err.what()
              << ")\n";
    return 1;
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unexpected exception: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unexpected unknown exception\n";
    return 1;
  }
}

struct GuiState {
  std::unique_ptr<GtkClipboardHost> host;
  std::shared_ptr<std::atomic<bool>> alive;
  std::unordered_set<uint64_t> pending_requests;
  uint64_t next_request_id = 1u;
  GtkEntry* entry = nullptr;
  GtkTextBuffer* log_buffer = nullptr;
  bool active = false;

  void append_log(const std::string& line) noexcept {
    if (!active || log_buffer == nullptr) return;
    try {
      GtkTextIter end{};
      gtk_text_buffer_get_end_iter(log_buffer, &end);
      const std::string text = line + "\n";
      gtk_text_buffer_insert(log_buffer, &end, text.c_str(), static_cast<int>(text.size()));
    } catch (...) {
      std::cerr << line << "\n";
    }
  }

  void teardown() noexcept {
    try {
      active = false;
      if (alive != nullptr) {
        alive->store(false, std::memory_order_release);
      }
      if (host != nullptr) {
        const std::vector<uint64_t> to_cancel(pending_requests.begin(), pending_requests.end());
        pending_requests.clear();
        for (const uint64_t req_id : to_cancel) {
          try {
            host->cancel(sc::kSurface, req_id);
          } catch (...) {
          }
        }
      } else {
        pending_requests.clear();
      }
      entry = nullptr;
      log_buffer = nullptr;
      host.reset();
    } catch (...) {
      active = false;
      entry = nullptr;
      log_buffer = nullptr;
      pending_requests.clear();
      host.reset();
    }
  }
};

template <typename Fn>
void run_gtk_action(GuiState* st, const char* label, Fn&& fn) noexcept {
  if (st == nullptr || !st->active || st->host == nullptr) return;
  try {
    const std::string detail = fn(*st);
    st->append_log(std::string(label) + " -> " + detail);
  } catch (const nv::host::DirectError& err) {
    try {
      st->append_log(std::string(label) + " -> status=" + std::to_string(err.code()));
    } catch (...) {
      std::cerr << label << " -> status=" << err.code() << "\n";
    }
  } catch (const std::exception& err) {
    try {
      st->append_log(std::string(label) + " -> error: " + err.what());
    } catch (...) {
      std::cerr << label << " -> error: " << err.what() << "\n";
    }
  } catch (...) {
    try {
      st->append_log(std::string(label) + " -> unknown error");
    } catch (...) {
      std::cerr << label << " -> unknown error\n";
    }
  }
}

void on_write_text(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "writeText", [](GuiState& state) -> std::string {
    if (state.entry == nullptr) {
      return "unavailable";
    }
    const char* raw = gtk_editable_get_text(GTK_EDITABLE(state.entry));
    state.host->writeText(sc::kSurface, raw ? raw : "");
    return "OK";
  });
}

void on_read_text(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || !st->active || st->host == nullptr || st->alive == nullptr) return;
  try {
    const uint64_t req_id = st->next_request_id++;
    const auto alive = st->alive;
    st->pending_requests.insert(req_id);
    try {
      st->host->readTextAsync(
          sc::kSurface, req_id,
          [st, alive, req_id](int32_t status, std::optional<std::string> text) noexcept {
            if (!alive->load(std::memory_order_acquire)) return;
            try {
              st->pending_requests.erase(req_id);
              if (!st->active) return;
              if (status == NV_MOD_OK) {
                st->append_log("readText -> " + (text.has_value() ? *text : "(empty)"));
              } else {
                st->append_log("readText -> status=" + std::to_string(status));
              }
            } catch (const std::exception& err) {
              std::cerr << "readText callback error: " << err.what() << "\n";
            } catch (...) {
              std::cerr << "readText callback unknown error\n";
            }
          });
    } catch (...) {
      st->pending_requests.erase(req_id);
      throw;
    }
  } catch (const nv::host::DirectError& err) {
    try {
      st->append_log("readText -> status=" + std::to_string(err.code()));
    } catch (...) {
      std::cerr << "readText -> status=" << err.code() << "\n";
    }
  } catch (const std::exception& err) {
    try {
      st->append_log(std::string("readText -> error: ") + err.what());
    } catch (...) {
      std::cerr << "readText -> error: " << err.what() << "\n";
    }
  } catch (...) {
    try {
      st->append_log("readText -> unknown error");
    } catch (...) {
      std::cerr << "readText -> unknown error\n";
    }
  }
}

void on_write_rich(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "writeRich", [](GuiState& state) -> std::string {
    state.host->writeRich(sc::kSurface, sc::make_sample_rich_payload());
    return "OK";
  });
}

void on_write_png(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "writeImagePng", [](GuiState& state) -> std::string {
    state.host->writeImagePng(sc::kSurface, sc::make_valid_1x1_png());
    return "OK";
  });
}

void on_write_files(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "writeFiles", [](GuiState& state) -> std::string {
    state.host->writeFiles(sc::kSurface, sc::make_sample_files());
    return "OK";
  });
}

void on_probe_png(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "probe", [](GuiState& state) -> std::string {
    try {
      state.host->writeImagePng(sc::kSurface, sc::make_invalid_png());
      return "UNEXPECTED OK";
    } catch (const nv::host::DirectError& err) {
      return "rejected status=" + std::to_string(err.code());
    }
  });
}

void on_clear(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  run_gtk_action(st, "clear", [](GuiState& state) -> std::string {
    state.host->clear(sc::kSurface);
    return "OK";
  });
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  st->teardown();
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (app == nullptr || st == nullptr) return;
  try {
    if (GtkWindow* existing = gtk_application_get_active_window(app)) {
      gtk_window_present(existing);
      return;
    }

    st->teardown();
    st->alive = std::make_shared<std::atomic<bool>>(true);
    st->host = std::make_unique<GtkClipboardHost>(gdk_display_get_default());

    GtkWidget* window = gtk_application_window_new(app);
    gtk_window_set_title(GTK_WINDOW(window), "NV Clipboard GTK4 Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 720, 480);

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new("GtkClipboardHost: GdkClipboard plain/rich/PNG/files + NvClipboardPolicy"));

    GtkWidget* entry = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(entry), "Hello from NativeView GTK4!");
    st->entry = GTK_ENTRY(entry);
    gtk_box_append(GTK_BOX(root), entry);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget* write_btn = gtk_button_new_with_label("Write Text");
    GtkWidget* read_btn = gtk_button_new_with_label("Read Text");
    GtkWidget* rich_btn = gtk_button_new_with_label("Write Rich");
    GtkWidget* png_btn = gtk_button_new_with_label("Write PNG");
    GtkWidget* files_btn = gtk_button_new_with_label("Write Files");
    GtkWidget* probe_btn = gtk_button_new_with_label("Probe Bad PNG");
    GtkWidget* clear_btn = gtk_button_new_with_label("Clear");
    g_signal_connect(write_btn, "clicked", G_CALLBACK(on_write_text), st);
    g_signal_connect(read_btn, "clicked", G_CALLBACK(on_read_text), st);
    g_signal_connect(rich_btn, "clicked", G_CALLBACK(on_write_rich), st);
    g_signal_connect(png_btn, "clicked", G_CALLBACK(on_write_png), st);
    g_signal_connect(files_btn, "clicked", G_CALLBACK(on_write_files), st);
    g_signal_connect(probe_btn, "clicked", G_CALLBACK(on_probe_png), st);
    g_signal_connect(clear_btn, "clicked", G_CALLBACK(on_clear), st);
    gtk_box_append(GTK_BOX(row), write_btn);
    gtk_box_append(GTK_BOX(row), read_btn);
    gtk_box_append(GTK_BOX(row), rich_btn);
    gtk_box_append(GTK_BOX(row), png_btn);
    gtk_box_append(GTK_BOX(row), files_btn);
    gtk_box_append(GTK_BOX(row), probe_btn);
    gtk_box_append(GTK_BOX(row), clear_btn);
    gtk_box_append(GTK_BOX(root), row);

    GtkWidget* scrolled = gtk_scrolled_window_new();
    gtk_widget_set_vexpand(scrolled, TRUE);
    gtk_widget_set_hexpand(scrolled, TRUE);
    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    st->log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scrolled), text_view);
    gtk_box_append(GTK_BOX(root), scrolled);

    st->active = true;
    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);

    gtk_window_set_child(GTK_WINDOW(window), root);
    gtk_window_present(GTK_WINDOW(window));
  } catch (const nv::host::DirectError& err) {
    st->teardown();
    std::cerr << "on_activate DirectError status=" << err.code() << " (" << err.what() << ")\n";
  } catch (const std::exception& err) {
    st->teardown();
    std::cerr << "on_activate error: " << err.what() << "\n";
  } catch (...) {
    st->teardown();
    std::cerr << "on_activate unknown error\n";
  }
}

void on_app_shutdown(GApplication*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  st->teardown();
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.clipboard.gtk", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  g_signal_connect(app, "shutdown", G_CALLBACK(on_app_shutdown), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
  state.teardown();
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
