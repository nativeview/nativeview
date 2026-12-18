// `QtSessionViewComponent<Traits>`: `nv::host::SessionViewComponent` on Qt 6 Widgets, whose
// per-node container is a margin-free `QVBoxLayout` box the session's widget is inserted into.
// `Traits` derives from `QtSessionViewContainer` and adds the module part (registry, row,
// attach / detach; see `nv/host/session_view.hpp`).
#pragma once

#include <nv/host/session_view.hpp>
#include <nv/qt/component.hpp>

#include <QPointer>
#include <QVBoxLayout>
#include <QWidget>

namespace nv::qt {

struct QtSessionViewContainer {
  using View = QPointer<QWidget>;

  static QWidget* mount(View& view) {
    auto* box = new QWidget();
    auto* layout = new QVBoxLayout(box);
    layout->setContentsMargins(0, 0, 0, 0);
    layout->setSpacing(0);
    view = box;
    return box;
  }
  [[nodiscard]] static QWidget* get(const View& view) noexcept { return view.data(); }
  static void release(View& view) noexcept { view.clear(); }
  template <class Row>
  static void apply_row(QWidget*, const Row&) noexcept {}
};

template <class Traits>
using QtSessionViewComponent = host::SessionViewComponent<QWidget*, QtWidgetSyncContext, Traits>;

}  // namespace nv::qt
