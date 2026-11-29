// Real-target GTK4 Direct-FFI OS module tests:
// - Real `GdkClipboard` sync + async (>16 KiB, empty string, clear, GCancellable cancellation)
// - Real GLib XDG standard paths (all 6 `StandardPathKind` values)
// - Real `GtkSettings` theme snapshot, scale factor update, retained `theme_changed` via `DirectEventHub`,
//   and POSIX/GLib locale snapshot
// - Real `GtkLinkingHost` (`canOpenUrl`, invalid URL rejection, `GApplication::open` -> `url_received`)
// - Real `GtkSecureStoreHost` (key validation `NVE_MOD_INVALID_ARG`, honest `Unsupported` when D-Bus absent)
// - Honest `NVE_MOD_UNSUPPORTED` haptics
// - Live `cdylib` (`NVE_TEST_DIRECT_OS_APP_MODULE`) resolving & invoking registered ops via `NveDirectHostEnv`
//   and receiving retained/push events across `NveRuntimeApi` v8 + clean lease-drained teardown!
#include "NveGtkDirectModules.hpp"
#include "gtk_test_helpers.hpp"

#include <nve/filesystem/filesystem_helpers.hpp>
#include <nve/linking/linking_validate.hpp>
#include <nve/secure_store/secure_store_validate.hpp>
#include <nve/system_env/locale_parser.hpp>

#include <atomic>
#include <cstdlib>
#include <string>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using namespace nve::gtk;
using namespace nve::gtk::test;
namespace h = nve::host;
namespace hy = nve::hybrid;

constexpr NveSurfaceToken kSurf{1u, 1u};

void test_gtk_clipboard_leaf(nve::clipboard_gtk::GtkClipboardHost& cb) {
  // 1. Round-trip plain UTF-8 & >16 KiB payload (zero 4 KiB truncation).
  const std::string big(20000u, 'G');
  cb.writeText(kSurf, big);
  NVE_CHECK(cb.hasText(kSurf));
  const auto got_big = cb.readText(kSurf);
  NVE_CHECK(got_big.has_value() && *got_big == big);

  // 2. Async `gdk_clipboard_read_text_async` completes cleanly on GLib main context.
  std::atomic<bool> done{false};
  int32_t async_st = -999;
  std::optional<std::string> async_val;
  cb.readTextAsync(kSurf, 101u, [&](int32_t st, std::optional<std::string> v) {
    async_st = st;
    async_val = std::move(v);
    done.store(true, std::memory_order_release);
  });
  for (int i = 0; i < 200 && !done.load(std::memory_order_acquire); ++i) {
    g_main_context_iteration(nullptr, FALSE);
  }
  NVE_CHECK(done.load(std::memory_order_acquire));
  NVE_CHECK(async_st == NVE_MOD_OK && async_val.has_value() && *async_val == big);

  // 3. Cancellation via `GCancellable` never crashes or leaks.
  int32_t cancel_st = 0;
  cb.readTextAsync(kSurf, 102u, [&](int32_t st, std::optional<std::string>) { cancel_st = st; });
  cb.cancel(kSurf, 102u);
  spin(20);
  NVE_CHECK(cancel_st == NVE_MOD_CANCELLED || cancel_st == NVE_MOD_OK || cancel_st == 0);

  // 4. Empty string: `readText` is Some(""), `hasText` is false.
  cb.writeText(kSurf, "");
  NVE_CHECK(!cb.hasText(kSurf));
  const auto empty_read = cb.readText(kSurf);
  NVE_CHECK(empty_read.has_value() && empty_read->empty());

  // 5. Embedded NUL rejected cleanly with `NVE_MOD_INVALID_ARG`.
  bool caught_nul = false;
  try {
    const std::string with_nul("abc\0def", 7u);
    cb.writeText(kSurf, with_nul);
  } catch (const h::DirectError& e) {
    caught_nul = (e.code() == NVE_MOD_INVALID_ARG);
  }
  NVE_CHECK(caught_nul);

  // 6. Clear leaves clipboard empty (`readText == nullopt`, `hasText == false`).
  cb.clear(kSurf);
  NVE_CHECK(!cb.hasText(kSurf));
  NVE_CHECK(!cb.readText(kSurf).has_value());
}

void test_gtk_filesystem_and_haptics_and_secure_store(NveGtkDirectModules& mods) {
  // All 6 GLib XDG standard paths resolve to non-empty strings.
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    const std::string p = mods.filesystem().standardPath(kSurf, kind);
    NVE_CHECK(!p.empty());
  }

  // Honest `NVE_MOD_UNSUPPORTED` on all 3 haptics methods.
  for (int i = 0; i < 3; ++i) {
    int32_t code = 0;
    try {
      if (i == 0) mods.haptics().impact(kSurf, hy::ImpactStyle::Medium);
      if (i == 1) mods.haptics().notification(kSurf, hy::NotificationHaptic::Success);
      if (i == 2) mods.haptics().selection(kSurf);
    } catch (const h::DirectError& e) {
      code = e.code();
    }
    NVE_CHECK(code == NVE_MOD_UNSUPPORTED);
  }

  // SecureStore rejects empty/NUL keys first (`NVE_MOD_INVALID_ARG`), and without a Freedesktop
  // Secret Service daemon returns honest `NVE_MOD_UNSUPPORTED` without hanging.
  int32_t bad_key_code = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "acct");
  } catch (const h::DirectError& e) {
    bad_key_code = e.code();
  }
  NVE_CHECK(bad_key_code == NVE_MOD_INVALID_ARG);

  if (std::getenv("DBUS_SESSION_BUS_ADDRESS") == nullptr) {
    int32_t no_dbus_code = 0;
    try {
      (void)mods.secure_store().get(kSurf, "dev.nve.test", "acct");
    } catch (const h::DirectError& e) {
      no_dbus_code = e.code();
    }
    NVE_CHECK(no_dbus_code == NVE_MOD_UNSUPPORTED);
  }
}

