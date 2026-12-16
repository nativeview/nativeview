// Portable C++20 unit + live C ABI integration tests for `packages/framework/companion/windows`
// and `packages/framework/companion/gtk` linked against `libnv_companion_runtime`.
#include <nv/companion/api.h>
#include <nv/companion/gtk/bridge.hpp>
#include <nv/companion/session.hpp>
#include <nv/companion/windows/bridge.hpp>

#include <nv/host/runtime_session.hpp>

#include <array>
#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace {

int g_failures = 0;

#define EXPECT_TRUE(cond)                                                              \
  do {                                                                                 \
    if (!(cond)) {                                                                     \
      std::cerr << __FILE__ << ":" << __LINE__ << ": EXPECT_TRUE failed: " #cond "\n"; \
      ++g_failures;                                                                    \
    }                                                                                  \
  } while (false)

#define EXPECT_EQ(a, b)                                                                      \
  do {                                                                                       \
    const auto _a = (a);                                                                     \
    const auto _b = (b);                                                                     \
    if (!(_a == _b)) {                                                                       \
      std::cerr << __FILE__ << ":" << __LINE__ << ": EXPECT_EQ failed: " #a " != " #b "\n";  \
      ++g_failures;                                                                          \
    }                                                                                        \
  } while (false)

std::vector<uint8_t> to_bytes(std::string_view s, bool with_nul = false) {
  std::vector<uint8_t> out(s.size() + (with_nul ? 1u : 0u), 0u);
  if (!s.empty()) std::memcpy(out.data(), s.data(), s.size());
  return out;
}

void test_uri_classification() {
  using nv::companion::UriKind;
  using nv::companion::classify_uri;
  using nv::companion::is_routable_uri;

  EXPECT_EQ(classify_uri("nv://home"), UriKind::NvHome);
  EXPECT_EQ(classify_uri("  NV://HOME?foo=1  "), UriKind::NvHome);
  EXPECT_EQ(classify_uri("nv://open?url=https%3A%2F%2Fnativeview.org"), UriKind::NvOpen);
  EXPECT_EQ(classify_uri("nv://pair?host=127.0.0.1&wss=8443&token=abc"), UriKind::NvPair);
  EXPECT_EQ(classify_uri("https://nativeview.org/docs/modules/camera"), UriKind::Https);
  EXPECT_EQ(classify_uri("http://127.0.0.1:8080/app"), UriKind::Http);
  EXPECT_EQ(classify_uri("nv://unknown"), UriKind::Unknown);
  EXPECT_EQ(classify_uri("file:///etc/passwd"), UriKind::Unknown);
  EXPECT_EQ(classify_uri("javascript:alert(1)"), UriKind::Unknown);
  EXPECT_EQ(classify_uri(""), UriKind::Unknown);

  std::string oversized = "https://example.com/" + std::string(nv::companion::kMaxUriBytes, 'a');
  EXPECT_EQ(classify_uri(oversized), UriKind::Unknown);

  EXPECT_TRUE(is_routable_uri("nv://home", false));
  EXPECT_TRUE(is_routable_uri("nv://open?url=https%3A%2F%2Fnativeview.org", false));
  EXPECT_TRUE(is_routable_uri("nv://pair?host=127.0.0.1&wss=8443&token=abc", false));
  EXPECT_TRUE(is_routable_uri("https://nativeview.org/docs", false));
  EXPECT_TRUE(!is_routable_uri("http://127.0.0.1:8080/", false));
  EXPECT_TRUE(is_routable_uri("http://127.0.0.1:8080/", true));
  EXPECT_TRUE(!is_routable_uri("file:///tmp/evil.wasm", true));
}

void test_local_dev_override() {
  using nv::companion::resolve_allow_local_dev;
  for (const std::string_view value : {"1", " TrUe\t", "\r\nYES "}) {
    EXPECT_TRUE(resolve_allow_local_dev(std::nullopt, [value](const char*) { return value; }));
  }
  for (const std::string_view value : {"", "0", "false", "yes please"}) {
    EXPECT_TRUE(!resolve_allow_local_dev(std::nullopt, [value](const char*) { return value; }));
  }
  const auto unexpected_read = [](const char*) -> std::string_view {
    EXPECT_TRUE(false);
    return {};
  };
  EXPECT_TRUE(resolve_allow_local_dev(true, unexpected_read));
  EXPECT_TRUE(!resolve_allow_local_dev(false, unexpected_read));
}

