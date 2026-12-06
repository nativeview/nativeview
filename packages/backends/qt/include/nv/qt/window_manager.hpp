#pragma once

#include <nv/qt/widget.hpp>
#include <nv/qt/window_manager_mixin.hpp>

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <functional>

namespace nv::qt {

using QtWindowSpec = nv::host::ManagedWindowSpec<QString>;

struct QtManagedEntry {
  QtWindowSpec spec{};
  QPointer<NvQtWidget> widget{};
  QPointer<QWindow> quick_window{};
  QtHost* host{nullptr};
  std::function<void()> release_resources{};
  bool owns_quick_window{false};
  bool headless_controller{false};
  bool hibernated{false};
};

/// Multi-window Qt 6 lifecycle manager supporting Widgets and Qt Quick via a single
/// `nv::host::WindowManagerHost`.
class NvQtWindowManager
    : public QObject,
      public QtWindowManagerMixin<
          NvQtWindowManager, QtManagedEntry, QtWindowSpec, NvQtWidget, QtHost> {
  Q_OBJECT
  friend class QtWindowManagerMixin<
      NvQtWindowManager, QtManagedEntry, QtWindowSpec, NvQtWidget, QtHost>;

 public:
  explicit NvQtWindowManager(QObject* parent = nullptr);
  ~NvQtWindowManager() override;
  NvQtWindowManager(const NvQtWindowManager&) = delete;
  NvQtWindowManager& operator=(const NvQtWindowManager&) = delete;

  using HostInitializer = std::function<void(QtHost&)>;

  void setHostInitializer(HostInitializer init) { host_initializer_ = std::move(init); }

  NvQtWidget* openWindow(const QtWindowSpec& spec, bool showWindow = false, bool syncWm = true);
  bool attachQuickWindow(const QtWindowSpec& spec, QWindow* window, QtHost* host,
                         QuickReleaseCallback releaseResources = {}, bool ownsWindow = false,
                         bool headless = false, bool syncWm = true);
  NvQtWidget* openHeadlessController(uint32_t surfaceId, bool syncWm = true);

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

}  // namespace nv::qt
