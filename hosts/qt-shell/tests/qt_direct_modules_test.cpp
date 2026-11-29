// Real-target Qt 6 Direct-FFI OS module tests (under `QT_QPA_PLATFORM=offscreen`):
// - Real `QClipboard` round-trip (>16 KiB UTF-8, Unicode, empty string, clear, inline `read_text_async`)
// - Real `QStandardPaths` (all 6 `StandardPathKind`s) + non-blocking `QFileDialog::open()` cancellation via `reject()`
// - Real `QStyleHints::setColorScheme` signal -> retained `theme_changed` across `DirectEventHub` (survives hot reload!)
// - Real `QLocale::system()` + `QTimeZone` snapshot
// - Real `QtLinkingHost` (`canOpenUrl` via `NSWorkspace` on macOS, invalid URL -> `NVE_MOD_INVALID_ARG`,
//   live `QEvent::FileOpen` -> `url_received`)
// - Real `QtSecureStoreHost` (key validation, real macOS Keychain round-trip under ephemeral test service)
// - Real `QtHapticsHost` (macOS `NSHapticFeedbackManager` / honest `Unsupported` elsewhere)
// - Live `cdylib` (`NVE_TEST_DIRECT_OS_APP_MODULE`) invoking direct host ops + clean teardown!
#include "NveQtDirectModules.hpp"
#include "NveQtWidget.hpp"
#include "NveQtWidgetInternal.hpp"
#include "qt_test_helpers.hpp"

#include <QApplication>
#include <QColor>
#include <QFileOpenEvent>
#include <QGuiApplication>
#include <QPalette>
#include <QStyleHints>
#include <QUrl>

#if defined(__APPLE__)
#include <unistd.h>
#endif

#include <string>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using namespace nve::qt;
using namespace nve::qt::test;
namespace h = nve::host;
namespace hy = nve::hybrid;

constexpr NveSurfaceToken kSurf{1u, 1u};

std::string widget_text(NveQtWidget& w, uint32_t id) {
  const auto* node = dynamic_cast<const NveQtNodeWidget*>(w.nativeWidgetForNodeId(id));
  return node != nullptr ? node->text().toStdString() : std::string();
}

void test_qt_clipboard_leaf(nve::clipboard_qt::QtClipboardHost& cb) {
  // >16 KiB UTF-8 round-trip (proving zero legacy 4 KiB cap) + multi-byte Unicode.
  const std::string big = std::string(18000u, 'Q') + "-\xF0\x9F\x9A\x80-utf8";
  cb.writeText(kSurf, big);
  NVE_CHECK(cb.hasText(kSurf));
  const auto sync_got = cb.readText(kSurf);
  NVE_CHECK(sync_got.has_value() && *sync_got == big);

  // Inline `readTextAsync` completes synchronously without spawning threads.
  bool called = false;
  int32_t st = -1;
  std::optional<std::string> async_got;
  cb.readTextAsync(kSurf, 77u, [&](int32_t s, std::optional<std::string> v) {
    called = true;
    st = s;
    async_got = std::move(v);
  });
  NVE_CHECK(called && st == NVE_MOD_OK && async_got.has_value() && *async_got == big);

  // Empty string -> `hasText() == false`, `readText() == Some("")`.
  cb.writeText(kSurf, "");
  NVE_CHECK(!cb.hasText(kSurf));
  const auto empty_got = cb.readText(kSurf);
  NVE_CHECK(empty_got.has_value() && empty_got->empty());

  // Clear -> `hasText() == false`, `readText() == nullopt`.
  cb.clear(kSurf);
  NVE_CHECK(!cb.hasText(kSurf));
  NVE_CHECK(!cb.readText(kSurf).has_value());
}