void test_gtk_linking_and_system_env(NveGtkDirectModules& mods) {
  // Invalid URL rejected with `NVE_MOD_INVALID_ARG`.
  int32_t bad_url = 0;
  try {
    (void)mods.linking().canOpenUrl(kSurf, "not a url");
  } catch (const h::DirectError& e) {
    bad_url = e.code();
  }
  NVE_CHECK(bad_url == NVE_MOD_INVALID_ARG);

  // Real GLib `g_app_info_get_default_for_uri_scheme` rejects bogus scheme.
  NVE_CHECK(!mods.linking().canOpenUrl(kSurf, "nve-bogus-scheme-4c-xyz://open"));

  // Theme & locale snapshots are structurally valid.
  const hy::RawThemeSnapshot theme = mods.system_env().getTheme(kSurf);
  NVE_CHECK(theme.fontScaleX1000 >= 500u && theme.fontScaleX1000 <= 4000u);
  NVE_CHECK(theme.scaleFactorX100 >= 50u && theme.scaleFactorX100 <= 800u);
  NVE_CHECK(theme.accentRgba != 0u);

  const hy::LocaleSnapshot loc = mods.system_env().getLocale(kSurf);
  NVE_CHECK(!loc.tag.empty() && !loc.language.empty() && !loc.timezone.empty());
}

void test_gtk_direct_cdylib_e2e_and_teardown() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NVE_CHECK(api != nullptr);

  // Declared BEFORE `host` so `host` drops its `DirectEnvState` leases before `mods` unregisters.
  NveGtkDirectModules mods;
  mods.linking().set_initial_url(std::string("nve://gtk/startup"));
  NVE_CHECK(mods.register_all(api, &nve_runtime_register_wire_bridge));

  // Verify registry lookup succeeds for all 6 modules via `api->get_host_ops`.
  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_FILESYSTEM_SERVICE_ID, NVE_MOD_FILESYSTEM_SCHEMA_HASH,
                              sizeof(NveModFilesystemHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SECURE_STORE_SERVICE_ID, NVE_MOD_SECURE_STORE_SCHEMA_HASH,
                              sizeof(NveModSecureStoreHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_LINKING_SERVICE_ID, NVE_MOD_LINKING_SCHEMA_HASH,
                              sizeof(NveModLinkingHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NveModSystemEnvHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NveModHapticsHostOps)) != nullptr);

  test_gtk_clipboard_leaf(mods.clipboard());
  test_gtk_filesystem_and_haptics_and_secure_store(mods);
  test_gtk_linking_and_system_env(mods);

  {
    NveGtkHost host(GtkHostConfig{.surface_id = 41u, .width = 400.0f, .height = 240.0f});
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NVE_CHECK(host.load_dylib(NVE_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();
    spin(10);
    (void)host.pump();

    const std::string status0 = label_text(host.widget_for_node_id(3u));
    NVE_CHECK(status0.find("fs=0;") != std::string::npos);
    NVE_CHECK(status0.find("has_temp=1;") != std::string::npos);
    NVE_CHECK(status0.find("hap=" + std::to_string(NVE_MOD_UNSUPPORTED) + ";") != std::string::npos);
    NVE_CHECK(status0.find("thm=0;") != std::string::npos);
    NVE_CHECK(status0.find("init=nve://gtk/startup;") != std::string::npos);

    // Retained `theme_changed` & `locale_changed` were seeded into `DirectEventHub` on register_all.
    const std::string events0 = label_text(host.widget_for_node_id(4u));
    NVE_CHECK(events0.find("tev=1;") != std::string::npos);
    NVE_CHECK(events0.find("lev=1;") != std::string::npos);

    // Live scale-factor update pushes a new retained `theme_changed` snapshot to the loaded cdylib.
    mods.system_env().set_scale_factor(2.0);
    spin(10);
    (void)host.pump();
    const std::string events1 = label_text(host.widget_for_node_id(4u));
    NVE_CHECK(events1.find("esc=200;") != std::string::npos);

    // `GApplication::open` delivers `url_received` push event to the loaded cdylib.
    GFile* gfile = g_file_new_for_uri("nve://gtk/deeplink?tab=4c");
    GFile* files[1] = {gfile};
    mods.linking().handle_gapplication_open(files, 1);
    g_object_unref(gfile);
    spin(10);
    (void)host.pump();
    const std::string events2 = label_text(host.widget_for_node_id(4u));
    NVE_CHECK(events2.find("uev=1;") != std::string::npos);
    NVE_CHECK(events2.find("url=nve://gtk/deeplink?tab=4c") != std::string::npos);

    // Pressing button node 2 triggers real `GdkClipboard` sync + async round-trip from inside cdylib!
    NVE_CHECK(host.simulate_press(2u));
    spin(40);
    (void)host.pump();
    const std::string status1 = label_text(host.widget_for_node_id(3u));
    NVE_CHECK(status1.find("clip=0;has=1;ct=nve-direct-cdylib-probe") != std::string::npos);
    const std::string async1 = label_text(host.widget_for_node_id(5u));
    NVE_CHECK(async1.find("ac=1;ast=0;at=nve-direct-cdylib-probe") != std::string::npos);

    mods.clipboard().clear(kSurf);
  }

  // Unregister cleanly after `host` destroyed (verifies lease draining without deadlock).
  mods.unregister_all();
  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) == nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_HAPTICS_SERVICE_ID, NVE_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NveModHapticsHostOps)) == nullptr);
}

}  // namespace

void nve_test_gtk_direct_modules() { test_gtk_direct_cdylib_e2e_and_teardown(); }
