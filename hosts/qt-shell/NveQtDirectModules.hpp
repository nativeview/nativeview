// Thin Direct-First Hybrid FFI OS module lifecycle wiring for `hosts/qt-shell`.
// Zero platform capability logic lives here; implementations live in canonical per-OS leaves.
#pragma once

#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/os_modules/ui_dispatch_gate.hpp>
#include <qt/NveAppSceneQt.hpp>
#include <qt/NveLinkingQtFileOpen.hpp>
#include <QWidget>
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
#else
#include <nve/haptics/unsupported_haptics_host.hpp>
#if defined(_WIN32)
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

namespace nve::qt {

/// Owns the 8 Qt 6 Direct-FFI OS module hosts and their RAII `DirectHostRegistry` registrations.
/// Uses OS-native leaves on macOS (`AppleDesktopMenuHost`, …) and Windows (`WinDesktopMenuHost`, …),
/// and Linux/Qt leaves on Linux. Must outlive every `QtHost` / `HostSession`.
class NveQtDirectModules final {
 public:
  using AppSceneHost = nve::app_scene::QtAppSceneHost;
#if defined(__APPLE__)
  using ClipboardHost = nve::clipboard::apple::AppleClipboardHost; using DesktopMenuHost = nve::desktop_menu::AppleDesktopMenuHost;
  using FilesystemHost = nve::filesystem::apple::AppleFilesystemHost; using SecureStoreHost = nve::secure_store::apple::AppleSecureStoreHost;
  using LinkingHost = nve::linking::apple::AppleLinkingHost; using SystemEnvHost = nve::system_env::apple::AppleSystemEnvHost;
  using HapticsHost = nve::haptics::apple::AppleHapticsHost;
  explicit NveQtDirectModules(std::optional<std::string> pasteboard_name = std::nullopt)
      : clipboard_(std::move(pasteboard_name)), desktop_menu_(NveDirectEventSink{nullptr, nullptr}, true),
        app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#else
  using HapticsHost = nve::haptics::UnsupportedHapticsHost;
#if defined(_WIN32)
  using ClipboardHost = nve::clipboard_win::WinClipboardHost; using DesktopMenuHost = nve::desktop_menu::WinDesktopMenuHost;
  using FilesystemHost = nve::filesystem_win::WinFilesystemHost; using SecureStoreHost = nve::secure_store_win::WinSecureStoreHost;
  using LinkingHost = nve::linking_win::WinLinkingHost; using SystemEnvHost = nve::system_env_win::WinSystemEnvHost;
  NveQtDirectModules() : desktop_menu_(NveDirectEventSink{nullptr, nullptr}), app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#else
  using ClipboardHost = nve::clipboard_qt::QtClipboardHost; using DesktopMenuHost = nve::desktop_menu::QtDesktopMenuHost;
  using FilesystemHost = nve::filesystem_qt::QtFilesystemHost; using SecureStoreHost = nve::secure_store_linux::LinuxSecureStoreHost;
  using LinkingHost = nve::linking_linux::LinuxLinkingHost; using SystemEnvHost = nve::system_env_qt::QtSystemEnvHost;
  NveQtDirectModules() : clipboard_(dispatch_gate_), filesystem_(nullptr, dispatch_gate_), system_env_(dispatch_gate_),
      desktop_menu_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_), app_scene_(NveDirectEventSink{nullptr, nullptr}, dispatch_gate_) {}
#endif
#endif
  ~NveQtDirectModules() noexcept { unregister_all(); }
  NveQtDirectModules(const NveQtDirectModules&) = delete;
  NveQtDirectModules& operator=(const NveQtDirectModules&) = delete;

  bool register_all(const NveRuntimeApi* api, NveDirectRegisterWireBridgeFn wire_reg = nullptr) {
    if (api == nullptr || api->register_host_ops == nullptr) return false;
    dispatch_gate_->reopen();
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    linking_.set_event_sink(sink); file_open_bridge_.install(); system_env_.start_watching(sink);
    desktop_menu_.set_event_sink(sink); app_scene_.set_event_sink(sink);
    const auto reg = [&](auto& r) { return r.register_with(api->register_host_ops, api->unregister_host_ops, wire_reg) >= 0; };
    const bool ok = reg(clipboard_reg_) && reg(filesystem_reg_) && reg(secure_store_reg_) && reg(linking_reg_) &&
                    reg(system_env_reg_) && reg(haptics_reg_) && reg(desktop_menu_reg_) && reg(app_scene_reg_);
    if (!ok) unregister_all();
    return ok;
  }

  void unregister_all() noexcept {
    dispatch_gate_->close(); system_env_.stop_watching(); file_open_bridge_.remove();
    linking_.set_event_sink({nullptr, nullptr}); desktop_menu_.set_event_sink({nullptr, nullptr}); app_scene_.set_event_sink({nullptr, nullptr});
    app_scene_reg_.unregister(); desktop_menu_reg_.unregister(); haptics_reg_.unregister(); system_env_reg_.unregister();
    linking_reg_.unregister(); secure_store_reg_.unregister(); filesystem_reg_.unregister(); clipboard_reg_.unregister();
  }

  void attach_menu_window(uint32_t sid, QWidget* w, QMenuBar* bar = nullptr) noexcept {
#if defined(__APPLE__)
    (void)w; (void)bar; desktop_menu_.bind_window(sid, nullptr);
#elif defined(_WIN32)
    (void)bar; if (w != nullptr) desktop_menu_.bind_window_hwnd(sid, reinterpret_cast<HWND>(w->winId()));
#else
    desktop_menu_.attach_window(sid, w, bar);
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
  [[nodiscard]] ClipboardHost& clipboard() noexcept { return clipboard_; } [[nodiscard]] FilesystemHost& filesystem() noexcept { return filesystem_; }
  [[nodiscard]] SecureStoreHost& secure_store() noexcept { return secure_store_; } [[nodiscard]] LinkingHost& linking() noexcept { return linking_; }
  [[nodiscard]] SystemEnvHost& system_env() noexcept { return system_env_; } [[nodiscard]] HapticsHost& haptics() noexcept { return haptics_; }
  [[nodiscard]] DesktopMenuHost& desktop_menu() noexcept { return desktop_menu_; } [[nodiscard]] AppSceneHost& app_scene() noexcept { return app_scene_; }
  [[nodiscard]] std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate() const noexcept { return dispatch_gate_; }

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate_{std::make_shared<nve::os_modules::UiDispatchGate>()};
  ClipboardHost clipboard_; FilesystemHost filesystem_; SecureStoreHost secure_store_; LinkingHost linking_;
  nve::linking_qt::QtFileOpenBridge file_open_bridge_{linking_};
  SystemEnvHost system_env_; HapticsHost haptics_; DesktopMenuHost desktop_menu_; AppSceneHost app_scene_;
  hybrid::ClipboardHostRegistration clipboard_reg_{clipboard_}; hybrid::FilesystemHostRegistration filesystem_reg_{filesystem_};
  hybrid::SecureStoreHostRegistration secure_store_reg_{secure_store_}; hybrid::LinkingHostRegistration linking_reg_{linking_};
  hybrid::SystemEnvHostRegistration system_env_reg_{system_env_}; hybrid::HapticsHostRegistration haptics_reg_{haptics_};
  hybrid::DesktopMenuHostRegistration desktop_menu_reg_{desktop_menu_}; hybrid::AppSceneHostRegistration app_scene_reg_{app_scene_};
};

}  // namespace nve::qt
