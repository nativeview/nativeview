#include "NveQtWindowManager.hpp"

#include <nve/app_scene/app_scene_shell_bridge.hpp>
#include <nve/host/clock.hpp>

#include <QApplication>
#include <QCloseEvent>
#include <QEvent>

#include <algorithm>
#include <cmath>
#include <utility>

namespace nve::qt {

NveQtWindowManager::NveQtWindowManager(QObject* parent) : QObject(parent) {}
NveQtWindowManager::~NveQtWindowManager() { closeAllWindows(); }

void NveQtWindowManager::setPresence(uint8_t presence) noexcept {
  (void)wm_.set_presence(presence);
  if (QGuiApplication::instance() != nullptr) QGuiApplication::setQuitOnLastWindowClosed(wm_.should_exit_on_last_window_closed());
}

NveWmOpenDesc NveQtWindowManager::buildOpenDesc(const QtWindowSpec& spec, bool isFirstPrimary) noexcept {
  return nve::app_scene::build_wm_open_desc(spec, isFirstPrimary, false, spec.always_on_top, 0u, spec.preferred_edge);
}

NveQtWidget* NveQtWindowManager::openWindow(const QtWindowSpec& spec, bool showWindowNow) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || entries_.contains(spec.surface_id)) return nullptr;
  QWidget* parentWidget = nullptr;
  if (spec.parent_surface_id != 0u) {
    auto pit = entries_.find(spec.parent_surface_id);
    if (pit == entries_.end()) return nullptr;
    parentWidget = pit->second.widget;
  }
  if (wm_.open_window(spec.surface_id, buildOpenDesc(spec, wm_.primary_window() == 0u), spec.title.toStdString()) != NVE_WM_OK) return nullptr;

  auto* widget = new NveQtWidget(QtHostConfig{spec.surface_id, static_cast<float>(spec.width), static_cast<float>(spec.height)}, parentWidget);
  Qt::WindowFlags flags = spec.borderless_flyout ? (Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint)
                                                 : (spec.always_on_top ? (Qt::Window | Qt::WindowStaysOnTopHint) : Qt::Window);
  if (spec.borderless_flyout) widget->setAttribute(Qt::WA_TranslucentBackground, true);
  widget->setWindowFlags(flags);
  if (spec.modal) widget->setWindowModality(parentWidget != nullptr ? Qt::WindowModal : Qt::ApplicationModal);
  widget->setWindowTitle(spec.title.isEmpty() ? QStringLiteral("NVE Qt 6 Window") : spec.title);
  if (spec.x != 0 || spec.y != 0) widget->setGeometry(spec.x, spec.y, spec.width, spec.height);
  else widget->resize(spec.width, spec.height);
  widget->installEventFilter(this);

  Entry entry{spec, widget, nullptr, &widget->host(), {}, false, false, false};
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entries_.emplace(spec.surface_id, std::move(entry));
  if (showWindowNow) widget->show();
  emit windowOpened(spec.surface_id);
  return widget;
}

bool NveQtWindowManager::attachQuickWindow(const QtWindowSpec& spec, QWindow* window, QtHost* host,
                                           QuickReleaseCallback releaseResources, bool ownsWindow) {
  if (spec.surface_id == 0u || spec.width <= 0 || spec.height <= 0 || window == nullptr || entries_.contains(spec.surface_id)) return false;
  if (wm_.open_window(spec.surface_id, buildOpenDesc(spec, wm_.primary_window() == 0u), spec.title.toStdString()) != NVE_WM_OK) return false;
  if (spec.borderless_flyout) window->setFlags(Qt::Tool | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint);
  else if (spec.always_on_top) window->setFlags(window->flags() | Qt::WindowStaysOnTopHint);
  window->setTitle(spec.title.isEmpty() ? QStringLiteral("NVE Qt Quick Window") : spec.title);
  if (spec.x != 0 || spec.y != 0) window->setGeometry(spec.x, spec.y, spec.width, spec.height);
  else window->resize(spec.width, spec.height);
  window->installEventFilter(this);
  Entry entry{spec, nullptr, window, host, std::move(releaseResources), ownsWindow, false, false};
  entry.spec.cascade_close = spec.cascade_close || spec.modal;
  entries_.emplace(spec.surface_id, std::move(entry));
  emit windowOpened(spec.surface_id);
  return true;
}

