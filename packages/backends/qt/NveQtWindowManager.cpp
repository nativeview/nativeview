#include "NveQtWindowManager.hpp"

#include <utility>

namespace nve::qt {

NveQtWindowManager::NveQtWindowManager(QObject* parent) : QObject(parent) {}

NveQtWindowManager::~NveQtWindowManager() {
  closeAllWindows();
}

NveQtWidget* NveQtWindowManager::openWindow(
    const QtWindowSpec& spec, bool showWindowNow, bool syncWm) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 ||
      entries_.contains(spec.surface_id)) {
    return nullptr;
  }
  QPointer<NveQtWidget> parentWidget;
  QPointer<QWindow> parentQuick;
  if (spec.parent_surface_id != 0u) {
    auto pit = entries_.find(spec.parent_surface_id);
    if (pit == entries_.end()) return nullptr;
    parentWidget = pit->second.widget;
    parentQuick = pit->second.quick_window;
  }
  if (syncWm) {
    const NveWmOpenDesc desc = buildOpenDesc(spec, wm_.primary_window() == 0u);
    if (wm_.open_window(spec.surface_id, desc, spec.title.toStdString()) != NVE_WM_OK) {
      return nullptr;
    }
    wm_.drain_discard();
  }

  // Top-level windows are owned exclusively by `entries_` (never pass `parentWidget` as QObject
  // parent, which would double-free when closing parent before child).
  auto* widget = new NveQtWidget(
      QtHostConfig{
          spec.surface_id,
          static_cast<float>(spec.width),
          static_cast<float>(spec.height),
      },
      nullptr);
  if (host_initializer_) host_initializer_(widget->host());
  Qt::WindowFlags flags = spec.borderless_flyout
                              ? (Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint)
                              : (spec.always_on_top ? (Qt::Window | Qt::WindowStaysOnTopHint)
                                                    : Qt::Window);
  if (spec.borderless_flyout) widget->setAttribute(Qt::WA_TranslucentBackground, true);
  widget->setWindowFlags(flags);
  if (parentWidget != nullptr) {
    (void)parentWidget->winId();
    (void)widget->winId();
    if (widget->windowHandle() != nullptr && parentWidget->windowHandle() != nullptr) {
      widget->windowHandle()->setTransientParent(parentWidget->windowHandle());
    }
  } else if (parentQuick != nullptr) {
    (void)widget->winId();
    if (widget->windowHandle() != nullptr) {
      widget->windowHandle()->setTransientParent(parentQuick.data());
    }
  }
  if (spec.modal) {
    const bool hasParent = (parentWidget != nullptr || parentQuick != nullptr);
    widget->setWindowModality(hasParent ? Qt::WindowModal : Qt::ApplicationModal);
  }
  widget->setWindowTitle(spec.title.isEmpty() ? QStringLiteral("NVE Qt 6 Window") : spec.title);
  if (spec.x != 0 || spec.y != 0) {
    widget->setGeometry(spec.x, spec.y, spec.width, spec.height);
  } else {
    widget->resize(spec.width, spec.height);
  }
  widget->installEventFilter(this);

  QtManagedEntry entry{};
  entry.spec = spec;
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entry.widget = widget;
  entry.host = &widget->host();
  entries_.emplace(spec.surface_id, std::move(entry));
  if (showWindowNow) widget->show();
  emit windowOpened(spec.surface_id);
  return widget;
}

bool NveQtWindowManager::attachQuickWindow(
    const QtWindowSpec& spec, QWindow* window, QtHost* host,
    QuickReleaseCallback releaseResources, bool ownsWindow, bool headless, bool syncWm) {
  if (spec.surface_id == 0u || window == nullptr || entries_.contains(spec.surface_id)) {
    return false;
  }
  if (!headless && (spec.width <= 0 || spec.height <= 0)) return false;

  QWindow* parentWindow = nullptr;
  if (spec.parent_surface_id != 0u) {
    auto pit = entries_.find(spec.parent_surface_id);
    if (pit == entries_.end()) return false;
    if (pit->second.quick_window != nullptr) {
      parentWindow = pit->second.quick_window.data();
    } else if (pit->second.widget != nullptr) {
      (void)pit->second.widget->winId();
      parentWindow = pit->second.widget->windowHandle();
    }
  }

  if (syncWm) {
    NveWmOpenDesc desc{};
    if (headless) {
      desc.presentation_kind = NVE_WM_PRES_HEADLESS;
    } else {
      desc = buildOpenDesc(spec, wm_.primary_window() == 0u);
    }
    if (wm_.open_window(spec.surface_id, desc, spec.title.toStdString()) != NVE_WM_OK) {
      return false;
    }
    wm_.drain_discard();
  }

  if (!headless) {
    if (spec.borderless_flyout) {
      window->setFlags(Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint);
    } else if (spec.always_on_top) {
      window->setFlags(window->flags() | Qt::WindowStaysOnTopHint);
    }
    if (parentWindow != nullptr) window->setTransientParent(parentWindow);
    if (spec.modal) {
      window->setModality(parentWindow != nullptr ? Qt::WindowModal : Qt::ApplicationModal);
    }
    window->setTitle(spec.title.isEmpty() ? QStringLiteral("NVE Qt Quick Window") : spec.title);
    if (spec.x != 0 || spec.y != 0) {
      window->setGeometry(spec.x, spec.y, spec.width, spec.height);
    } else {
      window->resize(spec.width, spec.height);
    }
    window->installEventFilter(this);
  } else {
    window->hide();
  }

  if (host != nullptr && host_initializer_) host_initializer_(*host);
  QtManagedEntry entry{};
  entry.spec = spec;
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entry.quick_window = window;
  entry.host = host;
  entry.release_resources = std::move(releaseResources);
  entry.owns_quick_window = ownsWindow;
  entry.headless_controller = headless;
  entries_.emplace(spec.surface_id, std::move(entry));
  emit windowOpened(spec.surface_id);
  return true;
}

NveQtWidget* NveQtWindowManager::openHeadlessController(uint32_t surfaceId, bool syncWm) {
  if (!begin_headless_controller_wm(surfaceId, syncWm)) return nullptr;
  auto* widget = new NveQtWidget(QtHostConfig{surfaceId, 1.0f, 1.0f});
  if (host_initializer_) host_initializer_(widget->host());
  widget->hide();
  QtManagedEntry entry{};
  entry.spec.surface_id = surfaceId;
  entry.spec.title = QStringLiteral("controller");
  entry.spec.width = 1;
  entry.spec.height = 1;
  entry.widget = widget;
  entry.host = &widget->host();
  entry.headless_controller = true;
  entries_.emplace(surfaceId, std::move(entry));
  emit windowOpened(surfaceId);
  return widget;
}

bool NveQtWindowManager::eventFilter(QObject* watched, QEvent* event) {
  return handleQtEventFilter(watched, event) ? true : QObject::eventFilter(watched, event);
}

}  // namespace nve::qt
