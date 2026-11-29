// GTK4 / GLib UI-thread marshaling helpers for Direct-FFI OS module leaves.
#pragma once

#include "ui_dispatch_gate.hpp"

#include <gio/gio.h>
#include <glib.h>
#include <nve/host/direct_hybrid.hpp>

#include <atomic>
#include <exception>
#include <memory>
#include <optional>
#include <type_traits>
#include <utility>

namespace nve::os_modules {

/// Returns `true` when executing on the recorded GTK UI thread or owning the default `GMainContext`.
[[nodiscard]] inline bool is_on_gtk_main_thread(const UiDispatchGate& gate) noexcept {
  if (gate.is_recorded_ui_thread()) return true;
  GMainContext* def = g_main_context_default();
  return def != nullptr && g_main_context_is_owner(def) != FALSE;
}

/// Enqueues a one-shot callback onto the default `GMainContext` without acquiring it on the
/// caller's thread. Unlike `g_main_context_invoke_full()` — which acquires an unowned default
/// context and invokes the callback synchronously on the calling worker thread — attaching a
/// `GSource` guarantees execution strictly on the GTK main thread iterating the default context.
inline void enqueue_on_gtk_main(
    GSourceFunc fn, gpointer user_data, GDestroyNotify destroy_notify) noexcept {
  GSource* src = g_idle_source_new();
  g_source_set_priority(src, G_PRIORITY_DEFAULT);
  g_source_set_callback(src, fn, user_data, destroy_notify);
  g_source_attach(src, g_main_context_default());
  g_source_unref(src);
}

/// Runs `fn()` synchronously on the GTK main thread. Executes inline with zero overhead when already
/// on the GTK UI thread; otherwise enqueues a `GSource` on the default `GMainContext` and aborts
/// cleanly with `NVE_MOD_CANCELLED` if `gate` closes before execution completes.
template <typename Fn>
auto run_sync_on_gtk_main(const std::shared_ptr<UiDispatchGate>& gate, Fn&& fn)
    -> std::invoke_result_t<Fn> {
  using R = std::invoke_result_t<Fn>;
  if (gate == nullptr) {
    throw nve::host::DirectError(NVE_MOD_CANCELLED, "GTK dispatch gate unavailable");
  }
  if (is_on_gtk_main_thread(*gate)) {
    return std::forward<Fn>(fn)();
  }
  if (gate->is_closed()) {
    throw nve::host::DirectError(NVE_MOD_CANCELLED, "GTK main loop shutting down");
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
  auto* holder = new std::shared_ptr<CallState>(call);

  const auto invoke_cb = [](gpointer user_data) -> gboolean {
    auto* ptr = static_cast<std::shared_ptr<CallState>*>(user_data);
    const auto& st = *ptr;
    if (st->abandoned.load(std::memory_order_acquire) || st->gate->is_closed()) {
      return G_SOURCE_REMOVE;
    }
    try {
      if constexpr (std::is_void_v<R>) {
        st->fn();
      } else {
        st->value.emplace(st->fn());
      }
    } catch (...) {
      st->error = std::current_exception();
    }
    {
      std::lock_guard<std::mutex> lock(st->gate->mu);
      st->done = true;
    }
    st->gate->cv.notify_all();
    return G_SOURCE_REMOVE;
  };

  const auto destroy_cb = [](gpointer user_data) {
    std::unique_ptr<std::shared_ptr<CallState>> ptr(
        static_cast<std::shared_ptr<CallState>*>(user_data));
    const auto& st = *ptr;
    bool notify = false;
    {
      std::lock_guard<std::mutex> lock(st->gate->mu);
      if (!st->done) {
        st->done = true;
        st->error = std::make_exception_ptr(
            nve::host::DirectError(NVE_MOD_CANCELLED, "GTK main-loop invocation dropped"));
        notify = true;
      }
    }
    if (notify) st->gate->cv.notify_all();
  };

  enqueue_on_gtk_main(invoke_cb, holder, destroy_cb);

  {
    std::unique_lock<std::mutex> lock(gate->mu);
    gate->cv.wait(lock, [&] { return call->done || gate->is_closed_locked(); });
    if (!call->done) {
      call->abandoned.store(true, std::memory_order_release);
      throw nve::host::DirectError(NVE_MOD_CANCELLED, "GTK main loop shutting down");
    }
  }

  if (call->error) std::rethrow_exception(call->error);
  if constexpr (!std::is_void_v<R>) {
    return std::move(*call->value);
  }
}

/// Posts `fn()` asynchronously to the GTK main thread (executes inline if already on the GTK UI
/// thread). If the gate is closed or the queued GSource is dropped before executing, invokes
/// `on_aborted()` once (when non-empty).
template <typename Fn, typename AbortFn>
void post_to_gtk_main(const std::shared_ptr<UiDispatchGate>& gate, Fn&& fn, AbortFn&& on_aborted) {
  if (gate == nullptr) {
    on_aborted();
    return;
  }
  if (is_on_gtk_main_thread(*gate)) {
    if (gate->is_closed()) {
      on_aborted();
      return;
    }
    std::forward<Fn>(fn)();
    return;
  }
  if (gate->is_closed()) {
    on_aborted();
    return;
  }

  struct PostState {
    std::shared_ptr<UiDispatchGate> gate;
    std::decay_t<Fn> fn;
    std::decay_t<AbortFn> on_aborted;
    bool ran = false;
  };

  auto* st = new PostState{gate, std::forward<Fn>(fn), std::forward<AbortFn>(on_aborted), false};

  const auto invoke_cb = [](gpointer user_data) -> gboolean {
    auto* p = static_cast<PostState*>(user_data);
    p->ran = true;
    if (p->gate->is_closed()) {
      p->on_aborted();
    } else {
      p->fn();
    }
    return G_SOURCE_REMOVE;
  };

  const auto destroy_cb = [](gpointer user_data) {
    std::unique_ptr<PostState> p(static_cast<PostState*>(user_data));
    if (!p->ran) {
      p->on_aborted();
    }
  };

  enqueue_on_gtk_main(invoke_cb, st, destroy_cb);
}

/// Cancels a `GCancellable` bound to a GTK/GDK async UI operation on the GTK main thread.
/// `g_cancellable_cancel()` synchronously emits `GCancellable::cancelled` on the calling thread,
/// which in GTK4 (`GtkFileDialog`, `GdkClipboard`) runs native dialog/surface teardown (e.g.
/// AppKit `NSSavePanel` on macOS or Wayland/X11 window ops on Linux) and traps if called off-thread.
inline void cancel_g_cancellable_on_gtk_main(
    const std::shared_ptr<UiDispatchGate>& gate, GCancellable* cancellable) noexcept {
  if (cancellable == nullptr) return;
  if (gate != nullptr && is_on_gtk_main_thread(*gate)) {
    g_cancellable_cancel(cancellable);
    return;
  }
  g_object_ref(cancellable);
  enqueue_on_gtk_main(
      [](gpointer user_data) -> gboolean {
        g_cancellable_cancel(G_CANCELLABLE(user_data));
        return G_SOURCE_REMOVE;
      },
      cancellable,
      &g_object_unref);
}

}  // namespace nve::os_modules
