// Standalone GTK4 showcase for `nativeview-clipboard` (`GtkClipboardHost`).
#include <cstring>
#include <iostream>
#include <memory>
#include <string>

#include <gtk/gtk.h>

#include <nv/clipboard/gtk/host.hpp>
#include "../presets.hpp"

namespace {

using nv::clipboard_gtk::GtkClipboardHost;
namespace sc = nv::clipboard::showcase;

int run_self_test() {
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

struct GuiState {
  std::unique_ptr<GtkClipboardHost> host;
  GtkEntry* entry = nullptr;
  GtkTextBuffer* log_buffer = nullptr;

  void append_log(const std::string& line) {
    if (log_buffer == nullptr) return;
    GtkTextIter end{};
    gtk_text_buffer_get_end_iter(log_buffer, &end);
    const std::string text = line + "\n";
    gtk_text_buffer_insert(log_buffer, &end, text.c_str(), static_cast<int>(text.size()));
  }
};

void on_write_text(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  const char* raw = gtk_editable_get_text(GTK_EDITABLE(st->entry));
  try {
    st->host->writeText(sc::kSurface, raw ? raw : "");
    st->append_log("writeText -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("writeText -> status=" + std::to_string(err.code()));
  }
}

void on_read_text(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    const auto text = st->host->readText(sc::kSurface);
    st->append_log("readText -> " + (text.has_value() ? *text : "(empty)"));
  } catch (const nv::host::DirectError& err) {
    st->append_log("readText -> status=" + std::to_string(err.code()));
  }
}

void on_write_rich(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    st->host->writeRich(sc::kSurface, sc::make_sample_rich_payload());
    st->append_log("writeRich -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("writeRich -> status=" + std::to_string(err.code()));
  }
}

void on_write_png(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    st->host->writeImagePng(sc::kSurface, sc::make_valid_1x1_png());
    st->append_log("writeImagePng -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("writeImagePng -> status=" + std::to_string(err.code()));
  }
}

void on_write_files(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    st->host->writeFiles(sc::kSurface, sc::make_sample_files());
    st->append_log("writeFiles -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("writeFiles -> status=" + std::to_string(err.code()));
  }
}

void on_probe_png(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    st->host->writeImagePng(sc::kSurface, sc::make_invalid_png());
    st->append_log("probe -> UNEXPECTED OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("probe -> rejected status=" + std::to_string(err.code()));
  }
}

void on_clear(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  try {
    st->host->clear(sc::kSurface);
    st->append_log("clear -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("clear -> status=" + std::to_string(err.code()));
  }
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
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

  GtkWidget* text_view = gtk_text_view_new();
  gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
  gtk_widget_set_vexpand(text_view, TRUE);
  st->log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
  gtk_box_append(GTK_BOX(root), text_view);

  gtk_window_set_child(GTK_WINDOW(window), root);
  gtk_window_present(GTK_WINDOW(window));
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app =
      gtk_application_new("io.github.nativeview.clipboard.gtk", G_APPLICATION_DEFAULT_FLAGS);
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
