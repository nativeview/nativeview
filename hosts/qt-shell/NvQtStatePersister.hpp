// Shell-owned Qt state persister (moved out of `packages/backends/qt` so the backend stays free
// of CLI launch options and `<iostream>`).
#pragma once

#include <nv/qt/window_manager.hpp>

#include <nv/host/launch_options.hpp>

#include <QEvent>
#include <QObject>

#include <iostream>

namespace nv::qt {

/// Safe Qt state persister looking up Surface 1 dynamically through `Wm` so closing Surface 1 or
/// `closeAllWindows()` before shutdown can never dangle a freed `QtHost&`.
template <class Wm>
class QtStatePersister final : public QObject {
 public:
  QtStatePersister(Wm& wm, const nv::host::LaunchOptions& options) : wm_(wm), options_(options) {}
  void persist(const char* trigger) {
    auto* host = wm_.hostForSurface(1u);
    if (options_.no_state || options_.state_path.empty() || host == nullptr || host->is_paired()) return;
    if (host->save_state(options_.state_path, options_.schema_version)) {
      saved_ = true;
      std::cerr << "[nv-qt-shell] saved app state to " << options_.state_path << " (" << trigger << ")\n";
    }
  }
  void persistUnlessSaved(const char* trigger) { if (!saved_) persist(trigger); }
  [[nodiscard]] bool saved() const noexcept { return saved_; }
 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr && event->type() == QEvent::Close) persist("window-close");
    return QObject::eventFilter(watched, event);
  }
 private:
  Wm& wm_;
  const nv::host::LaunchOptions& options_;
  bool saved_ = false;
};

using NvQtStatePersister = QtStatePersister<NvQtWindowManager>;

}  // namespace nv::qt
