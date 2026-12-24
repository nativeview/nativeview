#pragma once

#include <nv/qt/host.hpp>

#include <QApplication>
#include <QCursor>
#include <QMenu>
#include <QMouseEvent>
#include <QPointer>

#include <functional>
#include <utility>

namespace nv::context_menu_qt {

/// Scrubs with the mouse button that opened `menu` and is still held. While a `QMenu` is up Qt
/// routes every mouse event to it (or its open submenu), and it highlights and triggers its own
/// actions on release; this filter only adds the floating accessories as targets.
class MenuScrub final : public QObject {
 public:
  /// `node_at`: the node under a global point right now (0: none). Owned by `menu`.
  MenuScrub(QMenu* menu, std::function<nv::qt::QtHost*()> host, std::function<uint32_t(QPoint)> node_at)
      : QObject(menu), host_(std::move(host)), node_at_(std::move(node_at)), buttons_(QGuiApplication::mouseButtons()) {
    if (buttons_ == Qt::NoButton) return;
    active_ = true;
    connect(menu, &QMenu::aboutToHide, this, &MenuScrub::cancel);
    qApp->installEventFilter(this);
    (void)send(NV_INTERACTION_EVENT_POINTER_DOWN, QCursor::pos(), 0u);
  }
  ~MenuScrub() override { cancel(); }

  void cancel() {
    if (end()) (void)send(NV_INTERACTION_EVENT_POINTER_CANCEL, QCursor::pos(), 0u);
  }

 protected:
  bool eventFilter(QObject* target, QEvent* event) override {
    if (!active_ || qobject_cast<QMenu*>(target) == nullptr) return false;
    switch (event->type()) {
      case QEvent::MouseMove: {
        auto* mouse = static_cast<QMouseEvent*>(event);
        if ((mouse->buttons() & buttons_) == Qt::NoButton) {  // the release never reached this app
          cancel();
          return false;
        }
        const QPoint at = mouse->globalPosition().toPoint();
        (void)send(NV_INTERACTION_EVENT_POINTER_MOVE, at, node_at_(at));
        return false;
      }
      case QEvent::MouseButtonPress:
        cancel();
        return false;
      case QEvent::MouseButtonRelease: {
        const QPoint at = static_cast<QMouseEvent*>(event)->globalPosition().toPoint();
        const uint32_t node = node_at_(at);
        // Ended first: the activation may close the menu, which cancels and deletes this.
        (void)end();
        const uint32_t outcome = send(NV_INTERACTION_EVENT_POINTER_UP, at, node);
        // The menu would take a release outside of it as its own dismissal.
        return (outcome & NV_POINTER_OUTCOME_PRESSED) != 0u;
      }
      default:
        return false;
    }
  }

 private:
  /// Stops listening; whether it was.
  bool end() {
    if (!std::exchange(active_, false)) return false;
    qApp->removeEventFilter(this);
    return true;
  }

  uint32_t send(NvInteractionEvent kind, QPoint at, uint32_t node) {
    nv::qt::QtHost* host = host_();
    if (host == nullptr) return 0u;
    return host->dispatch_pointer_scrub(kind, static_cast<float>(at.x()), static_cast<float>(at.y()), 1u,
                                        NV_POINTER_TYPE_MOUSE, node);
  }

  std::function<nv::qt::QtHost*()> host_;
  std::function<uint32_t(QPoint)> node_at_;
  Qt::MouseButtons buttons_;
  bool active_ = false;
};

}  // namespace nv::context_menu_qt
