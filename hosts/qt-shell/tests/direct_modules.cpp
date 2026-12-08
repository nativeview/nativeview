// Real-target Qt 6 Direct-FFI OS module tests (under `QT_QPA_PLATFORM=offscreen`):
// - Real `QClipboard` round-trip (>16 KiB UTF-8, Unicode, empty string, clear, inline `read_text_async`)
// - Real `QStandardPaths` (all 6 `StandardPathKind`s) + non-blocking `QFileDialog::open()` cancellation via `reject()`
// - Real `QStyleHints::setColorScheme` signal -> retained `theme_changed` across `DirectEventHub` (survives hot reload!)
// - Real `QLocale::system()` + `QTimeZone` snapshot
// - Real `QtLinkingHost` (`canOpenUrl` via `NSWorkspace` on macOS, invalid URL -> `NV_MOD_INVALID_ARG`,
//   live `QEvent::FileOpen` -> `url_received`)
// - Real `QtSecureStoreHost` (key validation, real macOS Keychain round-trip under ephemeral test service)
// - Real `QtHapticsHost` (macOS `NSHapticFeedbackManager` / honest `Unsupported` elsewhere)
// - Live `cdylib` (`NV_TEST_DIRECT_OS_APP_MODULE`) invoking direct host ops + clean teardown!
#include "../DirectModules.hpp"
#include <nv/qt/widget.hpp>
#include <nv/qt/widget_internal.hpp>
#include "helpers.hpp"

#include <nv/host/launch_options.hpp>
#include <nv/host/testing/pack_direct_conformance.generated.hpp>
#include <nv/os_modules/ui_dispatch_qt.hpp>

#include <QApplication>
#include <QColor>
#include <QEvent>
#include <QFileDialog>
#include <QFileOpenEvent>
#include <QFont>
#include <QGuiApplication>
#include <QPalette>
#include <QPointer>
#include <QStyleHints>
#include <QUrl>
#include <QWidget>

#if defined(__APPLE__)
#include <unistd.h>
#elif defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <windows.h>
#endif

#include <atomic>
#include <chrono>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using namespace nv::qt;
using namespace nv::qt::test;
namespace h = nv::host;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kSurf{1u, 1u};

std::string widget_text(NvQtWidget& w, uint32_t id) {
  const auto* node = dynamic_cast<const NvQtNodeWidget*>(w.nativeWidgetForNodeId(id));
  return node != nullptr ? node->text().toStdString() : std::string();
}

void test_qt_clipboard_leaf(NvQtDirectModules::ClipboardHost& cb) {
  // >16 KiB UTF-8 round-trip (proving zero legacy 4 KiB cap) + multi-byte Unicode.
  const std::string big = std::string(18000u, 'Q') + "-\xF0\x9F\x9A\x80-utf8";
  cb.writeText(kSurf, big);
  NV_CHECK(cb.hasText(kSurf));
  const auto sync_got = cb.readText(kSurf);
  NV_CHECK(sync_got.has_value() && *sync_got == big);

  // Inline `readTextAsync` completes cleanly.
  bool called = false;
  int32_t st = -1;
  std::optional<std::string> async_got;
  cb.readTextAsync(kSurf, 77u, [&](int32_t s, std::optional<std::string> v) {
    called = true;
    st = s;
    async_got = std::move(v);
  });
  NV_CHECK(called && st == NV_MOD_OK && async_got.has_value() && *async_got == big);

  // Async `writeTextAsync` + pre-cancel tombstone check.
  bool write_called = false;
  int32_t write_st = -1;
  cb.writeTextAsync(kSurf, 78u, "qt-async-write-🚀", [&](int32_t s) {
    write_called = true;
    write_st = s;
  });
  NV_CHECK(write_called && write_st == NV_MOD_OK);
  const auto after_write = cb.readText(kSurf);
  NV_CHECK(after_write.has_value() && *after_write == "qt-async-write-🚀");

  bool cancel_read_fired = false;
  cb.cancel(kSurf, 79u);
  cb.readTextAsync(kSurf, 79u, [&](int32_t s, std::optional<std::string>) {
    if (s == NV_MOD_OK) cancel_read_fired = true;
  });
  NV_CHECK(!cancel_read_fired);

  // Embedded NUL rejected with `NV_MOD_INVALID_ARG`.
  int32_t nul_code = 0;
  try {
    const std::string with_nul("abc\0def", 7u);
    cb.writeText(kSurf, with_nul);
  } catch (const h::DirectError& e) {
    nul_code = e.code();
  }
  NV_CHECK(nul_code == NV_MOD_INVALID_ARG);

  // Empty string -> `hasText() == false`, `readText() == Some("")`.
  cb.writeText(kSurf, "");
  NV_CHECK(!cb.hasText(kSurf));
  const auto empty_got = cb.readText(kSurf);
  NV_CHECK(empty_got.has_value() && empty_got->empty());

  // Clear -> `hasText() == false`, `readText() == nullopt`.
  cb.clear(kSurf);
  NV_CHECK(!cb.hasText(kSurf));
  NV_CHECK(!cb.readText(kSurf).has_value());
}