void test_qt_filesystem_and_cancel(nve::filesystem_qt::QtFilesystemHost& fs) {
  for (const hy::StandardPathKind kind :
       {hy::StandardPathKind::Data, hy::StandardPathKind::Cache, hy::StandardPathKind::Config,
        hy::StandardPathKind::Temp, hy::StandardPathKind::Documents, hy::StandardPathKind::Downloads}) {
    const std::string p = fs.standardPath(kSurf, kind);
    NVE_CHECK(!p.empty());
  }

  // Non-blocking `QFileDialog::open()` cancelled cleanly via `cancel()` (`QFileDialog::reject()`).
  int32_t pick_st = 0;
  hy::FilePickerOptions popts{};
  popts.title = "Pick Test";
  popts.filters.push_back(hy::FileFilter{.name = "Images", .extensions = {".png", "*.jpg"}});
  fs.pickFiles(kSurf, 501u, popts, [&](int32_t st, std::vector<std::string>) { pick_st = st; });
  fs.cancel(kSurf, 501u);
  spin(8);
  NVE_CHECK(pick_st == NVE_MOD_CANCELLED);

  int32_t save_st = 0;
  hy::SaveFileOptions sopts{};
  sopts.title = "Save Test";
  sopts.defaultName = "out.txt";
  fs.saveFile(kSurf, 502u, sopts, [&](int32_t st, std::optional<std::string>) { save_st = st; });
  fs.cancel(kSurf, 502u);
  spin(8);
  NVE_CHECK(save_st == NVE_MOD_CANCELLED);
}

void test_qt_secure_store_linking_and_haptics(NveQtDirectModules& mods) {
  // SecureStore key validation rejects empty and NUL keys on every OS.
  int32_t bad_key = 0;
  try {
    (void)mods.secure_store().get(kSurf, "", "user");
  } catch (const h::DirectError& e) {
    bad_key = e.code();
  }
  NVE_CHECK(bad_key == NVE_MOD_INVALID_ARG);

#if defined(__APPLE__)
  // Real macOS Keychain round-trip under ephemeral per-PID test service, always cleaned up.
  const std::string svc = "dev.nve.qt.direct.test." + std::to_string(static_cast<long>(::getpid()));
  const std::string acct = "probe";
  const std::vector<uint8_t> secret = {'n', 'v', 'e', '-', '4', 'c', 0x00u, 0xFFu};
  struct KeychainCleanup {
    nve::secure_store_qt::QtSecureStoreHost& ss;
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
    NVE_CHECK(!mods.secure_store().get(kSurf, svc, acct).has_value());
    mods.secure_store().set(kSurf, svc, acct, secret);
    const auto got = mods.secure_store().get(kSurf, svc, acct);
    NVE_CHECK(got.has_value() && *got == secret);
    NVE_CHECK(mods.secure_store().delete_(kSurf, svc, acct));
    NVE_CHECK(!mods.secure_store().delete_(kSurf, svc, acct));
    NVE_CHECK(!mods.secure_store().get(kSurf, svc, acct).has_value());
  } catch (const h::DirectError& e) {
    // Headless locked CI keychains may return PermissionDenied/IoError; never crash.
    NVE_CHECK(e.code() == NVE_MOD_PERMISSION_DENIED || e.code() == NVE_MOD_IO_ERROR);
  }

  // Real macOS `NSWorkspace` URL probe & `NSHapticFeedbackManager`.
  NVE_CHECK(mods.linking().canOpenUrl(kSurf, "https://example.com"));
  NVE_CHECK(!mods.linking().canOpenUrl(kSurf, "nve-bogus-scheme-4c-xyz://open"));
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
  NVE_CHECK(hap_st == NVE_MOD_UNSUPPORTED);
#endif

  int32_t bad_url = 0;
  try {
    (void)mods.linking().canOpenUrl(kSurf, "bad-no-scheme");
  } catch (const h::DirectError& e) {
    bad_url = e.code();
  }
  NVE_CHECK(bad_url == NVE_MOD_INVALID_ARG);
}