void test_windows_paths_and_routing() {
  namespace win = nv::companion::windows;

  EXPECT_EQ(
      win::resolve_data_root("D:\\NvAppData\\Local", ""),
      std::string("D:\\NvAppData\\Local\\NativeViewCompanion"));
  EXPECT_EQ(
      win::resolve_data_root("D:\\NvAppData\\Local\\", ""),
      std::string("D:\\NvAppData\\Local\\NativeViewCompanion"));
  EXPECT_EQ(
      win::resolve_data_root("", "D:\\NvProfile"),
      std::string("D:\\NvProfile\\AppData\\Local\\NativeViewCompanion"));
  EXPECT_EQ(
      win::resolve_cache_root("D:\\NvAppData\\Local\\NativeViewCompanion"),
      std::string("D:\\NvAppData\\Local\\NativeViewCompanion\\cache"));

  // `WM_COPYDATA` payload decoding contract (`'NVLK'` magic + NUL stripping + scheme filtering).
  const auto valid_nul = to_bytes("nv://open?url=https%3A%2F%2Fnativeview.org", true);
  const auto decoded = win::decode_copydata_uri(win::kCopyDataMagic, valid_nul, false);
  EXPECT_TRUE(decoded.has_value());
  EXPECT_EQ(*decoded, std::string("nv://open?url=https%3A%2F%2Fnativeview.org"));

  const auto valid_pair = to_bytes("  nv://pair?host=127.0.0.1&wss=9000&token=tok  ", false);
  const auto decoded_pair = win::decode_copydata_uri(win::kCopyDataMagic, valid_pair, false);
  EXPECT_TRUE(decoded_pair.has_value());
  EXPECT_EQ(*decoded_pair, std::string("nv://pair?host=127.0.0.1&wss=9000&token=tok"));

  EXPECT_TRUE(!win::decode_copydata_uri(0xDEADBEEFu, valid_nul, true).has_value());
  const auto evil_file = to_bytes("file:///C:/Windows/System32/cmd.exe", true);
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, evil_file, true).has_value());
  const auto embedded_ctrl = to_bytes("nv://home\x01evil", false);
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, embedded_ctrl, true).has_value());
  const auto embedded_tab = to_bytes("nv://open?url=https://a.com\tb", false);
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, embedded_tab, true).has_value());
  const auto embedded_crlf = to_bytes("nv://home\r\nX-Inject: 1", false);
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, embedded_crlf, true).has_value());
  const std::array<uint8_t, 12> bad_utf8 = {
      'n', 'v', ':', '/', '/', 'h', 'o', 'm', 'e', '/', 0xFFu, 0xFEu};
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, bad_utf8, true).has_value());
  const auto local_http = to_bytes("http://127.0.0.1:4123/", true);
  EXPECT_TRUE(!win::decode_copydata_uri(win::kCopyDataMagic, local_http, false).has_value());
  EXPECT_TRUE(win::decode_copydata_uri(win::kCopyDataMagic, local_http, true).has_value());

  // CLI argument & launch option extraction.
  const std::array<std::string_view, 4> cli = {
      "--width", "1024", "nv://home", "https://ignored.example/"};
  const auto cli_uri = win::extract_cli_uri(cli, false);
  EXPECT_TRUE(cli_uri.has_value());
  EXPECT_EQ(*cli_uri, std::string("nv://home"));

  const auto init_launch = win::select_initial_uri("nv://home", "nv://pair?host=x&token=y", false);
  EXPECT_TRUE(init_launch.has_value());
  EXPECT_EQ(*init_launch, std::string("nv://home"));
  const auto init_pair = win::select_initial_uri("", "nv://pair?host=x&token=y", false);
  EXPECT_TRUE(init_pair.has_value());
  EXPECT_EQ(*init_pair, std::string("nv://pair?host=x&token=y"));

  // `Ctrl+Shift+K` shortcut & menu command IDs.
  EXPECT_TRUE(win::is_dev_sheet_shortcut('K', true, true, false));
  EXPECT_TRUE(win::is_dev_sheet_shortcut('k', true, true, false));
  EXPECT_TRUE(!win::is_dev_sheet_shortcut('K', true, false, false));
  EXPECT_TRUE(!win::is_dev_sheet_shortcut('K', true, true, true));
  EXPECT_TRUE(!win::is_dev_sheet_shortcut('J', true, true, false));

  EXPECT_EQ(win::action_for_command(win::kCmdDevSheet).value(), nv::companion::CompanionAction::DevSheet);
  EXPECT_EQ(win::action_for_command(win::kCmdReload).value(), nv::companion::CompanionAction::Reload);
  EXPECT_EQ(win::action_for_command(win::kCmdReturnHome).value(), nv::companion::CompanionAction::ReturnHome);
  EXPECT_TRUE(!win::action_for_command(0x1234u).has_value());
}

