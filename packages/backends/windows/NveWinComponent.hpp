// Header-only Windows `PaintComponent` + `NativeViewComponent` contracts (portable: zero Win32
// or Direct2D header includes).
#pragma once

#include <nve/host/component_registry.hpp>

struct ID2D1RenderTarget;
struct ID2D1DeviceContext;
struct ID2D1Factory;
struct ID2D1SolidColorBrush;

namespace nve::win {

/// Direct2D paint context handed to `WinPaintComponent::paint(...)` in DFS z-order.
struct WinPaintContext {
  ID2D1RenderTarget* rt = nullptr;
  ID2D1DeviceContext* dc = nullptr;
  ID2D1Factory* factory = nullptr;
  ID2D1SolidColorBrush* brush = nullptr;
};

using WinPaintComponent = host::PaintComponent<WinPaintContext>;

/// Native view handle and sync context for Windows `NativeViewComponent` plugins.
struct WinNativeViewHandle {
  void* hwnd = nullptr;
};

struct WinNativeSyncContext {
  void* parent_hwnd = nullptr;
};

using WinNativeViewComponent = host::NativeViewComponent<WinNativeViewHandle, WinNativeSyncContext>;
using WinComponentRegistry = host::ComponentRegistry<WinPaintContext, WinNativeViewHandle, WinNativeSyncContext>;

}  // namespace nve::win
