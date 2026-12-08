// Real-target GTK4 Direct-FFI OS module tests:
// - Real `GdkClipboard` sync + async (>16 KiB, empty string, clear, GCancellable cancellation)
// - Real GLib XDG standard paths (all 6 `StandardPathKind` values)
// - Real `GtkSettings` theme snapshot, scale factor update, retained `theme_changed` via `DirectEventHub`,
//   and POSIX/GLib locale snapshot
// - Real `GtkLinkingHost` (`canOpenUrl`, invalid URL rejection, `GApplication::open` -> `url_received`)
// - Real `GtkSecureStoreHost` (key validation `NV_MOD_INVALID_ARG`, honest `Unsupported` when D-Bus absent)
// - Honest `NV_MOD_UNSUPPORTED` haptics
// - Live `cdylib` (`NV_TEST_DIRECT_OS_APP_MODULE`) resolving & invoking registered ops via `NvDirectHostEnv`
//   and receiving retained/push events across `NvRuntimeApi` v8 + clean lease-drained teardown!
#include "../DirectModules.hpp"
#include "helpers.hpp"

#include <nv/filesystem/helpers.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/testing/pack_direct_conformance.generated.hpp>
#include <nv/linking/validate.hpp>
#include <nv/os_modules/ui_dispatch_gtk.hpp>
#include <nv/secure_store/validate.hpp>
#include <nv/system_env/locale_parser.hpp>

#if defined(__APPLE__)
#include <unistd.h>
#endif

#include <atomic>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using namespace nv::gtk;
using namespace nv::gtk::test;
namespace h = nv::host;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kSurf{1u, 1u};

void test_gtk_clipboard_leaf(NvGtkDirectModules::ClipboardHost& cb) {
  // 1. Round-trip plain UTF-8 & >16 KiB payload (zero 4 KiB truncation).
  const std::string big(20000u, 'G');
  cb.writeText(kSurf, big);
  NV_CHECK(cb.hasText(kSurf));
  const auto got_big = cb.readText(kSurf);
  NV_CHECK(got_big.has_value() && *got_big == big);

  // 2. Async `readTextAsync` completes cleanly.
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
  NV_CHECK(done.load(std::memory_order_acquire));
  NV_CHECK(async_st == NV_MOD_OK && async_val.has_value() && *async_val == big);

  // 2b. Async `writeTextAsync` round-trips cleanly.
  std::atomic<bool> write_done{false};
  int32_t write_st = -999;
  cb.writeTextAsync(kSurf, 103u, "gtk-async-write-🚀", [&](int32_t st) {
    write_st = st;
    write_done.store(true, std::memory_order_release);
  });
  for (int i = 0; i < 200 && !write_done.load(std::memory_order_acquire); ++i) {
    g_main_context_iteration(nullptr, FALSE);
  }
  NV_CHECK(write_done.load(std::memory_order_acquire));
  NV_CHECK(write_st == NV_MOD_OK);
  const auto after_async_write = cb.readText(kSurf);
  NV_CHECK(after_async_write.has_value() && *after_async_write == "gtk-async-write-🚀");

  // 3. Cancellation never crashes or leaks.
  int32_t cancel_st = 0;
  cb.readTextAsync(kSurf, 102u, [&](int32_t st, std::optional<std::string>) { cancel_st = st; });
  cb.cancel(kSurf, 102u);
  spin(20);
  NV_CHECK(cancel_st == NV_MOD_CANCELLED || cancel_st == NV_MOD_OK || cancel_st == 0);

  // 4. Empty string: `readText` is Some(""), `hasText` is false.
  cb.writeText(kSurf, "");
  NV_CHECK(!cb.hasText(kSurf));
  const auto empty_read = cb.readText(kSurf);
  NV_CHECK(empty_read.has_value() && empty_read->empty());

  // 5. Embedded NUL rejected cleanly with `NV_MOD_INVALID_ARG`.
  bool caught_nul = false;
  try {
    const std::string with_nul("abc\0def", 7u);
    cb.writeText(kSurf, with_nul);
  } catch (const h::DirectError& e) {
    caught_nul = (e.code() == NV_MOD_INVALID_ARG);
  }
  NV_CHECK(caught_nul);

  // 6. Clear leaves clipboard empty (`readText == nullopt`, `hasText == false`).
  cb.clear(kSurf);
  NV_CHECK(!cb.hasText(kSurf));
  NV_CHECK(!cb.readText(kSurf).has_value());
}