void test_qt_filesystem_and_cancel(NvQtDirectModules::FilesystemHost& fs) {
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    const std::string p = fs.standardPath(kSurf, kind);
    NV_CHECK(!p.empty());
  }

  // Non-blocking file picker cancelled cleanly via `cancel()`.
  int32_t pick_st = 0;
  hy::FilePickerOptions popts{};
  popts.title = "Pick Test";
  popts.filters.push_back(hy::FileFilter{.name = "Images", .extensions = {".png", "*.jpg"}});
  fs.pickFiles(kSurf, 501u, popts, [&](int32_t st, std::vector<std::string>) { pick_st = st; });
  fs.cancel(kSurf, 501u);
  spin(8);
  NV_CHECK(pick_st == NV_MOD_CANCELLED);

  int32_t save_st = 0;
  hy::SaveFileOptions sopts{};
  sopts.title = "Save Test";
  sopts.defaultName = "out.txt";
  fs.saveFile(kSurf, 502u, sopts, [&](int32_t st, std::optional<std::string>) { save_st = st; });
  fs.cancel(kSurf, 502u);
  spin(8);
  NV_CHECK(save_st == NV_MOD_CANCELLED);

#if !defined(__APPLE__) && !defined(_WIN32)
  // P1 #5: Destroying the parent QWidget while a QFileDialog is open must complete with
  // `NV_MOD_CANCELLED` via `QObject::destroyed` instead of hanging forever.
  {
    int32_t parent_destroy_st = 0;
    int call_count = 0;
    auto* temp_parent = new QWidget();
    fs.set_parent_widget(temp_parent);
    fs.pickFiles(kSurf, 503u, popts, [&](int32_t st, std::vector<std::string>) {
      parent_destroy_st = st;
      ++call_count;
    });
    delete temp_parent;
    fs.set_parent_widget(nullptr);
    spin(8);
    NV_CHECK(call_count == 1 && parent_destroy_st == NV_MOD_CANCELLED);
  }
#endif
}