void test_gtk_paths_and_actions() {
  namespace gtkc = nv::companion::gtk;

  EXPECT_EQ(
      gtkc::resolve_data_root("/var/tmp/nv-xdg/.local/share", ""),
      std::string("/var/tmp/nv-xdg/.local/share/nativeview-companion"));
  EXPECT_EQ(
      gtkc::resolve_data_root("/custom/xdg/", ""),
      std::string("/custom/xdg/nativeview-companion"));
  EXPECT_EQ(
      gtkc::resolve_data_root("", "/var/tmp/nv-xdg"),
      std::string("/var/tmp/nv-xdg/.local/share/nativeview-companion"));
  EXPECT_EQ(
      gtkc::resolve_cache_root("/custom/cache/", ""),
      std::string("/custom/cache/nativeview-companion"));
  EXPECT_EQ(
      gtkc::resolve_cache_root("", "/var/tmp/nv-xdg"),
      std::string("/var/tmp/nv-xdg/.cache/nativeview-companion"));

  EXPECT_EQ(
      gtkc::action_for_name(gtkc::kActionDevSheet).value(),
      nv::companion::CompanionAction::DevSheet);
  EXPECT_EQ(
      gtkc::action_for_name("app.companion-dev-sheet").value(),
      nv::companion::CompanionAction::DevSheet);
  EXPECT_EQ(
      gtkc::action_for_name(gtkc::kActionReload).value(),
      nv::companion::CompanionAction::Reload);
  EXPECT_EQ(
      gtkc::action_for_name("app.companion-home").value(),
      nv::companion::CompanionAction::ReturnHome);
  EXPECT_TRUE(!gtkc::action_for_name("app.unknown").has_value());
}

