// Shared OS-unified Direct-FFI module bundle for Qt 6 hosts (macOS Apple leaves, Win32 leaves +
// `WinQtMenuAccelFilter`, Linux/Qt leaves) — zero `hosts/qt-shell` coupling.
#pragma once

#include <nve_host_modules.generated.h>
#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/host/launch_options.hpp>
#include <nve/os_modules/direct_module_bundle.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>
#include <qt/NveAppSceneQt.hpp>
#include <qt/NveLinkingQtFileOpen.hpp>

#include <QEvent>
#include <QGuiApplication>
#include <QObject>
#include <QWidget>
#include <QWindow>

#include <cstdint>
#include <iostream>
#include <memory>

#if defined(__APPLE__)
#include <apple/NveClipboardApple.h>
#include <apple/NveDesktopMenuApple.hpp>
#include <apple/NveFilesystemApple.h>
#include <apple/NveHapticsApple.h>
#include <apple/NveLinkingApple.h>
#include <apple/NveSecureStoreApple.h>
#include <apple/NveSystemEnvApple.h>
#include <optional>
#include <string>
#include <utility>

extern "C" void* nve_qt_apple_nswindow_from_winid(uintptr_t win_id) noexcept;
#else
#include <nve/haptics/unsupported_haptics_host.hpp>
#if defined(_WIN32)
#include <nve/os_modules/win_qt_menu_filter.hpp>
#include <windows/NveClipboardWin.hpp>
#include <windows/NveDesktopMenuWin.hpp>
#include <windows/NveFilesystemWin.hpp>
#include <windows/NveLinkingWin.hpp>
#include <windows/NveSecureStoreWin.hpp>
#include <windows/NveSystemEnvWin.hpp>
#else
#include <linux/NveLinkingLinux.hpp>
#include <linux/NveSecureStoreLinux.hpp>
#include <qt/NveClipboardQt.hpp>
#include <qt/NveDesktopMenuQt.hpp>
#include <qt/NveFilesystemQt.hpp>
#include <qt/NveSystemEnvQt.hpp>
#endif
#endif

class QMenuBar;

namespace nve::os_modules {

/// Owns the 8 Qt 6 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
class QtDirectModulesBundle {
 public:
  using AppSceneHost = nve::app_scene::QtAppSceneHost;
#if defined(__APPLE__)
  using ClipboardHost = nve::clipboard::apple::AppleClipboardHost;
  using DesktopMenuHost = nve::desktop_menu::AppleDesktopMenuHost;
  using FilesystemHost = nve::filesystem::apple::AppleFilesystemHost;
  using SecureStoreHost = nve::secure_store::apple::AppleSecureStoreHost;
  using LinkingHost = nve::linking::apple::AppleLinkingHost;
  using SystemEnvHost = nve::system_env::apple::AppleSystemEnvHost;
  using HapticsHost = nve::haptics::apple::AppleHapticsHost;

  explicit QtDirectModulesBundle(std::optional<std::string> pasteboard_name = std::nullopt)
      : clipboard_(std::move(pasteboard_name)),
        desktop_menu_(NveDirectEventSink{nullptr, nullptr}, true),
        app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#else
  using HapticsHost = nve::haptics::UnsupportedHapticsHost;
#if defined(_WIN32)
  using ClipboardHost = nve::clipboard_win::WinClipboardHost;
  using DesktopMenuHost = nve::desktop_menu::WinDesktopMenuHost;
  using FilesystemHost = nve::filesystem_win::WinFilesystemHost;
  using SecureStoreHost = nve::secure_store_win::WinSecureStoreHost;
  using LinkingHost = nve::linking_win::WinLinkingHost;
  using SystemEnvHost = nve::system_env_win::WinSystemEnvHost;

  QtDirectModulesBundle()
      : desktop_menu_(NveDirectEventSink{nullptr, nullptr}, /*own_message_window=*/true),
        app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_),
        win_accel_filter_(desktop_menu_) {}
#else
  using ClipboardHost = nve::clipboard_qt::QtClipboardHost;
  using DesktopMenuHost = nve::desktop_menu::QtDesktopMenuHost;
  using FilesystemHost = nve::filesystem_qt::QtFilesystemHost;
  using SecureStoreHost = nve::secure_store_linux::LinuxSecureStoreHost;
  using LinkingHost = nve::linking_linux::LinuxLinkingHost;
  using SystemEnvHost = nve::system_env_qt::QtSystemEnvHost;

  QtDirectModulesBundle()
      : clipboard_(dispatch_gate_),
        filesystem_(nullptr, dispatch_gate_),
        system_env_(dispatch_gate_),
        desktop_menu_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_),
        app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#endif
#endif

  ~QtDirectModulesBundle() noexcept { unregister_all(); }
  QtDirectModulesBundle(const QtDirectModulesBundle&) = delete;
  QtDirectModulesBundle& operator=(const QtDirectModulesBundle&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink);
    file_open_bridge_.install();
    system_env_.start_watching(sink);
    desktop_menu_.set_event_sink(sink);
    app_scene_.set_event_sink(sink);
    optional_modules_.set_event_sink(sink);
#if defined(_WIN32)
    win_accel_filter_.install();
