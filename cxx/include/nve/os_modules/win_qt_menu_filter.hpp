// Win32 native Qt event filter translating desktop-menu accelerators on bound Qt HWNDs.
// `WM_COMMAND`, context menus, tray callbacks, and `TaskbarCreated` are handled directly
// in-WndProc by `WinDesktopMenuHost` (`own_message_window = true` -> `SetWindowSubclass`).
#pragma once

#if defined(_WIN32)

#include <windows/NveDesktopMenuWin.hpp>

#include <QAbstractNativeEventFilter>
#include <QByteArray>
#include <QCoreApplication>

namespace nve::os_modules {

class WinQtMenuAccelFilter final : public QAbstractNativeEventFilter {
 public:
  explicit WinQtMenuAccelFilter(nve::desktop_menu::WinDesktopMenuHost& host) noexcept
      : host_(host) {}

  void install() noexcept {
    if (!installed_ && QCoreApplication::instance() != nullptr) {
      QCoreApplication::instance()->installNativeEventFilter(this);
      installed_ = true;
    }
  }

  void remove() noexcept {
    if (installed_) {
      if (QCoreApplication::instance() != nullptr) {
        QCoreApplication::instance()->removeNativeEventFilter(this);
      }
      installed_ = false;
    }
  }

  bool nativeEventFilter(const QByteArray& eventType, void* message, qintptr* result) override {
    if (message == nullptr || eventType != "windows_generic_MSG") return false;
    auto* msg = static_cast<MSG*>(message);
    if (msg->hwnd == nullptr) return false;
    if (msg->message == WM_KEYDOWN || msg->message == WM_SYSKEYDOWN) {
      HWND root = ::GetAncestor(msg->hwnd, GA_ROOT);
      if (root == nullptr) root = msg->hwnd;
      if (HACCEL accel = host_.accelerator_table_for_hwnd(root);
          accel != nullptr && ::TranslateAcceleratorW(root, accel, msg) != 0) {
        if (result != nullptr) *result = 0;
        return true;
      }
    }
    return false;
  }

 private:
  nve::desktop_menu::WinDesktopMenuHost& host_;
  bool installed_ = false;
};

}  // namespace nve::os_modules

#endif