void test_gtk_filesystem_and_haptics_and_secure_store(NvGtkDirectModules& mods) {
  // All 6 GLib XDG standard paths resolve to non-empty strings.
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    const std::string p = mods.filesystem().standardPath(kSurf, kind);
    NV_CHECK(!p.empty());
  }

  // Haptics: canonical macOS `AppleHapticsHost` on Apple, honest `Unsupported` on Linux.
#if defined(__APPLE__)
  mods.haptics().impact(kSurf, hy::ImpactStyle::Medium);
  mods.haptics().notification(kSurf, hy::NotificationHaptic::Success);
  mods.haptics().selection(kSurf);
#else
  for (int i = 0; i < 3; ++i) {
    int32_t code = 0;
    try {
      if (i == 0) mods.haptics().impact(kSurf, hy::ImpactStyle::Medium);
      if (i == 1) mods.haptics().notification(kSurf, hy::NotificationHaptic::Success);
      if (i == 2) mods.haptics().selection(kSurf);
    } catch (const h::DirectError& e) {
      code = e.code();
    }
    NV_CHECK(code == NV_MOD_UNSUPPORTED);
  }
#endif

  // SecureStore rejects empty/NUL keys first (`NV_MOD_INVALID_ARG`).
  int32_t bad_key_code = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "acct");
  } catch (const h::DirectError& e) {
    bad_key_code = e.code();
  }
  NV_CHECK(bad_key_code == NV_MOD_INVALID_ARG);

#if defined(__APPLE__)
  const std::string svc = "io.github.nativeview.gtk.direct.test." + std::to_string(static_cast<long>(::getpid()));
  const std::string acct = "probe";
  const std::vector<uint8_t> secret = {'g', 't', 'k', '-', 0x00u, 0xFFu};
  struct KeychainCleanup {
    NvGtkDirectModules::SecureStoreHost& ss;
    std::string svc;
    std::string acct;
    ~KeychainCleanup() {
      try {
        (void)ss.delete_(kSurf, svc, acct);
      } catch (...) {
      }
    }
  } cleanup{mods.secure_store(), svc, acct};
  try {
    (void)mods.secure_store().delete_(kSurf, svc, acct);
    mods.secure_store().set(kSurf, svc, acct, secret);
    const auto got = mods.secure_store().get(kSurf, svc, acct);
    NV_CHECK(got.has_value() && *got == secret);
    NV_CHECK(mods.secure_store().delete_(kSurf, svc, acct));
  } catch (const h::DirectError& e) {
    NV_CHECK(e.code() == NV_MOD_PERMISSION_DENIED || e.code() == NV_MOD_IO_ERROR);
  }
#else
  if (std::getenv("DBUS_SESSION_BUS_ADDRESS") == nullptr) {
    int32_t no_dbus_code = 0;
    try {
      (void)mods.secure_store().get(kSurf, "io.github.nativeview.test", "acct");
    } catch (const h::DirectError& e) {
      no_dbus_code = e.code();
    }
    NV_CHECK(no_dbus_code == NV_MOD_UNSUPPORTED);
  }
#endif
}

