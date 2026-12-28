#pragma once

#include <nv/app_lifecycle/AppLifecycleHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>

#include <cstdint>
#include <map>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>

namespace nv::app_lifecycle {

// Shared thread-safe lifecycle cache for desktop C++ leaves (Linux/Windows).
class LifecycleCache : public hybrid::AppLifecycleProvider {
 public:
  explicit LifecycleCache(NvDirectEventSink sink, hybrid::LifecycleCapabilities caps)
      : sink_(sink), caps_(caps) {
    snapshot_.state = hybrid::AppState::Active;
    snapshot_.visibility = hybrid::VisibilityState::Visible;
    snapshot_.persisted = false;
    snapshot_.hasUnloadGuard = false;
    snapshot_.activeGuardCount = 0;
  }

  hybrid::LifecycleCapabilities capabilities(NvSurfaceToken) final { return caps_; }

  hybrid::LifecycleSnapshot state(NvSurfaceToken) final {
    std::lock_guard lock(mutex_);
    return snapshot_;
  }

  uint64_t registerUnloadGuard(NvSurfaceToken, std::string_view reason) override {
    uint64_t id = 0;
    hybrid::LifecycleSnapshot next{};
    {
      std::lock_guard lock(mutex_);
      id = next_guard_id_++;
      if (next_guard_id_ == 0) next_guard_id_ = 1;
      guards_.emplace(id, std::string(reason));
      snapshot_.activeGuardCount = static_cast<uint32_t>(guards_.size());
      snapshot_.hasUnloadGuard = !guards_.empty();
      next = snapshot_;
    }
    emit_state(next);
    return id;
  }

  bool unregisterUnloadGuard(NvSurfaceToken, uint64_t guard_id) override {
    if (guard_id == 0) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "guard_id must be non-zero");
    }
    bool removed = false;
    hybrid::LifecycleSnapshot next{};
    {
      std::lock_guard lock(mutex_);
      removed = guards_.erase(guard_id) > 0;
      if (removed) {
        snapshot_.activeGuardCount = static_cast<uint32_t>(guards_.size());
        snapshot_.hasUnloadGuard = !guards_.empty();
        next = snapshot_;
      }
    }
    if (removed) emit_state(next);
    return removed;
  }

  bool scheduleBackgroundTask(NvSurfaceToken, const hybrid::BackgroundTaskRequest&) override {
    return false;
  }

  bool cancelBackgroundTask(NvSurfaceToken, std::string_view) override { return false; }

  void cancelAllBackgroundTasks(NvSurfaceToken) override {}

  void completeBackgroundTask(
      NvSurfaceToken, uint64_t execution_id, hybrid::BackgroundTaskOutcome) override {
    if (execution_id == 0) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "execution_id must be non-zero");
    }
  }

  bool has_active_unload_guards() const {
    std::lock_guard lock(mutex_);
    return !guards_.empty();
  }

  std::string primary_unload_reason() const {
    std::lock_guard lock(mutex_);
    if (guards_.empty()) return {};
    return guards_.begin()->second;
  }

 protected:
  void transition(
      hybrid::AppState app_state,
      hybrid::VisibilityState visibility,
      bool emit_page = false,
      hybrid::PageTransitionKind page_kind = hybrid::PageTransitionKind::PageShow,
      bool persisted = false) {
    if (emit_page && sink_.emit_fn) {
      hybrid::PageTransitionEvent ev{};
      ev.kind = page_kind;
      ev.persisted = persisted;
      ev.reserved0 = 0;
      ev.reserved1 = 0;
      hybrid::AppLifecycleHostRegistration::pushPageTransition(sink_, {}, ev);
    }
    hybrid::LifecycleSnapshot next{};
    bool changed = false;
    {
      std::lock_guard lock(mutex_);
      next = snapshot_;
      next.state = app_state;
      next.visibility = visibility;
      if (emit_page) next.persisted = persisted;
      changed = (next.state != snapshot_.state || next.visibility != snapshot_.visibility ||
                 next.persisted != snapshot_.persisted ||
                 next.hasUnloadGuard != snapshot_.hasUnloadGuard ||
                 next.activeGuardCount != snapshot_.activeGuardCount);
      if (changed) snapshot_ = next;
    }
    if (changed) emit_state(next);
  }

  void emit_state(const hybrid::LifecycleSnapshot& snap) const {
    if (sink_.emit_fn) {
      hybrid::AppLifecycleHostRegistration::pushStateChanged(sink_, {}, snap);
    }
  }

  mutable std::mutex mutex_;
  NvDirectEventSink sink_{};
  hybrid::LifecycleCapabilities caps_{};
  hybrid::LifecycleSnapshot snapshot_{};
  uint64_t next_guard_id_ = 1;
  std::map<uint64_t, std::string> guards_;
};

std::unique_ptr<hybrid::AppLifecycleProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::AppLifecycleProvider> make_windows_host(NvDirectEventSink sink = {});

}  // namespace nv::app_lifecycle
