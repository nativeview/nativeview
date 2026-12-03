#pragma once

#include "NveQtWidget.hpp"
#include "NveQtWindowManagerMixin.hpp"

#include <nve/host/launch_options.hpp>

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <functional>
#include <iostream>

namespace nve::qt {

using QtWindowSpec = nve::host::ManagedWindowSpec<QString>;

struct QtManagedEntry {
  QtWindowSpec spec{};
  QPointer<NveQtWidget> widget{};
  QPointer<QWindow> quick_window{};
  QtHost* host{nullptr};
  std::function<void()> release_resources{};
  bool owns_quick_window{false};
  bool headless_controller{false};
  bool hibernated{false};
};

/// Multi-window Qt 6 lifecycle manager supporting Widgets and Qt Quick via a single
/// `nve::host::WindowManagerHost`.
class NveQtWindowManager
    : public QObject,
      public QtWindowManagerMixin<
          NveQtWindowManager, QtManagedEntry, QtWindowSpec, NveQtWidget, QtHost> {
  Q_OBJECT
  friend class QtWindowManagerMixin<
      NveQtWindowManager, QtManagedEntry, QtWindowSpec, NveQtWidget, QtHost>;

 public:
  explicit NveQtWindowManager(QObject* parent = nullptr);
  ~NveQtWindowManager() override;
  NveQtWindowManager(const NveQtWindowManager&) = delete;
  NveQtWindowManager& operator=(const NveQtWindowManager&) = delete;

  NveQtWidget* openWindow(const QtWindowSpec& spec, bool showWindow = false, bool syncWm = true);
  bool attachQuickWindow(const QtWindowSpec& spec, QWindow* window, QtHost* host,
                         QuickReleaseCallback releaseResources = {}, bool ownsWindow = false,
                         bool headless = false, bool syncWm = true);
  NveQtWidget* openHeadlessController(uint32_t surfaceId, bool syncWm = true);

 signals:
  void windowOpened(uint32_t surfaceId);
  void windowClosed(uint32_t surfaceId);
  void allWindowsClosed();

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override;

 private:
  void emitWindowClosedSignal(uint32_t sid) { emit windowClosed(sid); }
  void emitAllWindowsClosedSignal() { emit allWindowsClosed(); }
};

/// Safe Qt state persister looking up Surface 1 dynamically through `Wm` so closing Surface 1 or
/// `closeAllWindows()` before shutdown can never dangle a freed `QtHost&`.
template <class Wm>
class QtStatePersister final : public QObject {
 public:
  QtStatePersister(Wm& wm, const nve::host::LaunchOptions& options)
      : wm_(wm), options_(options) {}

  void persist(const char* trigger) {
    auto* host = wm_.hostForSurface(1u);
    if (options_.no_state || options_.state_path.empty() || host == nullptr || host->is_paired()) {
      return;
    }
    if (host->save_state(options_.state_path, options_.schema_version)) {
      saved_ = true;
      std::cerr << "[nve-qt-shell] saved app state to " << options_.state_path
                << " (" << trigger << ")\n";
    }
  }

  void persistUnlessSaved(const char* trigger) {
    if (!saved_) persist(trigger);
  }

  [[nodiscard]] bool saved() const noexcept { return saved_; }

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr && event->type() == QEvent::Close) persist("window-close");
    return QObject::eventFilter(watched, event);
  }

 private:
  Wm& wm_;
  const nve::host::LaunchOptions& options_;
  bool saved_ = false;
};

using NveQtStatePersister = QtStatePersister<NveQtWindowManager>;

}  // namespace nve::qt