void test_qt_offthread_wire_bridge_and_shutdown(NvQtDirectModules& mods) {
  // 1. CLI deep-link parsing with `--quick` extra flag.
  {
    h::LaunchOptions lo;
    bool quick = false;
    std::string err;
    const auto quick_flag = [&quick](std::string_view f, const char*) {
      if (f != "--quick") return 0;
      quick = true;
      return 1;
    };
    const char* argv[] = {"nv_qt_shell", "--quick", "nv://open/42"};
    NV_CHECK(h::parse_launch_args(3, argv, lo, &err, quick_flag) == h::LaunchParse::Run);
    NV_CHECK(quick && lo.launch_url == "nv://open/42");
  }

  // 2. Lock-only off-thread `getTheme()` completes without pumping Qt events.
  std::atomic<bool> theme_ok{false};
  std::thread theme_worker([&]() {
    const hy::RawThemeSnapshot snap = mods.system_env().getTheme(kSurf);
    theme_ok.store(snap.accentRgba != 0u && snap.scaleFactorX100 >= 50u, std::memory_order_release);
  });
  theme_worker.join();
  NV_CHECK(theme_ok.load(std::memory_order_acquire));

  // 3. P2 #1: Off-thread macOS haptics safely dispatches to main queue without crashing.
#if defined(__APPLE__)
  std::thread hap_worker([&]() { mods.haptics().selection(kSurf); });
  hap_worker.join();
#endif

  // 4. P0 #3 + P1 #6: Off-thread `wire_to_direct_clipboard` + off-thread `QtFilesystemHost`
  //    open/cancel marshal safely onto Qt GUI thread with exact caller `request_id` echo.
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

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  const void* cb_ops = api->get_host_ops(
      NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH, sizeof(NvModClipboardHostOps));
  NV_CHECK(cb_ops != nullptr);

  WireCapture write_cap, read_cap, async_cap;
  std::atomic<int32_t> offthread_fs_cancel_st{0};
  std::atomic<bool> offthread_fs_done{false};
  std::atomic<bool> worker_finished{false};

  std::thread rpc_worker([&]() {
    constexpr std::string_view kWireText = "nv-qt-wire-offthread-4c";
    NV_CHECK(hy::ClipboardHostRegistration::wire_to_direct_clipboard(
                  cb_ops, kSurf, 7101u, NV_MOD_CLIPBOARD_METHOD_WRITE_TEXT,
                  reinterpret_cast<const uint8_t*>(kWireText.data()), kWireText.size(),
                  on_wire_done, &write_cap) == NV_MOD_OK);
    NV_CHECK(hy::ClipboardHostRegistration::wire_to_direct_clipboard(
                  cb_ops, kSurf, 7102u, NV_MOD_CLIPBOARD_METHOD_READ_TEXT, nullptr, 0u,
                  on_wire_done, &read_cap) == NV_MOD_OK);
    NV_CHECK(hy::ClipboardHostRegistration::wire_to_direct_clipboard(
                  cb_ops, kSurf, 7103u, NV_MOD_CLIPBOARD_METHOD_READ_TEXT_ASYNC, nullptr, 0u,
                  on_wire_done, &async_cap) == NV_MOD_OK);

    // Off-thread `pickFiles` + `cancel` (must never touch QWidget off GUI thread).
    hy::FilePickerOptions popts{};
    popts.title = "Offthread Qt Picker";
    mods.filesystem().pickFiles(
        kSurf, 7104u, popts, [&](int32_t st, std::vector<std::string>) {
          offthread_fs_cancel_st.store(st, std::memory_order_release);
          offthread_fs_done.store(true, std::memory_order_release);
        });
    mods.filesystem().cancel(kSurf, 7104u);
    worker_finished.store(true, std::memory_order_release);
  });

  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(5);
  while (std::chrono::steady_clock::now() < deadline) {
    QCoreApplication::processEvents();
    bool all_done = false;
    {
      std::lock_guard<std::mutex> l1(write_cap.mu);
      std::lock_guard<std::mutex> l2(read_cap.mu);
      std::lock_guard<std::mutex> l3(async_cap.mu);
      all_done = worker_finished.load(std::memory_order_acquire) && write_cap.done &&
                 read_cap.done && async_cap.done && offthread_fs_done.load(std::memory_order_acquire);
    }
    if (all_done) break;
    std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  rpc_worker.join();
  NV_CHECK(write_cap.done && write_cap.req_id == 7101u && write_cap.status == NV_MOD_OK);
  NV_CHECK(read_cap.done && read_cap.req_id == 7102u && read_cap.status == NV_MOD_OK);
  NV_CHECK(read_cap.payload.size() > 1u && read_cap.payload[0] == 1u);
  NV_CHECK(std::string(reinterpret_cast<const char*>(read_cap.payload.data() + 1u),
                        read_cap.payload.size() - 1u) == "nv-qt-wire-offthread-4c");
  NV_CHECK(async_cap.done && async_cap.req_id == 7103u && async_cap.status == NV_MOD_OK);
  NV_CHECK(async_cap.payload.size() > 1u && async_cap.payload[0] == 1u);
  NV_CHECK(std::string(reinterpret_cast<const char*>(async_cap.payload.data() + 1u),
                        async_cap.payload.size() - 1u) == "nv-qt-wire-offthread-4c");
  NV_CHECK(offthread_fs_done.load(std::memory_order_acquire) &&
            offthread_fs_cancel_st.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
  mods.clipboard().clear(kSurf);

#if !defined(__APPLE__) && !defined(_WIN32)
  // 5. P2 #2: Live `QGuiApplication::setFont` updates `fontScaleX1000` on Linux QtSystemEnvHost.
  {
    const QFont orig_font = QGuiApplication::font();
    const double base_pt = orig_font.pointSizeF();
    if (base_pt > 0.0) {
      QFont scaled_font = orig_font;
      scaled_font.setPointSizeF(base_pt * 1.5);
      QGuiApplication::setFont(scaled_font);
      spin(4);
      const hy::RawThemeSnapshot scaled_snap = mods.system_env().getTheme(kSurf);
      QGuiApplication::setFont(orig_font);
      spin(4);
      NV_CHECK(scaled_snap.fontScaleX1000 >= 1400u && scaled_snap.fontScaleX1000 <= 1600u);
    }
  }
#endif

  // 6. P0 #3 shutdown abort: closing `UiDispatchGate` wakes a blocked off-thread sync call with
  //    `NV_MOD_CANCELLED` without deadlocking when the Qt event loop is not running.
  {
    auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
    std::atomic<int32_t> abort_code{0};
    std::thread blocked([&]() {
      try {
        (void)nv::os_modules::run_sync_on_qt_main(gate, []() -> int { return 1; });
      } catch (const h::DirectError& e) {
        abort_code.store(e.code(), std::memory_order_release);
      }
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(15));
    gate->close();
    blocked.join();
    NV_CHECK(abort_code.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
    spin(4);
  }

  // 7. P1-1: Dropped queued Qt event (`QCoreApplication::removePostedEvents`) wakes a blocked
  //    off-thread `run_sync_on_qt_main()` caller with `NV_MOD_CANCELLED` WITHOUT `gate->close()`.
  {
    spin(4);  // flush any unrelated queued MetaCall events first
    auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
    std::atomic<bool> worker_done{false};
    std::atomic<int32_t> drop_code{0};
    std::atomic<bool> body_ran{false};
    std::thread blocked([&]() {
      try {
        (void)nv::os_modules::run_sync_on_qt_main(gate, [&]() -> int {
          body_ran.store(true, std::memory_order_release);
          return 42;
        });
      } catch (const h::DirectError& e) {
        drop_code.store(e.code(), std::memory_order_release);
      }
      worker_done.store(true, std::memory_order_release);
    });

    const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(2);
    while (!worker_done.load(std::memory_order_acquire) &&
           std::chrono::steady_clock::now() < deadline) {
      // Drop queued MetaCall events directly without running `processEvents()` or `gate->close()`.
      QCoreApplication::removePostedEvents(QCoreApplication::instance(), QEvent::MetaCall);
      std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    const bool woke_without_close = worker_done.load(std::memory_order_acquire);
    if (!woke_without_close) gate->close();
    blocked.join();
    NV_CHECK(woke_without_close);
    NV_CHECK(!gate->is_closed());
    NV_CHECK(!body_ran.load(std::memory_order_acquire));
    NV_CHECK(drop_code.load(std::memory_order_acquire) == NV_MOD_CANCELLED);
  }

#if !defined(__APPLE__) && !defined(_WIN32)
  // 8. P1-2: Closing `UiDispatchGate` BEFORE `~QtFilesystemHost()` (mirroring `unregister_all()`)
  //    still rejects and destroys open parentless `QFileDialog` instances cleanly under ASan.
  {
    auto gate = std::make_shared<nv::os_modules::UiDispatchGate>();
    QPointer<QFileDialog> observed_dialog;
    std::atomic<bool> late_callback{false};
    {
      nv::filesystem_qt::QtFilesystemHost transient_fs(nullptr, gate);
      hy::FilePickerOptions opts{};
      opts.title = "Closed-Gate Teardown Probe";
      transient_fs.pickFiles(
          kSurf, 8100u, opts, [&](int32_t, std::vector<std::string>) {
            late_callback.store(true, std::memory_order_release);
          });
      spin(2);
      for (QWidget* w : QApplication::topLevelWidgets()) {
        if (auto* dlg = qobject_cast<QFileDialog*>(w);
            dlg != nullptr && dlg->windowTitle() == QStringLiteral("Closed-Gate Teardown Probe")) {
          observed_dialog = dlg;
          break;
        }
      }
      NV_CHECK(observed_dialog != nullptr);
      gate->close();
    }
    spin(4);
    NV_CHECK(observed_dialog == nullptr);
    NV_CHECK(!late_callback.load(std::memory_order_acquire));
  }
#endif
}

void test_qt_secure_store_linking_and_haptics(NvQtDirectModules& mods) {
  // SecureStore key validation rejects empty and NUL keys on every OS.
  int32_t bad_key = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "user");
  } catch (const h::DirectError& e) {
    bad_key = e.code();
  }
  NV_CHECK(bad_key == NV_MOD_INVALID_ARG);

#if defined(__APPLE__)
  // Real macOS Keychain round-trip under ephemeral per-PID test service, always cleaned up.
  const std::string svc = "io.github.nativeview.qt.direct.test." + std::to_string(static_cast<long>(::getpid()));
  const std::string acct = "probe";
  const std::vector<uint8_t> secret = {'n', 'v', 'e', '-', '4', 'c', 0x00u, 0xFFu};
  struct KeychainCleanup {
    NvQtDirectModules::SecureStoreHost& ss;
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
    NV_CHECK(!mods.secure_store().get(kSurf, svc, acct).has_value());
    mods.secure_store().set(kSurf, svc, acct, secret);
    const auto got = mods.secure_store().get(kSurf, svc, acct);
    NV_CHECK(got.has_value() && *got == secret);
    NV_CHECK(mods.secure_store().delete_(kSurf, svc, acct));
    NV_CHECK(!mods.secure_store().delete_(kSurf, svc, acct));
    NV_CHECK(!mods.secure_store().get(kSurf, svc, acct).has_value());
  } catch (const h::DirectError& e) {
    // Headless locked CI keychains may return PermissionDenied/IoError; never crash.
    NV_CHECK(e.code() == NV_MOD_PERMISSION_DENIED || e.code() == NV_MOD_IO_ERROR);
  }

  // Real macOS `NSWorkspace` URL probe & `NSHapticFeedbackManager`.
  NV_CHECK(mods.linking().canOpenUrl(kSurf, "https://example.com"));
  NV_CHECK(!mods.linking().canOpenUrl(kSurf, "nv-bogus-scheme-4c-xyz://open"));
  mods.haptics().impact(kSurf, hy::ImpactStyle::Light);
  mods.haptics().notification(kSurf, hy::NotificationHaptic::Success);
  mods.haptics().selection(kSurf);
#else
  int32_t hap_st = 0;
  try {
    mods.haptics().selection(kSurf);
  } catch (const h::DirectError& e) {
    hap_st = e.code();
  }
  NV_CHECK(hap_st == NV_MOD_UNSUPPORTED);
#endif

  int32_t bad_url = 0;
  try {
    (void)mods.linking().canOpenUrl(kSurf, "bad-no-scheme");
  } catch (const h::DirectError& e) {
    bad_url = e.code();
  }
  NV_CHECK(bad_url == NV_MOD_INVALID_ARG);
}

void test_qt_direct_cdylib_retained_events_and_teardown() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NV_CHECK(api != nullptr);

  struct AppearanceRestore {
    QPalette original_palette = QGuiApplication::palette();
    ~AppearanceRestore() {
      QGuiApplication::setPalette(original_palette);
      if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
        hints->unsetColorScheme();
      }
    }
  } restore_appearance;

  QPalette initial_pal = QGuiApplication::palette();
  initial_pal.setColor(QPalette::Accent, QColor(0xAA, 0xBB, 0xCC, 0xFF));
  QGuiApplication::setPalette(initial_pal);
  if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
    hints->setColorScheme(Qt::ColorScheme::Light);
  }

  // Declared BEFORE `NvQtWidget` so the widget's `HostSession` tears down before unregister.
#if defined(__APPLE__)
  NvQtDirectModules mods(
      "io.github.nativeview.qt.direct.test." + std::to_string(static_cast<long>(::getpid())));
#else
  NvQtDirectModules mods;
#endif
  // Cold-start launch URL queued before registration: drained exactly once when the cdylib binds.
  NV_CHECK(mods.linking().deliver_incoming_url("nv://qt/startup") == NV_MOD_OK);
  NV_CHECK(mods.register_all(api, &nv_runtime_register_wire_bridge));

  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) != nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NvModSystemEnvHostOps)) != nullptr);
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

  test_qt_clipboard_leaf(mods.clipboard());
  test_qt_filesystem_and_cancel(mods.filesystem());
  test_qt_secure_store_linking_and_haptics(mods);

  // Single-sourced Direct-FFI + desktop-menu pack conformance (`[INV:host-conformance-single-source]`).
  {
#if defined(_WIN32)
    HWND pack_hwnd = ::CreateWindowExW(
        0, L"STATIC", L"", 0, 0, 0, 100, 100, HWND_MESSAGE, nullptr, ::GetModuleHandleW(nullptr), nullptr);
    NV_CHECK(pack_hwnd != nullptr);
    mods.desktop_menu().bind_window_hwnd(kSurf.surface_id, pack_hwnd);
#endif
    const auto direct_report = nv::host::pack_direct::run(
        "qt", api, kSurf, [&](uint32_t item_id) -> nv::host::pack_direct::MenuItemDump {
          auto& dm = mods.desktop_menu();
#if defined(__APPLE__)
          if (dm.item_handle(item_id) == nullptr) return {};
          return {true, dm.item_title(item_id), dm.item_enabled(item_id), dm.item_checked(item_id)};
#elif !defined(_WIN32)
          QAction* act = dm.action_for_item(item_id);
          return act ? nv::host::pack_direct::MenuItemDump{true, act->text().toStdString(), act->isEnabled(), act->isChecked()}
                     : nv::host::pack_direct::MenuItemDump{};
#else
          const auto spec = dm.find_window_item(kSurf.surface_id, item_id);
          return spec ? nv::host::pack_direct::MenuItemDump{true, spec->label, spec->enabled, spec->checked}
                      : nv::host::pack_direct::MenuItemDump{};
#endif
        });
    NV_CHECK(direct_report.print("qt (pack_direct)"));
#if defined(_WIN32)
    mods.desktop_menu().unbind_window_hwnd(kSurf.surface_id);
    if (pack_hwnd != nullptr) ::DestroyWindow(pack_hwnd);
#endif
  }

  test_qt_offthread_wire_bridge_and_shutdown(mods);

  {
    NvQtWidget widget(QtHostConfig{.surface_id = 42u, .width = 400.0f, .height = 240.0f});
    QtHost& host = widget.host();
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NV_CHECK(host.load_dylib(NV_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    spin(4);
    (void)host.pump();

    const std::string status0 = widget_text(widget, 3u);
    NV_CHECK(status0.find("fs=0;has_temp=1;") != std::string::npos);
    NV_CHECK(status0.find("thm=0;") != std::string::npos);
    NV_CHECK(status0.find("launch=nv://qt/startup;") != std::string::npos);

    constexpr uint32_t kUpdatedAccent = 0x123456FFu;
    const std::string expected_acc = "eacc=" + std::to_string(kUpdatedAccent) + ";";
#if defined(__APPLE__)
    // macOS routes SystemEnv directly to canonical `AppleSystemEnvHost`: push retained dark/accent
    // snapshot and prove it replays across a real Tier-2 `cdylib` hot reload!
    hy::RawThemeSnapshot dark_snap = mods.system_env().getTheme(kSurf);
    dark_snap.colorScheme = hy::RawColorScheme::Dark;
    dark_snap.accentRgba = kUpdatedAccent;
    NV_CHECK(mods.system_env().notifyThemeChanged(dark_snap) >= 0);
    const bool qpa_supports_dark_override = true;
#else
    // Live `QGuiApplication::setPalette` fires `QEvent::ApplicationPaletteChange` (works on every
    // QPA including `offscreen`) -> `QtSystemEnvHost` pushes retained `theme_changed`!
    // Also exercise `QStyleHints::setColorScheme(Dark)` when the active QPA supports overrides.
    QPalette updated_pal = QGuiApplication::palette();
    updated_pal.setColor(QPalette::Accent, QColor(0x12, 0x34, 0x56, 0xFF));
    QGuiApplication::setPalette(updated_pal);
    bool qpa_supports_dark_override = false;
    if (QStyleHints* hints = QGuiApplication::styleHints(); hints != nullptr) {
      hints->setColorScheme(Qt::ColorScheme::Dark);
      qpa_supports_dark_override = (hints->colorScheme() == Qt::ColorScheme::Dark);
    }
#endif
    spin(6);
    (void)host.pump();
    const std::string events1 = widget_text(widget, 4u);
    NV_CHECK(events1.find(expected_acc) != std::string::npos);
    if (qpa_supports_dark_override) {
      NV_CHECK(events1.find("es=2;") != std::string::npos);  // RawColorScheme::Dark == 2
    }

    // Retained snapshot replays automatically across a real Tier-2 `cdylib` hot reload!
    NV_CHECK(host.reload_dylib(NV_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    spin(6);
    (void)host.pump();
    const std::string events_after_reload = widget_text(widget, 4u);
    NV_CHECK(events_after_reload.find("tev=1;") != std::string::npos);
    NV_CHECK(events_after_reload.find(expected_acc) != std::string::npos);
    if (qpa_supports_dark_override) {
      NV_CHECK(events_after_reload.find("es=2;") != std::string::npos);
    }

    // Live `QEvent::FileOpen` routed through `QtLinkingHost` event filter -> `url_received`!
    QFileOpenEvent open_ev(QUrl(QStringLiteral("nv://qt/deeplink?ok=1")));
    QCoreApplication::sendEvent(QCoreApplication::instance(), &open_ev);
    spin(6);
    (void)host.pump();
    const std::string events_url = widget_text(widget, 4u);
    NV_CHECK(events_url.find("uev=1;url=nv://qt/deeplink?ok=1") != std::string::npos);

    // Press node 2 -> cdylib executes real `QClipboard` write + sync read + inline async read!
    NV_CHECK(host.simulate_press(2u));
    spin(6);
    (void)host.pump();
    const std::string status1 = widget_text(widget, 3u);
    NV_CHECK(status1.find("clip=0;has=1;ct=nv-direct-cdylib-probe") != std::string::npos);
    const std::string async1 = widget_text(widget, 5u);
    NV_CHECK(async1.find("ac=1;ast=0;at=nv-direct-cdylib-probe") != std::string::npos);

    mods.clipboard().clear(kSurf);
  }

  mods.unregister_all();
  NV_CHECK(api->get_host_ops(NV_MOD_CLIPBOARD_SERVICE_ID, NV_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NvModClipboardHostOps)) == nullptr);
  NV_CHECK(api->get_host_ops(NV_MOD_SYSTEM_ENV_SERVICE_ID, NV_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NvModSystemEnvHostOps)) == nullptr);
}

}  // namespace

void nv_test_qt_direct_modules() { test_qt_direct_cdylib_retained_events_and_teardown(); }
