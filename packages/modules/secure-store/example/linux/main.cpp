// Standalone GTK4 + GIO (`org.freedesktop.secrets`) showcase for `nativeview-secure-store`
// (`LinuxSecureStoreHost`).
#include <cstdint>
#include <cstring>
#include <exception>
#include <iomanip>
#include <iostream>
#include <memory>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>

#include <gtk/gtk.h>

#include <nv/secure_store/linux/host.hpp>

namespace {

using nv::secure_store_linux::LinuxSecureStoreHost;

inline constexpr NvSurfaceToken kSurface{1u, 1u};

void secure_zero(std::vector<uint8_t>& buf) noexcept {
  volatile uint8_t* p = buf.data();
  for (size_t i = 0u; i < buf.size(); ++i) {
    p[i] = 0u;
  }
  buf.clear();
}

std::string make_nul_key(const char* prefix, const char* suffix) {
  std::string out(prefix);
  out.push_back('\0');
  out.append(suffix);
  return out;
}

std::vector<uint8_t> make_binary_secret() {
  return {0x4Eu, 0x56u, 0x00u, 0xDEu, 0xADu, 0xBEu, 0xEFu, 0x00u, 0x7Fu};
}

std::string format_hex(std::span<const uint8_t> bytes) {
  std::ostringstream os;
  os << std::hex << std::setfill('0');
  for (size_t i = 0u; i < bytes.size(); ++i) {
    if (i > 0u) os << ' ';
    os << std::setw(2) << static_cast<unsigned>(bytes[i]);
  }
  return os.str();
}

template <typename Fn>
bool expect_status(Fn&& fn, int32_t expected, const char* label) {
  try {
    fn();
    std::cerr << "FAIL: probe '" << label << "' unexpectedly succeeded\n";
    return false;
  } catch (const nv::host::DirectError& err) {
    if (err.code() != expected) {
      std::cerr << "FAIL: probe '" << label << "' returned status=" << err.code()
                << " (expected " << expected << ")\n";
      return false;
    }
    return true;
  }
}

int run_self_test() {
  LinuxSecureStoreHost host;
  const std::string nul_service = make_nul_key("svc", "tail");
  const std::string nul_account = make_nul_key("acct", "tail");
  const std::vector<uint8_t> payload = make_binary_secret();

  // 1. Key validation probes must reject with NV_MOD_INVALID_ARG across get, set, and delete_.
  const std::pair<std::string_view, std::string_view> bad_keys[] = {
      {"", "account"},
      {"service", ""},
      {nul_service, "account"},
      {"service", nul_account},
  };
  for (const auto& [svc, acct] : bad_keys) {
    if (!expect_status([&] { (void)host.get(kSurface, svc, acct); },
                       NV_MOD_INVALID_ARG, "get_invalid_key")) {
      return 1;
    }
    if (!expect_status([&] { host.set(kSurface, svc, acct, payload); },
                       NV_MOD_INVALID_ARG, "set_invalid_key")) {
      return 1;
    }
    if (!expect_status([&] { (void)host.delete_(kSurface, svc, acct); },
                       NV_MOD_INVALID_ARG, "delete_invalid_key")) {
      return 1;
    }
  }

  // 2. Without a session D-Bus Secret Service daemon, valid operations must fail honestly
  //    with NV_MOD_UNSUPPORTED (zero plaintext fallback).
  if (!expect_status([&] { host.set(kSurface, "nv.showcase.demo", "token", payload); },
                     NV_MOD_UNSUPPORTED, "headless_set_binary")) {
    return 1;
  }
  if (!expect_status([&] { (void)host.get(kSurface, "nv.showcase.demo", "token"); },
                     NV_MOD_UNSUPPORTED, "headless_get")) {
    return 1;
  }
  if (!expect_status([&] { (void)host.delete_(kSurface, "nv.showcase.demo", "token"); },
                     NV_MOD_UNSUPPORTED, "headless_delete")) {
    return 1;
  }

  // 3. Verify zeroing helper clears secret bytes cleanly.
  std::vector<uint8_t> ephemeral = payload;
  secure_zero(ephemeral);
  if (!ephemeral.empty()) {
    std::cerr << "FAIL: secure_zero did not clear buffer\n";
    return 1;
  }

  std::cout << "PASS: secure_store_linux_self_test\n";
  return 0;
}

struct GuiState {
  LinuxSecureStoreHost host;
  GtkEntry* service_entry = nullptr;
  GtkEntry* account_entry = nullptr;
  GtkPasswordEntry* secret_entry = nullptr;
  GtkTextBuffer* log_buffer = nullptr;

