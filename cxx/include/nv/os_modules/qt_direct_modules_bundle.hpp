// Shared OS-unified Direct-FFI module bundle for Qt 6 hosts (macOS Apple leaves, Win32 leaves +
// `WinQtMenuAccelFilter`, Linux/Qt leaves) — zero `hosts/qt-shell` coupling.
#pragma once

#include <nv_host_modules.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>
#include <nv/app_scene/qt/host.hpp>
#include <nv/linking/qt/file_open.hpp>

#include <QGuiApplication>
#include <QWidget>
#include <QWindow>

#include <cstdint>
#include <memory>

#if defined(__APPLE__)
#include <nv/clipboard/apple/host.h>
#include <nv/desktop_menu/apple/host.hpp>
#include <nv/filesystem/apple/host.h>
#include <nv/haptics/apple/host.h>
#include <nv/linking/apple/host.h>
#include <nv/secure_store/apple/host.h>
#include <nv/system_env/apple/host.h>
#include <optional>
#include <string>
#include <utility>

extern "C" void* nv_qt_apple_nswindow_from_winid(uintptr_t win_id) noexcept;
#else
#include <nv/haptics/unsupported_haptics_host.hpp>
#if defined(_WIN32)
#include <nv/os_modules/win_qt_menu_filter.hpp>
#include <nv/clipboard/windows/host.hpp>
#include <nv/desktop_menu/windows/host.hpp>
#include <nv/filesystem/windows/host.hpp>
#include <nv/linking/windows/host.hpp>
#include <nv/secure_store/windows/host.hpp>
#include <nv/system_env/windows/host.hpp>
#else
#include <nv/linking/linux/host.hpp>
#include <nv/secure_store/linux/host.hpp>
#include <nv/clipboard/qt/host.hpp>
#include <nv/desktop_menu/qt/host.hpp>
#include <nv/filesystem/qt/host.hpp>
#include <nv/system_env/qt/host.hpp>
#endif
#endif

class QMenuBar;

namespace nv::os_modules {

/// Owns the 8 Qt 6 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
class QtDirectModulesBundle {
 public:
  using AppSceneHost = nv::app_scene::QtAppSceneHost;
#if defined(__APPLE__)
  using ClipboardHost = nv::clipboard::apple::AppleClipboardHost;
  using DesktopMenuHost = nv::desktop_menu::AppleDesktopMenuHost;
  using FilesystemHost = nv::filesystem::apple::AppleFilesystemHost;
  using SecureStoreHost = nv::secure_store::apple::AppleSecureStoreHost;
  using LinkingHost = nv::linking::apple::AppleLinkingHost;
  using SystemEnvHost = nv::system_env::apple::AppleSystemEnvHost;
  using HapticsHost = nv::haptics::apple::AppleHapticsHost;

  explicit QtDirectModulesBundle(std::optional<std::string> pasteboard_name = std::nullopt)
      : clipboard_(std::move(pasteboard_name)),
        desktop_menu_(NvDirectEventSink{nullptr, nullptr}, true),
        app_scene_(NvDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#else
  using HapticsHost = nv::haptics::UnsupportedHapticsHost;
#if defined(_WIN32)
  using ClipboardHost = nv::clipboard_win::WinClipboardHost;
  using DesktopMenuHost = nv::desktop_menu::WinDesktopMenuHost;
  using FilesystemHost = nv::filesystem_win::WinFilesystemHost;
  using SecureStoreHost = nv::secure_store_win::WinSecureStoreHost;
  using LinkingHost = nv::linking_win::WinLinkingHost;
  using SystemEnvHost = nv::system_env_win::WinSystemEnvHost;

  QtDirectModulesBundle()
      : desktop_menu_(NvDirectEventSink{nullptr, nullptr}, /*own_message_window=*/true),
        app_scene_(NvDirectEventSink{nullptr, nullptr}, dispatch_gate_),
        win_accel_filter_(desktop_menu_) {}
#else
  using ClipboardHost = nv::clipboard_qt::QtClipboardHost;
  using DesktopMenuHost = nv::desktop_menu::QtDesktopMenuHost;
  using FilesystemHost = nv::filesystem_qt::QtFilesystemHost;
  using SecureStoreHost = nv::secure_store_linux::LinuxSecureStoreHost;
  using LinkingHost = nv::linking_linux::LinuxLinkingHost;
  using SystemEnvHost = nv::system_env_qt::QtSystemEnvHost;

  QtDirectModulesBundle()
      : clipboard_(dispatch_gate_),
        filesystem_(nullptr, dispatch_gate_),
        system_env_(dispatch_gate_),
        desktop_menu_(NvDirectEventSink{nullptr, nullptr}, dispatch_gate_),
        app_scene_(NvDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#endif
#endif

  ~QtDirectModulesBundle() noexcept { unregister_all(); }
  QtDirectModulesBundle(const QtDirectModulesBundle&) = delete;
  QtDirectModulesBundle& operator=(const QtDirectModulesBundle&) = delete;

  bool register_all(const NvRuntimeApi* api, NvDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NvDirectEventSink sink{nullptr, api->direct_event_emit};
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
      ns_win = nv_qt_apple_nswindow_from_winid(static_cast<uintptr_t>(w->winId()));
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
      ns_win = nv_qt_apple_nswindow_from_winid(static_cast<uintptr_t>(qw->winId()));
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
  [[nodiscard]] nv::host_modules::OptionalDirectModules& optional_modules() noexcept {
    return optional_modules_;
  }
  [[nodiscard]] std::shared_ptr<UiDispatchGate> dispatch_gate() const noexcept {
    return dispatch_gate_;
  }

 private:
  std::shared_ptr<UiDispatchGate> dispatch_gate_{std::make_shared<UiDispatchGate>()};
  ClipboardHost clipboard_;
  FilesystemHost filesystem_;
  SecureStoreHost secure_store_;
  LinkingHost linking_;
  nv::linking_qt::QtFileOpenBridge file_open_bridge_{linking_};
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
  nv::host_modules::OptionalDirectModules optional_modules_{};
};

}  // namespace nv::os_modules
