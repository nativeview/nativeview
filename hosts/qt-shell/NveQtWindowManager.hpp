#pragma once

#include "NveQtWidget.hpp"

#include <nve/host/window_manager.hpp>

#include <QObject>
#include <QRect>
#include <QString>
#include <QWindow>

#include <cstdint>
#include <functional>
#include <map>
#include <optional>
#include <vector>

namespace nve::qt {

struct QtWindowSpec {
  uint32_t surface_id{1};
  QString title{QStringLiteral("NVE Qt 6 Host Shell")};
  int x{0}, y{0}, width{640}, height{420};
  uint32_t parent_surface_id{0};
  bool modal{false}, always_on_top{false}, cascade_close{false};
  bool borderless_flyout{false}, transient_dismiss{false}, hibernate_on_dismiss{false}, intrinsic_sizing{false};
  uint8_t preferred_edge{0u};
  float min_width{0.0f}, min_height{0.0f}, max_width{0.0f}, max_height{0.0f};
  std::optional<NveWmRect> anchor_rect{};
};

/// Multi-window Qt 6 lifecycle manager supporting Widgets and Qt Quick via `WindowManagerHost`.
class NveQtWindowManager : public QObject {
  Q_OBJECT
 public:
  using CloseVetoCallback = std::function<bool(uint32_t)>;
  using WindowClosedCallback = std::function<void(uint32_t)>;
  using AllWindowsClosedCallback = std::function<void()>;
  using FlyoutDismissedCallback = std::function<void(uint32_t)>;
  using QuickReleaseCallback = std::function<void()>;

  explicit NveQtWindowManager(QObject* parent = nullptr);
  ~NveQtWindowManager() override;
  NveQtWindowManager(const NveQtWindowManager&) = delete;
  NveQtWindowManager& operator=(const NveQtWindowManager&) = delete;

  void setPresence(uint8_t presence) noexcept;
  [[nodiscard]] uint8_t effectivePresence() const noexcept { return wm_.effective_presence(); }
  [[nodiscard]] bool shouldExitOnLastWindowClosed() const noexcept { return wm_.should_exit_on_last_window_closed(); }

  NveQtWidget* openWindow(const QtWindowSpec& spec, bool showWindow = false);
  bool attachQuickWindow(const QtWindowSpec& spec, QWindow* window, QtHost* host,
                         QuickReleaseCallback releaseResources = {}, bool ownsWindow = false);
  NveQtWidget* openHeadlessController(uint32_t surfaceId);
  bool hibernateWindow(uint32_t surfaceId);
  bool showWindow(uint32_t surfaceId, std::optional<NveWmRect> bounds = std::nullopt);
  bool measureAndResizeFlyout(uint32_t surfaceId, NveWmRect workArea);
  [[nodiscard]] bool isHibernated(uint32_t surfaceId) const noexcept;

  [[nodiscard]] NveQtWidget* widgetForSurface(uint32_t surfaceId) const noexcept;
  [[nodiscard]] QtHost* hostForSurface(uint32_t surfaceId) const noexcept;
  [[nodiscard]] QWindow* quickWindowForSurface(uint32_t surfaceId) const noexcept;
  [[nodiscard]] const QtWindowSpec* specForSurface(uint32_t surfaceId) const noexcept { return nve::host::find_surface_spec(entries_, surfaceId); }

  [[nodiscard]] uint32_t activeModalBlocker(uint32_t surfaceId) const noexcept { return wm_.active_modal_blocker(surfaceId); }
  bool focusWindow(uint32_t surfaceId);
  bool setTitle(uint32_t surfaceId, const QString& title);
  bool setBounds(uint32_t surfaceId, const QRect& bounds);
  bool requestClose(uint32_t surfaceId);
  bool closeWindow(uint32_t surfaceId);
  void closeAllWindows();

  [[nodiscard]] size_t windowCount() const noexcept { return entries_.size(); }
  [[nodiscard]] size_t visibleCount() const noexcept { return wm_.visible_count(); }
  [[nodiscard]] uint32_t focusedSurfaceId() const noexcept { return wm_.focused_window(); }
  [[nodiscard]] std::vector<uint32_t> activeSurfaceIds() const { return nve::host::sorted_surface_ids(entries_); }
  [[nodiscard]] nve::host::ToggleDebounce& toggleDebounce() noexcept { return toggle_debounce_; }
  [[nodiscard]] nve::host::WindowManagerHost& rawWm() noexcept { return wm_; }

  void setShouldCloseCallback(CloseVetoCallback cb) { should_close_ = std::move(cb); }
  void setOnWindowClosedCallback(WindowClosedCallback cb) { on_window_closed_ = std::move(cb); }
  void setOnAllWindowsClosedCallback(AllWindowsClosedCallback cb) { on_all_closed_ = std::move(cb); }
  void setOnFlyoutDismissedCallback(FlyoutDismissedCallback cb) { on_flyout_dismissed_ = std::move(cb); }

 signals:
  void windowOpened(uint32_t surfaceId);
  void windowClosed(uint32_t surfaceId);
  void allWindowsClosed();

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override;

 private:
  struct Entry {
    QtWindowSpec spec{};
    NveQtWidget* widget{nullptr};
    QWindow* quick_window{nullptr};
    QtHost* host{nullptr};
    QuickReleaseCallback release_resources{};
    bool owns_quick_window{false}, headless_controller{false}, hibernated{false};
  };

  static NveWmOpenDesc buildOpenDesc(const QtWindowSpec& spec, bool isFirstPrimary) noexcept;
  uint32_t surfaceIdForObject(const QObject* obj) const noexcept;
  void teardownClosedIds(const std::vector<uint32_t>& closedIds);

  nve::host::WindowManagerHost wm_;
  nve::host::ToggleDebounce toggle_debounce_;
  std::map<uint32_t, Entry> entries_;
  bool closing_internal_{false};
  CloseVetoCallback should_close_;
  WindowClosedCallback on_window_closed_;
  AllWindowsClosedCallback on_all_closed_;
  FlyoutDismissedCallback on_flyout_dismissed_;
};

}  // namespace nve::qt