void test_gtk_linking_and_system_env(NvGtkDirectModules& mods) {
  // Invalid URL rejected with `NV_MOD_INVALID_ARG`.
  int32_t bad_url = 0;
  try {
    (void)mods.linking().canOpenUrl(kSurf, "not a url");
  } catch (const h::DirectError& e) {
    bad_url = e.code();
  }
  NV_CHECK(bad_url == NV_MOD_INVALID_ARG);

  // Real GLib `g_app_info_get_default_for_uri_scheme` rejects bogus scheme.
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "nv-bogus-scheme-4c-xyz://open"));

  // `openUrl` on an unregistered scheme fails with `NV_MOD_IO_ERROR` (never silently returns OK).
  int32_t bogus_open = 0;
  try {
    mods.linking().openUrl(kSurf, "nv-bogus-scheme-4c-xyz://open");
  } catch (const h::DirectError& e) {
    bogus_open = e.code();
  }
  NV_CHECK(bogus_open == NV_MOD_IO_ERROR);

  // CLI deep-link URL parsing succeeds via `parse_launch_args`.
  {
    h::LaunchOptions lo;
    std::string parse_err;
    const char* argv[] = {"nv_gtk_shell", "--width", "700", "nv://open/42"};
    NV_CHECK(h::parse_launch_args(4, argv, lo, &parse_err) == h::LaunchParse::Run);
    NV_CHECK(lo.width == 700 && lo.launch_url == "nv://open/42");
  }

  // Theme & locale snapshots are structurally valid.
  const hy::RawThemeSnapshot theme = mods.system_env().getTheme(kSurf);
  NV_CHECK(theme.fontScaleX1000 >= 500u && theme.fontScaleX1000 <= 4000u);
  NV_CHECK(theme.scaleFactorX100 >= 50u && theme.scaleFactorX100 <= 800u);
  NV_CHECK(theme.accentRgba != 0u);

  const hy::LocaleSnapshot loc = mods.system_env().getLocale(kSurf);
  NV_CHECK(!loc.tag.empty() && !loc.language.empty() && !loc.timezone.empty());
}

