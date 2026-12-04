// Shared Qt 6 window-manager mixin over `ManagedWindowManagerBase`, providing the camelCase Qt
// API, UAF-safe eventFilter dispatch (`DepthGuard` + `QPointer`), and deferred-delete teardown
// for both QWidget and Qt Quick surfaces.
#pragma once

#include <nv/host/managed_window_ops.hpp>

#include <QCloseEvent>
#include <QEvent>
#include <QGuiApplication>
#include <QObject>
#include <QPointer>
#include <QRect>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <functional>
#include <optional>
#include <utility>
#include <vector>

namespace nv::qt {

template <class Derived, class Entry, class Spec, class WidgetT, class HostT>
class QtWindowManagerMixin
    : protected nv::host::ManagedWindowManagerBase<
          QtWindowManagerMixin<Derived, Entry, Spec, WidgetT, HostT>, Entry, Spec> {
  using Self = QtWindowManagerMixin<Derived, Entry, Spec, WidgetT, HostT>;
  using Base = nv::host::ManagedWindowManagerBase<Self, Entry, Spec>;
  friend class nv::host::ManagedWindowManagerBase<Self, Entry, Spec>;

 public:
  using CloseVetoCallback = typename Base::CloseVetoCallback;
  using WindowClosedCallback = typename Base::WindowClosedCallback;
  using AllWindowsClosedCallback = typename Base::AllWindowsClosedCallback;
  using FlyoutDismissedCallback = typename Base::FlyoutDismissedCallback;
  using OsCloseHandler = typename Base::OsCloseHandler;
  using TransientDismissHandler = typename Base::TransientDismissHandler;
  using QuickReleaseCallback = std::function<void()>;

  void setPresence(uint8_t presence) noexcept {
    this->set_presence(presence);
    if (QGuiApplication::instance() != nullptr) {
      QGuiApplication::setQuitOnLastWindowClosed(this->wm_.should_exit_on_last_window_closed());
    }
  }
  [[nodiscard]] uint8_t effectivePresence() const noexcept { return this->effective_presence(); }
  [[nodiscard]] bool shouldExitOnLastWindowClosed() const noexcept {
    return this->should_exit_on_last_window_closed();
  }

  bool hibernateWindow(uint32_t surfaceId, bool syncWm = true) {
    return this->hibernate_window(surfaceId, syncWm);
  }
  bool showWindow(uint32_t surfaceId, std::optional<NvWmRect> bounds = std::nullopt,
                  bool syncWm = true) {
    return this->show_window(surfaceId, bounds, syncWm);
  }
  bool measureAndResizeFlyout(uint32_t surfaceId, NvWmRect workArea,
                              const nv::host::FlyoutPlacementHooks* hooks = nullptr) {
    return this->measure_and_resize_flyout(surfaceId, workArea, hooks);
  }
  void setFlyoutPlacementHooks(nv::host::FlyoutPlacementHooks hooks) {
    this->set_flyout_placement_hooks(std::move(hooks));
  }
  void teardownManagedSurface(uint32_t surfaceId) { this->teardown_managed_surface(surfaceId); }

  [[nodiscard]] bool isHibernated(uint32_t sid) const noexcept {
    auto it = this->entries_.find(sid);
    return it != this->entries_.end() && it->second.hibernated;
  }
  [[nodiscard]] WidgetT* widgetForSurface(uint32_t sid) const noexcept {
    auto it = this->entries_.find(sid);
    return it != this->entries_.end() ? it->second.widget.data() : nullptr;
  }
  [[nodiscard]] HostT* hostForSurface(uint32_t sid) const noexcept {
    auto it = this->entries_.find(sid);
    return it != this->entries_.end() ? it->second.host : nullptr;
  }
  [[nodiscard]] QWindow* quickWindowForSurface(uint32_t sid) const noexcept {
    auto it = this->entries_.find(sid);
    return it != this->entries_.end() ? it->second.quick_window.data() : nullptr;
  }
  [[nodiscard]] const Spec* specForSurface(uint32_t sid) const noexcept {
    return this->spec_for_surface(sid);
  }
  [[nodiscard]] uint32_t activeModalBlocker(uint32_t sid) const noexcept {
    return this->active_modal_blocker(sid);
  }
  bool focusWindow(uint32_t sid, bool syncWm = true) { return this->focus_window(sid, syncWm); }
  bool setTitle(uint32_t sid, const QString& title, bool syncWm = true) {
    return nv::host::set_title_managed(
        this->wm_, this->entries_, sid, title.toStdString(), syncWm, [&title](Entry& e) {
          e.spec.title = title;
          if (e.widget != nullptr) {
            e.widget->setWindowTitle(title);
          } else if (e.quick_window != nullptr) {
            e.quick_window->setTitle(title);
          }
          return true;
        });
  }
  bool setBounds(uint32_t sid, const QRect& bounds, bool syncWm = true) {
    if (!bounds.isValid()) return false;
    return nv::host::set_bounds_managed(
        this->wm_, this->entries_, sid, bounds.x(), bounds.y(), bounds.width(), bounds.height(),
        syncWm, [&bounds](Entry& e) {
          if (e.widget != nullptr) {
            e.widget->setGeometry(bounds);
          } else if (e.quick_window != nullptr) {
            e.quick_window->setGeometry(bounds);
          }
          if (e.host != nullptr) {
            e.host->set_surface_size(
                static_cast<float>(bounds.width()), static_cast<float>(bounds.height()));
          }
        });
  }
  bool requestClose(uint32_t sid) { return this->request_close(sid); }
  bool closeWindow(uint32_t sid) { return this->close_window(sid); }
  void closeAllWindows() { this->close_all(); }

  [[nodiscard]] size_t windowCount() const noexcept { return this->window_count(); }
  [[nodiscard]] size_t visibleCount() const noexcept { return this->visible_window_count(); }
  [[nodiscard]] uint32_t focusedSurfaceId() const noexcept { return this->focused_surface_id(); }
  [[nodiscard]] std::vector<uint32_t> activeSurfaceIds() const {
    return this->active_surface_ids();
  }
  [[nodiscard]] nv::host::ToggleDebounce& toggleDebounce() noexcept {
    return this->toggle_debounce();
  }
  [[nodiscard]] nv::host::WindowManagerHost& rawWm() noexcept { return this->wm(); }

  void setShouldCloseCallback(CloseVetoCallback cb) {
    this->set_should_close_callback(std::move(cb));
  }
  void setOnWindowClosedCallback(WindowClosedCallback cb) {
    this->set_on_window_closed_callback(std::move(cb));
  }
  void setOnAllWindowsClosedCallback(AllWindowsClosedCallback cb) {
    this->set_on_all_windows_closed_callback(std::move(cb));
  }
  void setOnFlyoutDismissedCallback(FlyoutDismissedCallback cb) {
    this->set_on_flyout_dismissed_callback(std::move(cb));
  }
  void setOsCloseHandler(OsCloseHandler cb) { this->set_os_close_handler(std::move(cb)); }
  void setTransientDismissHandler(TransientDismissHandler cb) {
    this->set_transient_dismiss_handler(std::move(cb));
  }

  // Hooks consumed by `ManagedWindowManagerBase` CRTP methods.
  bool apply_managed_bounds(uint32_t sid, int x, int y, int w, int h, bool sync) {
    return setBounds(sid, QRect(x, y, w, h), sync);
  }
  auto* session_for_entry(Entry& e) noexcept {
    return e.host != nullptr ? &e.host->session() : nullptr;
  }
  void native_hibernate(Entry& e) {
    if (e.widget != nullptr) e.widget->hide();
    if (e.quick_window != nullptr) {
      e.quick_window->hide();
      if (e.release_resources) e.release_resources();
    }
    if (e.host != nullptr) {
      e.host->notify_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
      e.host->prune_paint_resources();
    }
  }
  void native_show(Entry& e) {
    if (e.widget != nullptr) {
      e.widget->show();
      e.widget->raise();
      e.widget->activateWindow();
    } else if (e.quick_window != nullptr) {
      e.quick_window->show();
      e.quick_window->raise();
      e.quick_window->requestActivate();
    }
  }
  void native_focus(Entry& e) {
    if (e.widget != nullptr && e.widget->isVisible()) {
      e.widget->raise();
      e.widget->activateWindow();
    } else if (e.quick_window != nullptr && e.quick_window->isVisible()) {
      e.quick_window->raise();
      e.quick_window->requestActivate();
    }
  }
  bool native_set_title(Entry& e, std::string_view title) {
    e.spec.title = QString::fromUtf8(title.data(), static_cast<qsizetype>(title.size()));
    if (e.widget != nullptr) {
      e.widget->setWindowTitle(e.spec.title);
    } else if (e.quick_window != nullptr) {
      e.quick_window->setTitle(e.spec.title);
    }
    return true;
  }
  void teardown_closed_ids(const std::vector<uint32_t>& closedIds, bool notifyClosed) {
    QObject* filterOwner = static_cast<QObject*>(&qt_derived());
    const bool prev = closing_internal_;
    closing_internal_ = true;
    const bool deferDelete = (event_filter_depth_ > 0);
    std::vector<uint32_t> removed;
    removed.reserve(closedIds.size());
    for (uint32_t sid : closedIds) {
      auto it = this->entries_.find(sid);
      if (it == this->entries_.end()) continue;
      QPointer<WidgetT> widget = it->second.widget;
      QPointer<QWindow> qwin = it->second.quick_window;
      const bool ownsQuick = it->second.owns_quick_window;
      HostT* host = it->second.host;
      this->entries_.erase(it);
      if (widget != nullptr) {
        widget->removeEventFilter(filterOwner);
        if (widget->host().is_paired()) widget->host().disconnect_paired();
        widget->hide();
        if (deferDelete) {
          widget->deleteLater();
        } else {
          widget->close();
          delete widget.data();
        }
      } else if (qwin != nullptr) {
        qwin->removeEventFilter(filterOwner);
        if (host != nullptr && host->is_paired()) host->disconnect_paired();
        qwin->hide();
        if (ownsQuick) {
          if (deferDelete) {
            qwin->deleteLater();
          } else {
            qwin->close();
            delete qwin.data();
          }
        }
      }
      removed.push_back(sid);
    }
    closing_internal_ = prev;
    for (uint32_t sid : removed) {
      if (notifyClosed && this->on_window_closed_) this->on_window_closed_(sid);
      qt_derived().emitWindowClosedSignal(sid);
    }
    if (this->entries_.empty() && this->wm_.should_exit_on_last_window_closed()) {
      if (this->on_all_closed_) this->on_all_closed_();
      qt_derived().emitAllWindowsClosedSignal();
    }
  }

 protected:
  Derived& qt_derived() noexcept { return static_cast<Derived&>(*this); }
  const Derived& qt_derived() const noexcept { return static_cast<const Derived&>(*this); }

  static NvWmOpenDesc buildOpenDesc(const Spec& spec, bool isFirstPrimary) noexcept {
    return nv::host::build_wm_open_desc(spec, isFirstPrimary, false, spec.always_on_top, 0u,
                                         spec.preferred_edge);
  }

  uint32_t surfaceIdForObject(const QObject* obj) const noexcept {
    for (const auto& [sid, entry] : this->entries_) {
      if (entry.widget == obj || entry.quick_window == obj) return sid;
    }
    return 0u;
  }

  bool handleQtEventFilter(QObject* watched, QEvent* event) {
    if (closing_internal_ || event == nullptr) return false;
    const uint32_t sid = surfaceIdForObject(watched);
    if (sid == 0u) return false;

    struct DepthGuard {
      int& depth;
      explicit DepthGuard(int& d) noexcept : depth(d) { ++depth; }
      ~DepthGuard() noexcept { --depth; }
    } depthGuard(event_filter_depth_);

    QPointer<QObject> guard(watched);
    if (event->type() == QEvent::Close) {
      static_cast<QCloseEvent*>(event)->ignore();
      (void)requestClose(sid);
      return true;
    }
    if (event->type() == QEvent::WindowActivate) {
      if (const uint32_t blocker = activeModalBlocker(sid); blocker != 0u) {
        (void)focusWindow(blocker);
      } else {
        (void)this->wm_.focus_window(sid);
        this->wm_.drain_discard();
      }
      if (!guard || !this->entries_.contains(sid)) return true;
    } else if (event->type() == QEvent::WindowDeactivate) {
      this->handle_transient_deactivate(sid);
      if (!guard || !this->entries_.contains(sid)) return true;
    }
    return false;
  }

  bool closing_internal_{false};
  int event_filter_depth_{0};
};

}  // namespace nv::qt