NveQtWidget* NveQtWindowManager::openHeadlessController(uint32_t surfaceId) {
  if (surfaceId == 0u || entries_.contains(surfaceId)) return nullptr;
  NveWmOpenDesc desc{};
  desc.presentation_kind = NVE_WM_PRES_HEADLESS;
  if (wm_.open_window(surfaceId, desc, "controller") != NVE_WM_OK) return nullptr;
  auto* widget = new NveQtWidget(QtHostConfig{surfaceId, 1.0f, 1.0f});
  widget->hide();
  Entry entry{{.surface_id = surfaceId, .title = QStringLiteral("controller"), .width = 1, .height = 1},
              widget, nullptr, &widget->host(), {}, false, true, false};
  entries_.emplace(surfaceId, std::move(entry));
  emit windowOpened(surfaceId);
  return widget;
}

bool NveQtWindowManager::hibernateWindow(uint32_t surfaceId) {
  return nve::app_scene::hibernate_managed_entry(wm_, entries_, surfaceId, [](Entry& e) {
    if (e.widget != nullptr) e.widget->hide();
    if (e.quick_window != nullptr) { e.quick_window->hide(); if (e.release_resources) e.release_resources(); }
    if (e.host != nullptr) e.host->images().clear();
  });
}

bool NveQtWindowManager::showWindow(uint32_t surfaceId, std::optional<NveWmRect> bounds) {
  return nve::app_scene::show_managed_entry(
      wm_, entries_, surfaceId, bounds,
      [this, surfaceId](NveWmRect b) {
        (void)setBounds(surfaceId, QRect(static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
                                         std::max(1, static_cast<int>(std::lround(b.width))),
                                         std::max(1, static_cast<int>(std::lround(b.height)))));
      },
      [](Entry& e) {
        if (e.widget != nullptr) { e.widget->show(); e.widget->raise(); e.widget->activateWindow(); }
        else if (e.quick_window != nullptr) { e.quick_window->show(); e.quick_window->raise(); e.quick_window->requestActivate(); }
      });
}

bool NveQtWindowManager::measureAndResizeFlyout(uint32_t surfaceId, NveWmRect workArea) {
  auto it = entries_.find(surfaceId);
  if (it == entries_.end() || it->second.host == nullptr) return false;
  const auto [w, h] = nve::app_scene::measure_intrinsic_flyout_px(it->second.host->session(), it->second.spec, workArea);
  return setBounds(surfaceId, QRect(it->second.spec.x, it->second.spec.y, w, h));
}

bool NveQtWindowManager::isHibernated(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() && it->second.hibernated; }
NveQtWidget* NveQtWindowManager::widgetForSurface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.widget : nullptr; }
QtHost* NveQtWindowManager::hostForSurface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.host : nullptr; }
QWindow* NveQtWindowManager::quickWindowForSurface(uint32_t sid) const noexcept { auto it = entries_.find(sid); return it != entries_.end() ? it->second.quick_window : nullptr; }

bool NveQtWindowManager::focusWindow(uint32_t surfaceId) {
  auto it = entries_.find(surfaceId);
  if (it == entries_.end() || wm_.focus_window(surfaceId) != NVE_WM_OK) return false;
  if (it->second.widget != nullptr && it->second.widget->isVisible()) { it->second.widget->raise(); it->second.widget->activateWindow(); }
  else if (it->second.quick_window != nullptr && it->second.quick_window->isVisible()) { it->second.quick_window->raise(); it->second.quick_window->requestActivate(); }
  return true;
}

bool NveQtWindowManager::setTitle(uint32_t surfaceId, const QString& title) {
  auto it = entries_.find(surfaceId);
  if (it == entries_.end() || wm_.set_title(surfaceId, title.toStdString()) != NVE_WM_OK) return false;
  it->second.spec.title = title;
  if (it->second.widget != nullptr) it->second.widget->setWindowTitle(title);
  else if (it->second.quick_window != nullptr) it->second.quick_window->setTitle(title);
  return true;
}

