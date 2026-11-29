// Qt 6 UI-thread marshaling helpers for Direct-FFI OS module leaves (`QT_NO_KEYWORDS` clean).
#pragma once

#include "ui_dispatch_gate.hpp"

#include <nve/host/direct_hybrid.hpp>

#include <QCoreApplication>
#include <QMetaObject>
#include <QThread>

#include <atomic>
#include <exception>
#include <memory>
#include <optional>
#include <type_traits>
#include <utility>

namespace nve::os_modules {

/// Returns `true` when executing on Qt's main GUI/application thread.
[[nodiscard]] inline bool is_on_qt_main_thread(const UiDispatchGate& gate) noexcept {
  if (QCoreApplication* app = QCoreApplication::instance(); app != nullptr) {
    return QThread::currentThread() == app->thread();
  }
  return gate.is_recorded_ui_thread();
}

/// Runs `fn()` synchronously on the Qt main thread. Executes inline with zero overhead when already
/// on the Qt main thread; otherwise posts via `Qt::QueuedConnection` and waits on `gate` so host
/// shutdown can wake blocked callers with `NVE_MOD_CANCELLED` without deadlocking against
/// `unregister_and_wait()`.
template <typename Fn>
auto run_sync_on_qt_main(const std::shared_ptr<UiDispatchGate>& gate, Fn&& fn)
    -> std::invoke_result_t<Fn> {
  using R = std::invoke_result_t<Fn>;
  if (gate == nullptr) {
    throw nve::host::DirectError(NVE_MOD_CANCELLED, "Qt dispatch gate unavailable");
  }
  if (is_on_qt_main_thread(*gate)) {
    return std::forward<Fn>(fn)();
  }
  QCoreApplication* app = QCoreApplication::instance();
  if (app == nullptr || gate->is_closed()) {
    throw nve::host::DirectError(NVE_MOD_CANCELLED, "Qt event loop unavailable or shutting down");
  }

  struct CallState {
    std::shared_ptr<UiDispatchGate> gate;
    std::decay_t<Fn> fn;
    std::atomic<bool> abandoned{false};
    bool done = false;
    std::exception_ptr error;
    std::conditional_t<std::is_void_v<R>, int, std::optional<R>> value{};

    CallState(std::shared_ptr<UiDispatchGate> g, Fn&& f)
        : gate(std::move(g)), fn(std::forward<Fn>(f)) {}
  };

  auto call = std::make_shared<CallState>(gate, std::forward<Fn>(fn));

  struct DropNotifier {
    std::shared_ptr<CallState> st;
    explicit DropNotifier(std::shared_ptr<CallState> s) : st(std::move(s)) {}
    DropNotifier(const DropNotifier&) = delete;
    DropNotifier& operator=(const DropNotifier&) = delete;
    ~DropNotifier() {
      if (st == nullptr) return;
      bool notify = false;
      {
        std::lock_guard<std::mutex> lock(st->gate->mu);
        if (!st->done) {
          st->done = true;
          st->error = std::make_exception_ptr(
              nve::host::DirectError(NVE_MOD_CANCELLED, "Qt main-thread invocation dropped"));
          notify = true;
        }
      }
      if (notify) st->gate->cv.notify_all();
    }
  };

  // Transfer sole ownership of `notifier` into the queued lambda so `~DropNotifier()` fires
  // immediately if Qt drops the queued event without `gate->close()`.
  auto notifier = std::make_shared<DropNotifier>(call);
  const bool queued = QMetaObject::invokeMethod(
      app,
      [call, notifier = std::move(notifier)]() mutable {
        if (!call->abandoned.load(std::memory_order_acquire) && !call->gate->is_closed()) {
          try {
            if constexpr (std::is_void_v<R>) {
              call->fn();
            } else {
              call->value.emplace(call->fn());
            }
          } catch (...) {
            call->error = std::current_exception();
          }
          {
            std::lock_guard<std::mutex> lock(call->gate->mu);
            call->done = true;
          }
          call->gate->cv.notify_all();
        }
        notifier.reset();
      },
      Qt::QueuedConnection);

  if (!queued) {
    throw nve::host::DirectError(NVE_MOD_CANCELLED, "Qt QMetaObject::invokeMethod rejected");
  }

  {
    std::unique_lock<std::mutex> lock(gate->mu);
    gate->cv.wait(lock, [&] { return call->done || gate->is_closed_locked(); });
    if (!call->done) {
      call->abandoned.store(true, std::memory_order_release);
      throw nve::host::DirectError(NVE_MOD_CANCELLED, "Qt event loop shutting down");
    }
  }

  if (call->error) std::rethrow_exception(call->error);
  if constexpr (!std::is_void_v<R>) {
    return std::move(*call->value);
  }
}

/// Posts `fn()` asynchronously to the Qt main thread (executes inline if already on the Qt main
/// thread). If the gate is closed or the queued event is dropped before running, invokes
/// `on_aborted()` once.
template <typename Fn, typename AbortFn>
void post_to_qt_main(const std::shared_ptr<UiDispatchGate>& gate, Fn&& fn, AbortFn&& on_aborted) {
  if (gate == nullptr) {
    on_aborted();
    return;
  }
  if (is_on_qt_main_thread(*gate)) {
    if (gate->is_closed()) {
      on_aborted();
      return;
    }
    std::forward<Fn>(fn)();
    return;
  }
  QCoreApplication* app = QCoreApplication::instance();
  if (app == nullptr || gate->is_closed()) {
    on_aborted();
    return;
  }

  struct PostState {
    std::shared_ptr<UiDispatchGate> gate;
    std::decay_t<Fn> fn;
    std::decay_t<AbortFn> on_aborted;
    std::atomic<bool> ran{false};

    PostState(std::shared_ptr<UiDispatchGate> g, Fn&& f, AbortFn&& a)
        : gate(std::move(g)), fn(std::forward<Fn>(f)), on_aborted(std::forward<AbortFn>(a)) {}

    ~PostState() {
      if (!ran.exchange(true, std::memory_order_acq_rel)) {
        on_aborted();
      }
    }
  };

  auto st = std::make_shared<PostState>(gate, std::forward<Fn>(fn), std::forward<AbortFn>(on_aborted));
  const bool queued = QMetaObject::invokeMethod(
      app,
      [st]() mutable {
        if (!st->ran.exchange(true, std::memory_order_acq_rel)) {
          if (st->gate->is_closed()) {
            st->on_aborted();
          } else {
            st->fn();
          }
        }
      },
      Qt::QueuedConnection);
  if (!queued) {
    if (!st->ran.exchange(true, std::memory_order_acq_rel)) {
      st->on_aborted();
    }
  }
}

}  // namespace nve::os_modules
