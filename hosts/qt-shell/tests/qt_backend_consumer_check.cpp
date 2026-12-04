// Minimal consumer compile/link check: resolves real compiled `.o` symbols from `nve::backend_qt`
// (and `nve::backend_qt_quick` when available) with zero `nve::{svg,canvas}_cxx`.
#include "NveQtHost.hpp"
#include "NveQtPaint.hpp"
#include "NveQtWidget.hpp"
#include "NveQtWindowManager.hpp"
#if defined(NVE_QT_HAS_QUICK)
#include "NveQtQuickItem.hpp"
#endif

int main() {
  auto* volatile paint_fn = &nve::qt::paint_node;
  auto* volatile fg_fn = &nve::qt::paint_node_foreground;
  auto (nve::qt::QtHost::*volatile host_pump)() = &nve::qt::QtHost::pump;
  auto (nve::qt::NveQtWidget::*volatile widget_views)() const = &nve::qt::NveQtWidget::viewCount;
  auto volatile mgr_open = &nve::qt::NveQtWindowManager::openWindow;
  bool ok = paint_fn != nullptr && fg_fn != nullptr && host_pump != nullptr && widget_views != nullptr &&
            mgr_open != nullptr;
#if defined(NVE_QT_HAS_QUICK)
  auto* volatile reg_qml = &nve::qt::NveQtQuickItem::registerQmlType;
  auto (nve::qt::NveQtQuickItem::*volatile quick_nodes)() const = &nve::qt::NveQtQuickItem::nodeCount;
  ok = ok && reg_qml != nullptr && quick_nodes != nullptr;
#endif
  return ok ? 0 : 1;
}