void test_windows_bridge_live_c_abi() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  EXPECT_TRUE(api != nullptr);
  if (api == nullptr) return;

  auto primary = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 800.0f, 600.0f, 1.0f));
  auto sheet = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(2u, 440.0f, 680.0f, 1.0f));
  EXPECT_TRUE(primary.has_value());
  EXPECT_TRUE(sheet.has_value());
  if (!primary || !sheet) return;

  nv::companion::windows::BridgeConfig cfg{};
  cfg.data_root_override = "";  // in-memory storage
  cfg.allow_local_dev = true;
  nv::companion::windows::Bridge bridge(cfg);

  std::string err;
  EXPECT_TRUE(!bridge.initialize(nullptr, &err));
  EXPECT_TRUE(bridge.initialize(primary->handle(), &err));
  EXPECT_TRUE(bridge.initialized());
  EXPECT_TRUE(!bridge.is_guest_active());

  // Enqueue `nv://home` via `WM_COPYDATA` wire format and drain via `poll()`.
  std::atomic<int> wake_count{0};
  bridge.set_wake_callback([&]() { wake_count.fetch_add(1, std::memory_order_relaxed); });
  const auto copydata_home = to_bytes("nv://home", true);
  EXPECT_TRUE(bridge.handle_copydata_payload(nv::companion::windows::kCopyDataMagic, copydata_home));
  EXPECT_EQ(wake_count.load(), 1);
  EXPECT_EQ(bridge.pending_uri_count(), 1u);
  const int32_t polled = bridge.poll(&err);
  EXPECT_EQ(polled, 1);
  EXPECT_EQ(bridge.pending_uri_count(), 0u);
  EXPECT_TRUE(!bridge.is_guest_active());

  // Reload on Launcher fails cleanly with populated `last_error`.
  err.clear();
  EXPECT_TRUE(!bridge.handle_command(nv::companion::windows::kCmdReload, &err));
  EXPECT_TRUE(!err.empty());

  // Return Home command succeeds on Launcher.
  EXPECT_TRUE(bridge.handle_command(nv::companion::windows::kCmdReturnHome, &err));

  // Dev Sheet toggle opens secondary surface via `nv_companion_attach_dev_sheet`, then closes.
  int opened = 0;
  int closed = 0;
  int focused = 0;
  bridge.set_dev_sheet_factory(
      [&]() -> NvRuntimeHandle {
        ++opened;
        return sheet->handle();
      },
      [&]() { ++closed; },
      [&]() { ++focused; });
  EXPECT_TRUE(bridge.handle_command(nv::companion::windows::kCmdDevSheet, &err));
  EXPECT_EQ(opened, 1);
  EXPECT_TRUE(bridge.is_dev_sheet_open());
  EXPECT_TRUE(bridge.open_dev_sheet(&err));
  EXPECT_EQ(focused, 1);
  EXPECT_TRUE(bridge.handle_command(nv::companion::windows::kCmdDevSheet, &err));
  EXPECT_EQ(closed, 1);
  EXPECT_TRUE(!bridge.is_dev_sheet_open());

  // Tick both live surfaces after attachment and verify CLI routing of `nv://home`.
  const std::array<std::string_view, 2> cli = {"--theme", "nv://home"};
  EXPECT_TRUE(bridge.route_cli_args(cli, &err));
  bool changed = false;
  EXPECT_EQ(primary->tick(1.0f / 60.0f, &changed), NV_RUNTIME_OK);
  EXPECT_EQ(sheet->tick(1.0f / 60.0f, &changed), NV_RUNTIME_OK);

  // Destroy runtimes BEFORE bridge teardown to verify weak-ref UAF safety.
  sheet.reset();
  primary.reset();
  bridge.shutdown();
  EXPECT_TRUE(!bridge.initialized());
  // Verify shutdown cleared wake_fn_ so late enqueue_uri does not invoke a stale callback.
  const int wake_before = wake_count.load();
  EXPECT_TRUE(bridge.enqueue_uri("nv://home"));
  EXPECT_EQ(wake_count.load(), wake_before);
}

void test_gtk_bridge_live_c_abi() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  EXPECT_TRUE(api != nullptr);
  if (api == nullptr) return;

  auto primary = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 800.0f, 600.0f, 1.0f));
  auto sheet = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(2u, 440.0f, 680.0f, 1.0f));
  EXPECT_TRUE(primary.has_value());
  EXPECT_TRUE(sheet.has_value());
  if (!primary || !sheet) return;

  nv::companion::gtk::BridgeConfig cfg{};
  cfg.data_root_override = "";
  cfg.allow_local_dev = true;
  nv::companion::gtk::Bridge bridge(cfg);

  // Simulate `GApplication::open` firing BEFORE `activate` / `initialize`.
  const std::array<std::string_view, 2> pre_uris = {"file:///ignored", "nv://home"};
  EXPECT_EQ(bridge.route_or_enqueue_uris(pre_uris), 1u);
  EXPECT_EQ(bridge.pending_uri_count(), 1u);

  std::string err;
  EXPECT_TRUE(bridge.initialize(primary->handle(), &err));
  EXPECT_EQ(bridge.pending_uri_count(), 1u);
  EXPECT_EQ(bridge.poll(&err), 1);
  EXPECT_EQ(bridge.pending_uri_count(), 0u);

  // Dev Sheet toggle via GTK action name (`companion-dev-sheet`).
  int opened = 0;
  int closed = 0;
  bridge.set_dev_sheet_factory(
      [&]() -> NvRuntimeHandle {
        ++opened;
        return sheet->handle();
      },
      [&]() { ++closed; });
  EXPECT_TRUE(bridge.handle_action_name("app.companion-dev-sheet", &err));
  EXPECT_EQ(opened, 1);
  EXPECT_TRUE(bridge.is_dev_sheet_open());
  bridge.notify_dev_sheet_closed();
  EXPECT_TRUE(!bridge.is_dev_sheet_open());

  EXPECT_TRUE(bridge.handle_action_name(nv::companion::gtk::kActionReturnHome, &err));
  EXPECT_TRUE(!bridge.handle_action_name(nv::companion::gtk::kActionReload, &err));