  void append_log(const std::string& line) {
    if (log_buffer == nullptr) return;
    GtkTextIter end{};
    gtk_text_buffer_get_end_iter(log_buffer, &end);
    const std::string text = line + "\n";
    gtk_text_buffer_insert(log_buffer, &end, text.c_str(), static_cast<int>(text.size()));
  }

  std::string current_service() const {
    if (service_entry == nullptr) return {};
    const char* raw = gtk_editable_get_text(GTK_EDITABLE(service_entry));
    return raw != nullptr ? std::string(raw) : std::string();
  }

  std::string current_account() const {
    if (account_entry == nullptr) return {};
    const char* raw = gtk_editable_get_text(GTK_EDITABLE(account_entry));
    return raw != nullptr ? std::string(raw) : std::string();
  }
};

void on_set_utf8(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr || st->secret_entry == nullptr) return;
  try {
    const char* raw = gtk_editable_get_text(GTK_EDITABLE(st->secret_entry));
    const std::string_view sv(raw != nullptr ? raw : "");
    std::vector<uint8_t> bytes(sv.begin(), sv.end());
    st->host.set(kSurface, st->current_service(), st->current_account(), bytes);
    secure_zero(bytes);
    st->append_log("set(UTF-8) -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("set(UTF-8) -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("set(UTF-8) -> error: ") + err.what());
  }
}

void on_set_binary(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    std::vector<uint8_t> bytes = make_binary_secret();
    st->host.set(kSurface, st->current_service(), st->current_account(), bytes);
    secure_zero(bytes);
    st->append_log("set(binary 9 B with NUL) -> OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("set(binary) -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("set(binary) -> error: ") + err.what());
  }
}

void on_get_secret(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    auto bytes = st->host.get(kSurface, st->current_service(), st->current_account());
    if (!bytes.has_value()) {
      st->append_log("get -> (none)");
    } else {
      const std::string summary =
          "get -> " + std::to_string(bytes->size()) + " B [" + format_hex(*bytes) + "]";
      secure_zero(*bytes);
      st->append_log(summary);
    }
  } catch (const nv::host::DirectError& err) {
    st->append_log("get -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("get -> error: ") + err.what());
  }
}

void on_delete_secret(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    const bool deleted = st->host.delete_(kSurface, st->current_service(), st->current_account());
    st->append_log(std::string("delete -> ") + (deleted ? "deleted" : "not found"));
  } catch (const nv::host::DirectError& err) {
    st->append_log("delete -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("delete -> error: ") + err.what());
  }
}

void on_probe_invalid(GtkButton*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    (void)st->host.get(kSurface, "", "account");
    st->append_log("probe(empty service) -> UNEXPECTED OK");
  } catch (const nv::host::DirectError& err) {
    st->append_log("probe(empty service) -> status=" + std::to_string(err.code()));
  } catch (const std::exception& err) {
    st->append_log(std::string("probe -> error: ") + err.what());
  }
}

void on_window_destroy(GtkWidget*, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  if (st->secret_entry != nullptr) {
    gtk_editable_set_text(GTK_EDITABLE(st->secret_entry), "");
  }
  st->service_entry = nullptr;
  st->account_entry = nullptr;
  st->secret_entry = nullptr;
  st->log_buffer = nullptr;
}

