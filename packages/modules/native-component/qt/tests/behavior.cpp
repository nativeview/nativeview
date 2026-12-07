// Live Qt 6 host verification of `nv::native_component_qt` (Widgets + Quick when enabled):
// real `QApplication` (`QT_QPA_PLATFORM=offscreen`), `QWidget*` & `QQuickItem*` factories,
// child container mounting, `QLabel` / `QQuickPaintedItem` placeholders, custom event dispatch
// back to `ScriptedApp`, rename remounting, late registration, and unmount release.
#include <nv/native_component/qt/core.hpp>
#include <nv/native_component/testing/host_suite.hpp>
#include <nv/qt/widget.hpp>

#if defined(NV_QT_HAS_QUICK)
#include <nv/qt/quick_item.hpp>
#include <QQuickWindow>
#endif

#include <QApplication>
#include <QCoreApplication>
#include <QEventLoop>
#include <QLabel>
#include <QWidget>

#include <cstdio>
#include <memory>
#include <string>
#include <string_view>

namespace {

namespace nc = nv::native_component;
namespace nct = nv::native_component::testing;

void spin_qt(int rounds = 6) {
  for (int i = 0; i < rounds; ++i) {
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents);
  }
}

struct QtWidgetOps {
  bool with_container = false;

  QWidget* create_view(QWidget*, QWidget*& out_container) const {
    auto* root = new QWidget();
    if (with_container) {
      out_container = new QWidget(root);
    }
    return root;
  }
};

struct QtWidgetDriver {
  using Handle = QWidget*;
  using Parent = QWidget*;

  nv::qt::NvQtWidget widget;

  QtWidgetDriver() {
    NV_NC_CHECK(widget.host().register_component(nv::native_component_qt::make_widget_native_component()));
  }

  nc::Registry<QWidget*, QWidget*>& registry() { return nv::native_component_qt::widget_registry(); }

  std::shared_ptr<nct::SpyFactory<QWidget*, QWidget*, QtWidgetOps>> make_factory(bool with_child_container) {
    return std::make_shared<nct::SpyFactory<QWidget*, QWidget*, QtWidgetOps>>(QtWidgetOps{with_child_container});
  }

  bool attach(nv::host::testing::ScriptedApp&) {
    return widget.host().attach_interface(&nv::host::testing::ScriptedApp::get_interface);
  }

  void flush() {
    (void)widget.host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(widget.host().surface_id()));
    (void)widget.host().pump();
    spin_qt();
  }

  QWidget* view_of(uint32_t node_id) const { return widget.nativeWidgetForNodeId(node_id); }

  bool supports_child_container() const noexcept { return true; }

  bool child_is_in_container(uint32_t child_id, QWidget* container) const {
    QWidget* child = widget.nativeWidgetForNodeId(child_id);
    return child != nullptr && container != nullptr && child->parentWidget() == container;
  }

  bool is_placeholder(uint32_t node_id, std::string_view expected_label) const {
    auto* lbl = qobject_cast<QLabel*>(widget.nativeWidgetForNodeId(node_id));
    if (lbl == nullptr) return false;
    return lbl->text().toStdString() == expected_label;
  }
};

#if defined(NV_QT_HAS_QUICK)
struct QtQuickOps {
  QQuickItem* create_view(QQuickItem*, QQuickItem*&) const { return new QQuickItem(); }
};

struct QtQuickDriver {
  using Handle = QQuickItem*;
  using Parent = QQuickItem*;

  QQuickWindow window;
  nv::qt::NvQtQuickItem* item = new nv::qt::NvQtQuickItem(window.contentItem());

  QtQuickDriver() {
    window.resize(320, 240);
    item->setSize(QSizeF(320, 240));
    window.show();
    spin_qt();
    NV_NC_CHECK(item->registerNativeViewComponent(nv::native_component_qt::make_quick_native_component()));
  }

  ~QtQuickDriver() {
    window.hide();
    spin_qt();
  }

  nc::Registry<QQuickItem*, QQuickItem*>& registry() { return nv::native_component_qt::quick_registry(); }

  std::shared_ptr<nct::SpyFactory<QQuickItem*, QQuickItem*, QtQuickOps>> make_factory(bool) {
    return std::make_shared<nct::SpyFactory<QQuickItem*, QQuickItem*, QtQuickOps>>();
  }

  bool attach(nv::host::testing::ScriptedApp&) {
    const bool ok = item->host().attach_interface(&nv::host::testing::ScriptedApp::get_interface);
    spin_qt();
    return ok;
  }

  void flush() {
    (void)item->host().session().dispatch(nv::host::testing::ScriptedApp::flush_event(item->host().surface_id()));
    (void)item->host().pump();
    spin_qt();
  }

  QQuickItem* view_of(uint32_t) const { return nullptr; }

  bool supports_child_container() const noexcept { return false; }

  bool child_is_in_container(uint32_t, QQuickItem*) const { return false; }

  bool is_placeholder(uint32_t node_id, std::string_view) const {
    // Quick mounts placeholder `QQuickPaintedItem` as a direct child of `NvQtQuickItem` at the node's rect.
    const QRectF r = item->nodeRect(node_id);
    if (r.isEmpty()) return false;
    for (QQuickItem* child : item->childItems()) {
      if (child != nullptr && child->size() == r.size() && child->position() == r.topLeft()) return true;
    }
    return false;
  }
};
#endif

}  // namespace

int main(int argc, char** argv) {
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qputenv("QT_QUICK_BACKEND", "software");
  QApplication app(argc, argv);
  {
    QtWidgetDriver widgets;
    nct::run_host_suite(widgets, "qt_widgets");
  }
  spin_qt();
#if defined(NV_QT_HAS_QUICK)
  {
    QtQuickDriver quick;
    nct::run_host_suite(quick, "qt_quick");
  }
  spin_qt();
#endif
  std::puts("qt_native_component_test: ok");
  return 0;
}