#endif
    const bool ok = register_direct_module_regs(
        api, wire_reg, clipboard_reg_, filesystem_reg_, secure_store_reg_, linking_reg_,
        system_env_reg_, haptics_reg_, desktop_menu_reg_, app_scene_reg_, optional_modules_);
    if (!ok) {
      unregister_all();
      return false;
    }
    optional_modules_.activate_sinks(sink);
    return true;
  }

  void unregister_all() noexcept {
    dispatch_gate_->close();
#if defined(_WIN32)
    win_accel_filter_.remove();
#endif
    system_env_.stop_watching();
    file_open_bridge_.remove();
    linking_.set_event_sink({nullptr, nullptr});
    desktop_menu_.set_event_sink({nullptr, nullptr});
    app_scene_.set_event_sink({nullptr, nullptr});
    optional_modules_.set_event_sink({nullptr, nullptr});
    unregister_direct_module_regs(
        optional_modules_, app_scene_reg_, desktop_menu_reg_, haptics_reg_, system_env_reg_,
        linking_reg_, secure_store_reg_, filesystem_reg_, clipboard_reg_);
  }

  void attach_menu_window(uint32_t sid, QWidget* w, QMenuBar* bar = nullptr) noexcept {
#if defined(__APPLE__)
    void* ns_win = nullptr;
    if (w != nullptr && QGuiApplication::platformName() == QStringLiteral("cocoa")) {
      ns_win = nve_qt_apple_nswindow_from_winid(static_cast<uintptr_t>(w->winId()));
    }
    (void)bar;
    desktop_menu_.bind_window(sid, ns_win);
#elif defined(_WIN32)
    (void)bar;
    if (w != nullptr && QGuiApplication::platformName() == QStringLiteral("windows")) {
      HWND hwnd = reinterpret_cast<HWND>(w->winId());
      if (hwnd != nullptr && ::IsWindow(hwnd)) desktop_menu_.bind_window_hwnd(sid, hwnd);
    }
#else
    desktop_menu_.attach_window(sid, w, bar);
#endif
  }

  void attach_menu_qwindow(uint32_t sid, QWindow* qw) noexcept {
#if defined(__APPLE__)
    void* ns_win = nullptr;
    if (qw != nullptr && QGuiApplication::platformName() == QStringLiteral("cocoa")) {
      ns_win = nve_qt_apple_nswindow_from_winid(static_cast<uintptr_t>(qw->winId()));
    }
    desktop_menu_.bind_window(sid, ns_win);
#elif defined(_WIN32)
    if (qw != nullptr && QGuiApplication::platformName() == QStringLiteral("windows")) {
      HWND hwnd = reinterpret_cast<HWND>(qw->winId());
      if (hwnd != nullptr && ::IsWindow(hwnd)) desktop_menu_.bind_window_hwnd(sid, hwnd);
    }
#else
    (void)sid;
    (void)qw;
#endif
  }

  void detach_menu_window(uint32_t sid) noexcept {
#if defined(__APPLE__)
    desktop_menu_.unbind_window(sid);
#elif defined(_WIN32)
    desktop_menu_.unbind_window_hwnd(sid);
#else
    desktop_menu_.detach_window(sid);
#endif
  }

#if !defined(__APPLE__) && !defined(_WIN32)
  void set_parent_widget(QWidget* parent) noexcept { filesystem_.set_parent_widget(parent); }
#else
  void set_parent_widget(QWidget*) noexcept {}
#endif

  [[nodiscard]] ClipboardHost& clipboard() noexcept { return clipboard_; }
  [[nodiscard]] FilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] SecureStoreHost& secure_store() noexcept { return secure_store_; }
  [[nodiscard]] LinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] SystemEnvHost& system_env() noexcept { return system_env_; }
  [[nodiscard]] HapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] DesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; }
  [[nodiscard]] AppSceneHost& app_scene() noexcept { return app_scene_; }
  [[nodiscard]] std::shared_ptr<UiDispatchGate> dispatch_gate() const noexcept {
    return dispatch_gate_;
  }

 private:
  std::shared_ptr<UiDispatchGate> dispatch_gate_{std::make_shared<UiDispatchGate>()};
  ClipboardHost clipboard_;
  FilesystemHost filesystem_;
  SecureStoreHost secure_store_;
  LinkingHost linking_;
  nve::linking_qt::QtFileOpenBridge file_open_bridge_{linking_};
  SystemEnvHost system_env_;
  HapticsHost haptics_;
  DesktopMenuHost desktop_menu_;
  AppSceneHost app_scene_;
#if defined(_WIN32)
  WinQtMenuAccelFilter win_accel_filter_;
#endif
  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_};
  hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_};
  hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_};
  hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_};
  hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
  nve::host_modules::OptionalDirectModules optional_modules_{};
};

/// Safe Qt state persister looking up Surface 1 dynamically through `Wm` so closing Surface 1 or
/// `closeAllWindows()` before shutdown can never dangle a freed `QtHost&`.
template <class Wm>
class QtStatePersister final : public QObject {
 public:
  QtStatePersister(Wm& wm, const nve::host::LaunchOptions& options)
      : wm_(wm), options_(options) {}

  void persist(const char* trigger) {
    auto* host = wm_.hostForSurface(1u);
    if (options_.no_state || options_.state_path.empty() || host == nullptr || host->is_paired()) {
      return;
    }
    if (host->save_state(options_.state_path, options_.schema_version)) {
      saved_ = true;
      std::cerr << "[nve-qt-shell] saved app state to " << options_.state_path
                << " (" << trigger << ")\n";
    }
  }

  void persistUnlessSaved(const char* trigger) {
    if (!saved_) persist(trigger);
  }

  [[nodiscard]] bool saved() const noexcept { return saved_; }

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr && event->type() == QEvent::Close) persist("window-close");
    return QObject::eventFilter(watched, event);
  }

 private:
  Wm& wm_;
  const nve::host::LaunchOptions& options_;
  bool saved_ = false;
};

}  // namespace nve::os_modules