void on_activate(GtkApplication* app, gpointer user_data) {
  auto* st = static_cast<GuiState*>(user_data);
  if (st == nullptr) return;
  try {
    GtkWidget* window = gtk_application_window_new(app);
    gtk_window_set_title(GTK_WINDOW(window), "NV Secure Store Linux (GTK4 + GIO) Showcase");
    gtk_window_set_default_size(GTK_WINDOW(window), 760, 480);

    GtkWidget* root = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_box_append(
        GTK_BOX(root),
        gtk_label_new(
            "LinuxSecureStoreHost: org.freedesktop.secrets over GIO GDBus (zero plaintext fallback)"));

    GtkWidget* service = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(service), "io.github.nativeview.showcase");
    gtk_entry_set_placeholder_text(GTK_ENTRY(service), "Service");
    st->service_entry = GTK_ENTRY(service);
    gtk_box_append(GTK_BOX(root), service);

    GtkWidget* account = gtk_entry_new();
    gtk_editable_set_text(GTK_EDITABLE(account), "api-token");
    gtk_entry_set_placeholder_text(GTK_ENTRY(account), "Account");
    st->account_entry = GTK_ENTRY(account);
    gtk_box_append(GTK_BOX(root), account);

    GtkWidget* secret = gtk_password_entry_new();
    gtk_password_entry_set_show_peek_icon(GTK_PASSWORD_ENTRY(secret), TRUE);
    gtk_editable_set_text(GTK_EDITABLE(secret), "nv_demo_secret_token");
    st->secret_entry = GTK_PASSWORD_ENTRY(secret);
    gtk_box_append(GTK_BOX(root), secret);

    GtkWidget* row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget* set_btn = gtk_button_new_with_label("Set UTF-8");
    GtkWidget* bin_btn = gtk_button_new_with_label("Set Binary");
    GtkWidget* get_btn = gtk_button_new_with_label("Get");
    GtkWidget* del_btn = gtk_button_new_with_label("Delete");
    GtkWidget* probe_btn = gtk_button_new_with_label("Probe Invalid");
    g_signal_connect(set_btn, "clicked", G_CALLBACK(on_set_utf8), st);
    g_signal_connect(bin_btn, "clicked", G_CALLBACK(on_set_binary), st);
    g_signal_connect(get_btn, "clicked", G_CALLBACK(on_get_secret), st);
    g_signal_connect(del_btn, "clicked", G_CALLBACK(on_delete_secret), st);
    g_signal_connect(probe_btn, "clicked", G_CALLBACK(on_probe_invalid), st);
    gtk_box_append(GTK_BOX(row), set_btn);
    gtk_box_append(GTK_BOX(row), bin_btn);
    gtk_box_append(GTK_BOX(row), get_btn);
    gtk_box_append(GTK_BOX(row), del_btn);
    gtk_box_append(GTK_BOX(row), probe_btn);
    gtk_box_append(GTK_BOX(root), row);

    GtkWidget* text_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(text_view), FALSE);
    gtk_widget_set_vexpand(text_view, TRUE);
    st->log_buffer = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
    gtk_box_append(GTK_BOX(root), text_view);

    g_signal_connect(window, "destroy", G_CALLBACK(on_window_destroy), st);
    gtk_window_set_child(GTK_WINDOW(window), root);
    gtk_window_present(GTK_WINDOW(window));
  } catch (const std::exception& err) {
    std::cerr << "on_activate error: " << err.what() << "\n";
  }
}

int run_gui(int argc, char** argv) {
  GuiState state{};
  GtkApplication* app = gtk_application_new(
      "io.github.nativeview.securestore.linux", G_APPLICATION_NON_UNIQUE);
  g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
  const int rc = g_application_run(G_APPLICATION(app), argc, argv);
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
