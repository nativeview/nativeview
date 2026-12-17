// Qt 6 backend component contracts (`PaintComponent` shared by Widgets + Quick, plus
// `NativeViewComponent` for Widgets and Quick), zero module deps.
#pragma once

#include <nv/host/component_registry.hpp>

#include <vector>

class QPainter;
class QQuickItem;
class QWidget;

namespace nv::qt {

class QtHost;

/// Shared `QPainter` target handed to `QtPaintComponent::paint` by both Qt Widgets and Qt Quick.
struct QtPaintContext {
  QPainter* painter = nullptr;
};
struct QtPaintComponent : host::PaintComponent<QtPaintContext> { virtual void attach_host(QtHost*) noexcept {} };
using QtPaintRegistry = host::ComponentRegistry<QtPaintContext, void*, void*>;

struct QtWidgetSyncContext {
  QWidget* root_widget = nullptr;
  QtHost* host = nullptr;
};
using QtWidgetNativeViewComponent = host::NativeViewComponent<QWidget*, QtWidgetSyncContext>;

struct QtQuickSyncContext {
  QQuickItem* root_item = nullptr;
  QtHost* host = nullptr;
};
using QtQuickNativeViewComponent = host::NativeViewComponent<QQuickItem*, QtQuickSyncContext>;

/// Combined Widgets + Quick `NativeViewComponent` plugin pair registered via `QtHost::register_component`.
struct QtNativeComponentBundle {
  std::unique_ptr<QtWidgetNativeViewComponent> widget;
  std::unique_ptr<QtQuickNativeViewComponent> quick;
};

/// Shared zero-overhead component-batch adapter hooks reused by both `NvQtWidget` and `NvQtQuickItem`.
template <class Derived, class ImplT, class ViewT, class NativePtr, class SyncCtx>
struct QtBatchAdapterBase : host::ComponentBatchAdapterBase<Derived, ViewT*, NativePtr, SyncCtx> {
  ImplT* host = nullptr;
  explicit QtBatchAdapterBase(ImplT* h = nullptr) noexcept : host(h) {}
  auto& paint_registry() const noexcept { return host->paint_components(); }
  auto& native_registry() const noexcept { return host->native_components_; }
  const host::RuntimeSceneGuard* active_scene() const noexcept { return host->active_scene(); }
  void invalidate_paint_node(uint32_t nid) noexcept { host->invalidate_node_paint(nid); }
  void release_unmounted(NativePtr& handle) noexcept {
    if (handle != nullptr) {
      if (host->tearing_down_) delete handle; else handle->deleteLater();
      handle = nullptr;
    }
  }
};

template <class ImplT, class Comp>
inline bool register_qt_native_component(ImplT& impl, std::unique_ptr<Comp> component) {
  if (!impl.native_components_.register_native(std::move(component), &impl.leaf_measurers(), impl.runtime_session())) {
    return false;
  }
  impl.tree_.force_resync();
  impl.push_host_environment();
  return true;
}

}  // namespace nv::qt