bool NveQtWindowManager::setBounds(uint32_t surfaceId, const QRect& bounds) {
  auto it = entries_.find(surfaceId);
  if (it == entries_.end() || !bounds.isValid() || bounds.width() <= 0 || bounds.height() <= 0) return false;
  const NveWmRect rect{static_cast<float>(bounds.x()), static_cast<float>(bounds.y()),
                       static_cast<float>(bounds.width()), static_cast<float>(bounds.height())};
  if (wm_.set_bounds(surfaceId, rect, 1.0f) != NVE_WM_OK) return false;
  it->second.spec.x = bounds.x(); it->second.spec.y = bounds.y();
  it->second.spec.width = bounds.width(); it->second.spec.height = bounds.height();
  if (it->second.widget != nullptr) it->second.widget->setGeometry(bounds);
  else if (it->second.quick_window != nullptr) it->second.quick_window->setGeometry(bounds);
  if (it->second.host != nullptr) it->second.host->set_surface_size(static_cast<float>(bounds.width()), static_cast<float>(bounds.height()));
  return true;
}

void NveQtWindowManager::teardownClosedIds(const std::vector<uint32_t>& closedIds) {
  const bool prev = closing_internal_;
  closing_internal_ = true;
  std::vector<uint32_t> removed;
  removed.reserve(closedIds.size());
  for (uint32_t sid : closedIds) {
    auto it = entries_.find(sid);
    if (it == entries_.end()) continue;
    NveQtWidget* widget = it->second.widget;
    QWindow* qwin = it->second.quick_window;
    const bool ownsQuick = it->second.owns_quick_window;
    QtHost* host = it->second.host;
    entries_.erase(it);
    if (widget != nullptr) {
      widget->removeEventFilter(this);
      if (widget->host().is_paired()) widget->host().disconnect_paired();
      widget->close();
      delete widget;
    } else if (qwin != nullptr) {
      qwin->removeEventFilter(this);
      if (host != nullptr && host->is_paired()) host->disconnect_paired();
      qwin->close();
      if (ownsQuick) delete qwin;
    }
    removed.push_back(sid);
  }
  closing_internal_ = prev;
  for (uint32_t sid : removed) { if (on_window_closed_) on_window_closed_(sid); emit windowClosed(sid); }
  if (entries_.empty() && wm_.should_exit_on_last_window_closed()) {
    if (on_all_closed_) on_all_closed_();
    emit allWindowsClosed();
  }
}

bool NveQtWindowManager::requestClose(uint32_t surfaceId) {
  return wm_.request_close_and_teardown(surfaceId, should_close_, [this](const auto& ids) { teardownClosedIds(ids); });
}

bool NveQtWindowManager::closeWindow(uint32_t surfaceId) {
  return wm_.close_and_teardown(surfaceId, [this](const auto& ids) { teardownClosedIds(ids); });
}

void NveQtWindowManager::closeAllWindows() {
  nve::host::close_all_surfaces(entries_, [this](uint32_t sid) { return closeWindow(sid); });
}

uint32_t NveQtWindowManager::surfaceIdForObject(const QObject* obj) const noexcept {
  for (const auto& [sid, entry] : entries_) {
    if (entry.widget == obj || entry.quick_window == obj) return sid;
  }
  return 0u;
}

bool NveQtWindowManager::eventFilter(QObject* watched, QEvent* event) {
  if (closing_internal_ || event == nullptr) return QObject::eventFilter(watched, event);
  const uint32_t sid = surfaceIdForObject(watched);
  if (sid == 0u) return QObject::eventFilter(watched, event);
  if (event->type() == QEvent::Close) {
    static_cast<QCloseEvent*>(event)->ignore();
    (void)requestClose(sid);
    return true;
  }
  if (event->type() == QEvent::WindowActivate) {
    if (const uint32_t blocker = activeModalBlocker(sid); blocker != 0u) (void)focusWindow(blocker);
    else (void)wm_.focus_window(sid);
  } else if (event->type() == QEvent::WindowDeactivate) {
    nve::app_scene::handle_transient_deactivate(
        entries_, toggle_debounce_, sid, [this](uint32_t id) { return hibernateWindow(id); },
        [this](uint32_t id) { return closeWindow(id); }, on_flyout_dismissed_);
  }
  return QObject::eventFilter(watched, event);
}

}  // namespace nve::qt