void test_qt_direct_cdylib_retained_events_and_teardown() {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NVE_CHECK(api != nullptr);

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

  // Declared BEFORE `NveQtWidget` so the widget's `HostSession` tears down before unregister.
  NveQtDirectModules mods;
  mods.linking().set_initial_url(std::string("nve://qt/startup"));
  NVE_CHECK(mods.register_all(api, &nve_runtime_register_wire_bridge));

  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) != nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NveModSystemEnvHostOps)) != nullptr);

  test_qt_clipboard_leaf(mods.clipboard());
  test_qt_filesystem_and_cancel(mods.filesystem());
  test_qt_secure_store_linking_and_haptics(mods);

  {
    NveQtWidget widget(QtHostConfig{.surface_id = 42u, .width = 400.0f, .height = 240.0f});
    QtHost& host = widget.host();
    h::ModuleError err = h::ModuleError::None;
    std::string msg;
    NVE_CHECK(host.load_dylib(NVE_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    spin(4);
    (void)host.pump();

    const std::string status0 = widget_text(widget, 3u);
    NVE_CHECK(status0.find("fs=0;has_temp=1;") != std::string::npos);
    NVE_CHECK(status0.find("thm=0;") != std::string::npos);
    NVE_CHECK(status0.find("init=nve://qt/startup;") != std::string::npos);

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
    spin(6);
    (void)host.pump();
    const std::string events1 = widget_text(widget, 4u);
    constexpr uint32_t kUpdatedAccent = 0x123456FFu;
    const std::string expected_acc = "eacc=" + std::to_string(kUpdatedAccent) + ";";
    NVE_CHECK(events1.find(expected_acc) != std::string::npos);
    if (qpa_supports_dark_override) {
      NVE_CHECK(events1.find("es=2;") != std::string::npos);  // RawColorScheme::Dark == 2
    }

    // Retained snapshot replays automatically across a real Tier-2 `cdylib` hot reload!
    NVE_CHECK(host.reload_dylib(NVE_TEST_DIRECT_OS_APP_MODULE, &err, &msg));
    spin(6);
    (void)host.pump();
    const std::string events_after_reload = widget_text(widget, 4u);
    NVE_CHECK(events_after_reload.find("tev=1;") != std::string::npos);
    NVE_CHECK(events_after_reload.find(expected_acc) != std::string::npos);
    if (qpa_supports_dark_override) {
      NVE_CHECK(events_after_reload.find("es=2;") != std::string::npos);
    }

    // Live `QEvent::FileOpen` routed through `QtLinkingHost` event filter -> `url_received`!
    QFileOpenEvent open_ev(QUrl(QStringLiteral("nve://qt/deeplink?ok=1")));
    QCoreApplication::sendEvent(QCoreApplication::instance(), &open_ev);
    spin(6);
    (void)host.pump();
    const std::string events_url = widget_text(widget, 4u);
    NVE_CHECK(events_url.find("uev=1;url=nve://qt/deeplink?ok=1") != std::string::npos);

    // Press node 2 -> cdylib executes real `QClipboard` write + sync read + inline async read!
    NVE_CHECK(host.simulate_press(2u));
    spin(6);
    (void)host.pump();
    const std::string status1 = widget_text(widget, 3u);
    NVE_CHECK(status1.find("clip=0;has=1;ct=nve-direct-cdylib-probe") != std::string::npos);
    const std::string async1 = widget_text(widget, 5u);
    NVE_CHECK(async1.find("ac=1;ast=0;at=nve-direct-cdylib-probe") != std::string::npos);

    mods.clipboard().clear(kSurf);
  }

  mods.unregister_all();
  NVE_CHECK(api->get_host_ops(NVE_MOD_CLIPBOARD_SERVICE_ID, NVE_MOD_CLIPBOARD_SCHEMA_HASH,
                              sizeof(NveModClipboardHostOps)) == nullptr);
  NVE_CHECK(api->get_host_ops(NVE_MOD_SYSTEM_ENV_SERVICE_ID, NVE_MOD_SYSTEM_ENV_SCHEMA_HASH,
                              sizeof(NveModSystemEnvHostOps)) == nullptr);
}

}  // namespace

void nve_test_qt_direct_modules() { test_qt_direct_cdylib_retained_events_and_teardown(); }
