// Minimal consumer compile/link check: resolves real compiled `.o` symbols from `nv::backend_qt`
// (and `nv::backend_qt_quick` when available) with zero `nv::{svg,canvas}_cxx`.
#include <nv/qt/host.hpp>
#include <nv/qt/paint.hpp>
#include <nv/qt/widget.hpp>
#include <nv/qt/window_manager.hpp>
#if defined(NV_QT_HAS_QUICK)
#include <nv/qt/quick_item.hpp>
#endif

int main() {
  auto* volatile paint_fn = &nv::qt::paint_node;
  auto* volatile fg_fn = &nv::qt::paint_node_foreground;
  auto (nv::qt::QtHost::*volatile host_pump)() = &nv::qt::QtHost::pump;
  auto (nv::qt::NvQtWidget::*volatile widget_views)() const = &nv::qt::NvQtWidget::viewCount;
  auto volatile mgr_open = &nv::qt::NvQtWindowManager::openWindow;
  bool ok = paint_fn != nullptr && fg_fn != nullptr && host_pump != nullptr && widget_views != nullptr &&
            mgr_open != nullptr;
#if defined(NV_QT_HAS_QUICK)
  auto* volatile reg_qml = &nv::qt::NvQtQuickItem::registerQmlType;
  auto (nv::qt::NvQtQuickItem::*volatile quick_nodes)() const = &nv::qt::NvQtQuickItem::nodeCount;
  ok = ok && reg_qml != nullptr && quick_nodes != nullptr;
#endif
  return ok ? 0 : 1;
}
