#pragma once

#include "NveQtWidget.hpp"
#include "NveQtWindowManagerMixin.hpp"

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <functional>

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

  using HostInitializer = std::function<void(QtHost&)>;

  void setHostInitializer(HostInitializer init) { host_initializer_ = std::move(init); }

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

  HostInitializer host_initializer_{};
};

}  // namespace nve::qt