#if defined(NV_COMPANION_WITH_GTK4) || defined(NV_COMPANION_WITH_GTK4_ACTIONS)
  // Exercise real GTK4 `GApplication` actions, `<Control><Shift>k` accel, `GMenu`, and `GFile` open.
  GtkApplication* app = gtk_application_new(
      nv::companion::gtk::kAppId,
      static_cast<GApplicationFlags>(G_APPLICATION_HANDLES_OPEN | G_APPLICATION_NON_UNIQUE));
  if (app != nullptr) {
    GError* reg_err = nullptr;
    const gboolean registered = g_application_register(G_APPLICATION(app), nullptr, &reg_err);
    if (reg_err != nullptr) g_error_free(reg_err);
    EXPECT_TRUE(registered != FALSE);

    bridge.install_menu_and_actions(app, nullptr);
    EXPECT_TRUE(g_action_map_lookup_action(G_ACTION_MAP(app), nv::companion::gtk::kActionDevSheet) != nullptr);
    EXPECT_TRUE(g_action_map_lookup_action(G_ACTION_MAP(app), nv::companion::gtk::kActionReload) != nullptr);
    EXPECT_TRUE(g_action_map_lookup_action(G_ACTION_MAP(app), nv::companion::gtk::kActionReturnHome) != nullptr);
    EXPECT_TRUE(bridge.companion_menu_model() != nullptr);

    gchar** accels = gtk_application_get_accels_for_action(app, "app.companion-dev-sheet");
    EXPECT_TRUE(accels != nullptr && accels[0] != nullptr);
    if (accels != nullptr && accels[0] != nullptr) {
      guint key = 0u;
      GdkModifierType mods = static_cast<GdkModifierType>(0);
      EXPECT_TRUE(gtk_accelerator_parse(accels[0], &key, &mods) != FALSE);
      EXPECT_TRUE(key == GDK_KEY_k || key == GDK_KEY_K);
      EXPECT_EQ(
          static_cast<uint32_t>(mods),
          static_cast<uint32_t>(GDK_CONTROL_MASK | GDK_SHIFT_MASK));
    }
    g_strfreev(accels);

    // Activate `companion-dev-sheet` via real `GAction`!
    g_action_group_activate_action(
        G_ACTION_GROUP(app), nv::companion::gtk::kActionDevSheet, nullptr);
    EXPECT_TRUE(bridge.is_dev_sheet_open());
    g_action_group_activate_action(
        G_ACTION_GROUP(app), nv::companion::gtk::kActionDevSheet, nullptr);
    EXPECT_TRUE(!bridge.is_dev_sheet_open());

    // Route real `GFile` URI through `handle_gapplication_open`.
    GFile* f = g_file_new_for_uri("nv://home");
    GFile* arr[1] = {f};
    bridge.handle_gapplication_open(arr, 1);
    g_object_unref(f);

    // Hold a strong ref to a GAction across shutdown to verify GuardedCtx prevents UAF.
    GAction* held_action = g_action_map_lookup_action(G_ACTION_MAP(app), nv::companion::gtk::kActionDevSheet);
    EXPECT_TRUE(held_action != nullptr);
    if (held_action != nullptr) g_object_ref(held_action);

    // Re-calling install_menu_and_actions must stay idempotent and not fail/leak.
    bridge.install_menu_and_actions(app, nullptr);
    EXPECT_TRUE(gtk_application_get_menubar(app) != nullptr);

    bridge.shutdown();
    EXPECT_TRUE(gtk_application_get_menubar(app) == nullptr);
    if (held_action != nullptr) {
      g_action_activate(held_action, nullptr);
      EXPECT_TRUE(!bridge.is_dev_sheet_open());
      g_object_unref(held_action);
    }
    g_object_unref(app);
  }
#endif

  bridge.shutdown();
}

}  // namespace

int main() {
  test_uri_classification();
  test_local_dev_override();
  test_windows_paths_and_routing();
  test_gtk_paths_and_actions();
  test_windows_bridge_live_c_abi();
  test_gtk_bridge_live_c_abi();

  if (g_failures > 0) {
    std::cerr << "companion_cxx_bridge_test: " << g_failures << " failure(s)\n";
    return 1;
  }
  std::cout << "companion_cxx_bridge_test: all assertions passed\n";
  return 0;
}