void test_gtk_concurrency_cancel_wire_bridge_and_shutdown(NvGtkDirectModules& mods) {
  // 1. P0 #1 + P1 #2: Concurrent `pickFiles`/`saveFile` cancellation classifies as
  //    `NV_MOD_CANCELLED` (not `NV_MOD_IO_ERROR`), and host teardown suppresses late callbacks.
  for (uint64_t iter = 0u; iter < 4u; ++iter) {
    std::atomic<int32_t> pick_st{0};
    std::atomic<bool> pick_done{false};
    hy::FilePickerOptions opts{};
    opts.title = "Cancel Test";
    const uint64_t req_id = 3000u + iter;
    mods.filesystem().pickFiles(
        kSurf, req_id, opts, [&](int32_t st, std::vector<std::string>) {
          pick_st.store(st, std::memory_order_release);
          pick_done.store(true, std::memory_order_release);
        });
    std::thread canceller([&]() { mods.filesystem().cancel(kSurf, req_id); });
    canceller.join();
    for (int i = 0; i < 200 && !pick_done.load(std::memory_order_acquire); ++i) {
      g_main_context_iteration(nullptr, FALSE);
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    NV_CHECK(pick_done.load(std::memory_order_acquire));
    NV_CHECK(pick_st.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
  }
  {
#if defined(__APPLE__)
    std::atomic<bool> destroyed{false};
    std::atomic<bool> callback_after_destroy{false};
    std::atomic<int32_t> dtor_cancel_st{0};
    {
      NvGtkDirectModules::FilesystemHost transient_fs;
      hy::SaveFileOptions sopts{};
      sopts.defaultName = "cancel.txt";
      transient_fs.saveFile(kSurf, 3100u, sopts, [&](int32_t st, std::optional<std::string>) {
        if (destroyed.load(std::memory_order_acquire)) {
          callback_after_destroy.store(true, std::memory_order_release);
        } else {
          dtor_cancel_st.store(st, std::memory_order_release);
        }
      });
    }
    destroyed.store(true, std::memory_order_release);
    spin(30);
    NV_CHECK(dtor_cancel_st.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
    NV_CHECK(!callback_after_destroy.load(std::memory_order_acquire));
#else
    std::atomic<bool> callback_after_destroy{false};
    {
      nv::filesystem_gtk::GtkFilesystemHost transient_fs(nullptr, mods.dispatch_gate());
      hy::SaveFileOptions sopts{};
      sopts.defaultName = "cancel.txt";
      transient_fs.saveFile(kSurf, 3100u, sopts, [&](int32_t, std::optional<std::string>) {
        callback_after_destroy.store(true, std::memory_order_release);
      });
    }
    spin(30);
    NV_CHECK(!callback_after_destroy.load(std::memory_order_acquire));
#endif
  }

  // 2. P0 #4: Repeated SystemEnv start/stop/destroy never UAFs on queued callbacks.
  {
#if defined(__APPLE__)
    NvGtkDirectModules::SystemEnvHost transient_env;
#else
    NvGtkDirectModules::SystemEnvHost transient_env(mods.dispatch_gate());
#endif
    const NvDirectEventSink noop_sink{nullptr, nullptr};
    transient_env.start_watching(noop_sink, NvSurfaceToken{0u, 0u}, false);
    transient_env.stop_watching();
    transient_env.start_watching(noop_sink, NvSurfaceToken{0u, 0u}, false);
  }
  spin(20);

  // 3. P0 #3 + P1 #6: Off-thread `wire_to_direct_clipboard` (simulating `PairHostRpcBridge`) with
  //    explicit caller-chosen `request_id`s, lock-only off-thread `getTheme()`, and cancel sentinel.
  struct WireCapture {
    std::mutex mu;
    bool done = false;
    uint64_t req_id = 0u;
    int32_t status = -999;
    std::vector<uint8_t> payload;
  };
  const auto on_wire_done = [](void* ctx, uint64_t req_id, int32_t status, const uint8_t* ptr,
                               size_t len) noexcept {
    auto* cap = static_cast<WireCapture*>(ctx);
    std::lock_guard<std::mutex> lock(cap->mu);
    cap->req_id = req_id;
    cap->status = status;
    if (ptr != nullptr && len > 0u) cap->payload.assign(ptr, ptr + len);
    cap->done = true;
  };

  // Off-thread `getTheme()` hits lock-only cache without needing main-loop iteration!
  std::atomic<bool> theme_ok{false};
  std::thread theme_worker([&]() {
    const hy::RawThemeSnapshot snap = mods.system_env().getTheme(kSurf);
    theme_ok.store(snap.accentRgba != 0u && snap.scaleFactorX100 >= 50u, std::memory_order_release);
  });
  theme_worker.join();
  NV_CHECK(theme_ok.load(std::memory_order_acquire));

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  const void* cb_ops = api->get_host_ops(
      NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH, sizeof(NvModClipboardHostOps));
  NV_CHECK(cb_ops != nullptr);

  WireCapture write_cap, read_cap, async_cap;
  std::atomic<bool> worker_finished{false};
  std::thread rpc_worker([&]() {
    constexpr std::string_view kWireText = "nv-gtk-wire-offthread-4c";
    const int32_t wrc = hy::ClipboardHostRegistration::wire_to_direct_clipboard(
        cb_ops, kSurf, 4201u, NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT,
        reinterpret_cast<const uint8_t*>(kWireText.data()), kWireText.size(), on_wire_done,
        &write_cap);
    NV_CHECK(wrc == NV_MOD_OK);

    const int32_t rrc = hy::ClipboardHostRegistration::wire_to_direct_clipboard(
        cb_ops, kSurf, 4202u, NV_MOD_CLIPBOARD_METHOD_READ_TEXT, nullptr, 0u, on_wire_done,
        &read_cap);
    NV_CHECK(rrc == NV_MOD_OK);

    const int32_t arc = hy::ClipboardHostRegistration::wire_to_direct_clipboard(
        cb_ops, kSurf, 4203u, NV_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC, nullptr, 0u, on_wire_done,
        &async_cap);
    NV_CHECK(arc == NV_MOD_OK);

    // Explicit `method_id == 0` cancel sentinel with 8-byte LE request_id.
    uint8_t cancel_buf[8]{};
    const uint64_t cancel_id = 4299u;
    std::memcpy(cancel_buf, &cancel_id, 8u);
    const int32_t crc = hy::ClipboardHostRegistration::wire_to_direct_clipboard(
        cb_ops, kSurf, 0u, 0u, cancel_buf, sizeof(cancel_buf), nullptr, nullptr);
    NV_CHECK(crc == NV_MOD_OK);
    worker_finished.store(true, std::memory_order_release);
  });

  // Pump GLib main context while background RPC worker runs off-thread.
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (std::chrono::steady_clock::now() < deadline) {
    g_main_context_iteration(nullptr, FALSE);
    bool all_done = false;
    {
      std::lock_guard<std::mutex> l1(write_cap.mu);
      std::lock_guard<std::mutex> l2(read_cap.mu);
      std::lock_guard<std::mutex> l3(async_cap.mu);
      all_done = worker_finished.load(std::memory_order_acquire) && write_cap.done &&
                 read_cap.done && async_cap.done;
    }
    if (all_done) break;
    std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  rpc_worker.join();
  NV_CHECK(write_cap.done && write_cap.req_id == 4201u && write_cap.status == NV_MOD_OK);
  NV_CHECK(read_cap.done && read_cap.req_id == 4202u && read_cap.status == NV_MOD_OK);
  NV_CHECK(read_cap.payload.size() > 1u && read_cap.payload[0] == 1u);
  const std::string read_str(
      reinterpret_cast<const char*>(read_cap.payload.data() + 1u), read_cap.payload.size() - 1u);
  NV_CHECK(read_str == "nv-gtk-wire-offthread-4c");
  NV_CHECK(async_cap.done && async_cap.req_id == 4203u && async_cap.status == NV_MOD_OK);
  NV_CHECK(async_cap.payload.size() > 1u && async_cap.payload[0] == 1u);
  const std::string async_str(
      reinterpret_cast<const char*>(async_cap.payload.data() + 1u), async_cap.payload.size() - 1u);
  NV_CHECK(async_str == "nv-gtk-wire-offthread-4c");
  mods.clipboard().clear(kSurf);

  // 4. P0 #3 shutdown abort: closing `UiDispatchGate` wakes a blocked off-thread sync call with
  //    `NV_MOD_CANCELLED` without deadlocking when the UI loop is no longer pumping.
  {
    auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
    std::atomic<int32_t> abort_code{0};
    std::thread blocked([&]() {
      try {
        (void)nv::os_modules::run_sync_on_gtk_main(gate, []() -> int { return 1; });
      } catch (const h::DirectError& e) {
        abort_code.store(e.code(), std::memory_order_release);
      }
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(15));
    gate->close();
    blocked.join();
    NV_CHECK(abort_code.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
    spin(5);  // flush dropped GSource cleanly under ASan
  }
}

void test_gtk_direct_cdylib_e2e_and_teardown() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  // Declared BEFORE `host` so `host` drops its `DirectEnvState` leases before `mods` unregisters.
#if defined(__APPLE__)
  NvGtkDirectModules mods(
      "io.github.nativeview.gtk.direct.test." + std::to_string(static_cast<long>(::getpid())));
#else
  NvGtkDirectModules mods;
#endif
  // Cold-start launch URL queued before registration: drained exactly once when the cdylib binds.
  NV_CHECK(mods.linking().deliver_incoming_url("nv://gtk/startup") == NV_MOD_OK);
  NV_CHECK(mods.register_all(api, &nv_runtime_register_wire_bridge));

  // Verify registry lookup succeeds for all 6 modules via `api->get_host_ops`.
  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_FILESYSTEM_SERVICE_ID, NV_MOD_FILESYSTEM_SCHEMA_HASH,
                              sizeof(NvModFilesystemHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SECURE_STORE_SERVICE_ID, NV_MOD_SECURE_STORE_SCHEMA_HASH,
                              sizeof(NvModSecureStoreHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_LINKING_SERVICE_ID, NV_MOD_LINKING_SCHEMA_HASH,
                              sizeof(NvModLinkingHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NvModSystemEnvHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NvModHapticsHostOps)) != nullptr);
#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
  {
    const auto* notif_ops = static_cast<const NvModNotificationsHostOps*>(
        api->get_host_ops(NV_MOD_NOTIFICATIONS_SERVICE_ID, NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
                          sizeof(NvModNotificationsHostOps)));
    NV_CHECK(notif_ops != nullptr);
    if (notif_ops != nullptr) {
      NvHybridNotificationPermission perm = 99u;
      const int32_t perm_rc = notif_ops->check_permission(notif_ops->host_ctx, kSurf, &perm);
#if defined(__APPLE__)
      NV_CHECK(perm_rc == NV_MOD_OK);
      NV_CHECK(perm == NV_HYBRID_NOTIFICATION_PERMISSION_NOT_DETERMINED);
#else
      NV_CHECK(perm_rc == NV_MOD_OK || perm_rc == NV_MOD_UNSUPPORTED);
      if (perm_rc == NV_MOD_OK) {
        NV_CHECK(hy::is_valid_NotificationPermission(perm));
      }
#endif
      h::BytesSinkCollector ev_sink;
      NV_CHECK(notif_ops->poll_events(notif_ops->host_ctx, kSurf,
                                      &h::BytesSinkCollector::callback, &ev_sink) == NV_MOD_OK);
      NV_CHECK(ev_sink.called() && !ev_sink.violated());
      h::WireReader ev_reader(ev_sink.bytes());
      NV_CHECK(ev_reader.read_u32() == 0u && ev_reader.require_end());
    }
  }
#endif

  test_gtk_clipboard_leaf(mods.clipboard());
  test_gtk_filesystem_and_haptics_and_secure_store(mods);
  test_gtk_linking_and_system_env(mods);
  test_gtk_concurrency_cancel_wire_bridge_and_shutdown(mods);

  {
    NvGtkHost host(GtkHostConfig{.surface_id = 41u, .width = 400.0f, .height = 240.0f});
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NV_CHECK(host.load_dylib(NV_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    (void)host.pump();
    spin(10);
    (void)host.pump();

    const std::string status0 = label_text(host.widget_for_node_id(3u));
    NV_CHECK(status0.find("fs=0;") != std::string::npos);
    NV_CHECK(status0.find("has_temp=1;") != std::string::npos);
#if defined(__APPLE__)
    NV_CHECK(status0.find("hap=0;") != std::string::npos);
#else
    NV_CHECK(status0.find("hap=" + std::to_string(NV_MOD_UNSUPPORTED) + ";") != std::string::npos);
#endif
    NV_CHECK(status0.find("thm=0;") != std::string::npos);
    NV_CHECK(status0.find("launch=nv://gtk/startup;") != std::string::npos);

    // Retained `theme_changed` & `locale_changed` were seeded into `DirectEventHub` on register_all.
    const std::string events0 = label_text(host.widget_for_node_id(4u));
    NV_CHECK(events0.find("tev=1;") != std::string::npos);
    NV_CHECK(events0.find("lev=1;") != std::string::npos);

    // Live scale-factor update pushes a new retained `theme_changed` snapshot to the loaded cdylib.
    mods.system_env().set_scale_factor(2.0);
    spin(10);
    (void)host.pump();
    const std::string events1 = label_text(host.widget_for_node_id(4u));
    NV_CHECK(events1.find("esc=200;") != std::string::npos);

    // `GApplication::open` delivers `url_received` push event to the loaded cdylib.
    GFile* gfile = g_file_new_for_uri("nv://gtk/deeplink?tab=4c");
    GFile* files[1] = {gfile};
    mods.handle_gapplication_open(files, 1);
    g_object_unref(gfile);
    spin(10);
    (void)host.pump();
    const std::string events2 = label_text(host.widget_for_node_id(4u));
    NV_CHECK(events2.find("uev=1;") != std::string::npos);
    NV_CHECK(events2.find("url=nv://gtk/deeplink?tab=4c") != std::string::npos);

    // Pressing button node 2 triggers real `GdkClipboard` sync + async round-trip from inside cdylib!
    NV_CHECK(host.simulate_press(2u));
    spin(40);
    (void)host.pump();
    const std::string status1 = label_text(host.widget_for_node_id(3u));
    NV_CHECK(status1.find("clip=0;has=1;ct=nv-direct-cdylib-probe") != std::string::npos);
    const std::string async1 = label_text(host.widget_for_node_id(5u));
    NV_CHECK(async1.find("ac=1;ast=0;at=nv-direct-cdylib-probe") != std::string::npos);

    mods.clipboard().clear(kSurf);
  }

  // Single-sourced Direct-FFI + desktop-menu pack conformance (`[INV:host-conformance-single-source]`).
  {
    const auto direct_report = nv::host::pack_direct::run(
        "gtk",
        api,
        kSurf,
        [&](uint32_t item_id) -> nv::host::pack_direct::MenuItemDump {
          auto& dm = mods.desktop_menu();
          if (dm.action_for_item(item_id) == nullptr) return {};
          return nv::host::pack_direct::MenuItemDump{
              true, dm.item_label(item_id), dm.item_enabled(item_id), dm.item_checked(item_id)};
        });
    NV_CHECK(direct_report.print("gtk (pack_direct)"));
  }

  // Unregister cleanly after `host` destroyed (verifies lease draining without deadlock).
  mods.unregister_all();
  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) == nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_HAPTICS_SERVICE_ID, NV_MOD_HAPTICS_SCHEMA_HASH,
                              sizeof(NvModHapticsHostOps)) == nullptr);
}

}  // namespace

void nv_test_gtk_direct_modules() { test_gtk_direct_cdylib_e2e_and_teardown(); }
