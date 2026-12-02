// Resolves an AppKit `NSWindow*` from a Qt `WId` (`NSView*`) on macOS for `AppleDesktopMenuHost`.
#import <AppKit/AppKit.h>

#include <cstdint>

extern "C" void* nve_qt_apple_nswindow_from_winid(uintptr_t win_id) noexcept {
  if (win_id == 0u) return nullptr;
  id obj = (__bridge id)reinterpret_cast<void*>(win_id);
  if ([obj isKindOfClass:[NSView class]]) {
    return (__bridge void*)((NSView*)obj).window;
  }
  if ([obj isKindOfClass:[NSWindow class]]) {
    return (__bridge void*)obj;
  }
  return nullptr;
}
