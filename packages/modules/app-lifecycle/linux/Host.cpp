#include <nv/app_lifecycle/provider.hpp>

#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <gio/gio.h>

#include <memory>
#include <mutex>
#include <string_view>

namespace nv::app_lifecycle {

class LinuxLifecycleHost final : public hybrid::AppLifecycleProvider {
 private:
  static hybrid::LifecycleCapabilities make_caps() {
    hybrid::LifecycleCapabilities c{};
    c.supportsVisibility = true; c.supportsPageTransition = true; c.supportsBeforeUnload = false;
    return c;
  }

  struct Core final : LifecycleCache {
    explicit Core(NvDirectEventSink sink) : LifecycleCache(sink, make_caps()) {}
    void emit_initial() { emit_state(state({})); }
    using LifecycleCache::transition;
  };

  struct CallbackState {
    std::mutex mu;
    bool alive = true;
    std::shared_ptr<Core> core;
    GDBusProxy* proxy = nullptr;
    gulong signal_id = 0;
  };

  static void on_signal(GDBusProxy*, gchar*, gchar* name, GVariant* params, gpointer data) {
    if (!name || std::string_view(name) != "ActiveChanged") return;
    if (!params || !g_variant_is_of_type(params, G_VARIANT_TYPE("(b)"))) return;
    gboolean locked = FALSE; g_variant_get(params, "(b)", &locked);
    auto* sp = static_cast<std::shared_ptr<CallbackState>*>(data);
    std::shared_ptr<Core> core;
    { std::lock_guard lock((*sp)->mu); if (!(*sp)->alive) return; core = (*sp)->core; }
    if (!core) return;
    if (locked) core->transition(hybrid::AppState::Background, hybrid::VisibilityState::Hidden, true, hybrid::PageTransitionKind::PageHide, false);
    else core->transition(hybrid::AppState::Active, hybrid::VisibilityState::Visible, true, hybrid::PageTransitionKind::PageShow, false);
  }

  std::shared_ptr<Core> core_;
  std::shared_ptr<CallbackState> cb_state_;
  GCancellable* cancellable_ = nullptr;

 public:
  explicit LinuxLifecycleHost(NvDirectEventSink sink)
      : core_(std::make_shared<Core>(sink)), cb_state_(std::make_shared<CallbackState>()) {
    cb_state_->core = core_;
    cancellable_ = g_cancellable_new();
    auto* handle = new std::shared_ptr<CallbackState>(cb_state_);
    g_dbus_proxy_new_for_bus(
        G_BUS_TYPE_SESSION, G_DBUS_PROXY_FLAGS_DO_NOT_AUTO_START, nullptr,
        "org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver",
        "org.freedesktop.ScreenSaver", cancellable_,
        [](GObject*, GAsyncResult* result, gpointer data) {
          std::unique_ptr<std::shared_ptr<CallbackState>> sp(
              static_cast<std::shared_ptr<CallbackState>*>(data));
          GDBusProxy* proxy = g_dbus_proxy_new_for_bus_finish(result, nullptr);
          if (!proxy) return;
          std::lock_guard lock((*sp)->mu);
          if (!(*sp)->alive || !(*sp)->core) { g_object_unref(proxy); return; }
          (*sp)->proxy = proxy;
          auto* sig_state = new std::shared_ptr<CallbackState>(*sp);
          (*sp)->signal_id = g_signal_connect_data(
              proxy, "g-signal", G_CALLBACK(on_signal), sig_state,
              [](gpointer p, GClosure*) { delete static_cast<std::shared_ptr<CallbackState>*>(p); },
              static_cast<GConnectFlags>(0));
        },
        handle);
    core_->emit_initial();
  }

  ~LinuxLifecycleHost() override {
    if (cancellable_) { g_cancellable_cancel(cancellable_); g_object_unref(cancellable_); cancellable_ = nullptr; }
    GDBusProxy* proxy = nullptr; gulong sig = 0;
    {
      std::lock_guard lock(cb_state_->mu);
      cb_state_->alive = false; cb_state_->core.reset();
      proxy = cb_state_->proxy; sig = cb_state_->signal_id;
      cb_state_->proxy = nullptr; cb_state_->signal_id = 0;
    }
    if (proxy) { if (sig) g_signal_handler_disconnect(proxy, sig); g_object_unref(proxy); }
  }

  hybrid::LifecycleCapabilities capabilities(NvSurfaceToken s) override { return core_->capabilities(s); }
  hybrid::LifecycleSnapshot state(NvSurfaceToken s) override { return core_->state(s); }
  uint64_t registerUnloadGuard(NvSurfaceToken s, std::string_view r) override { return core_->registerUnloadGuard(s, r); }
  bool unregisterUnloadGuard(NvSurfaceToken s, uint64_t id) override { return core_->unregisterUnloadGuard(s, id); }
  bool scheduleBackgroundTask(NvSurfaceToken s, const hybrid::BackgroundTaskRequest& r) override { return core_->scheduleBackgroundTask(s, r); }
  bool cancelBackgroundTask(NvSurfaceToken s, std::string_view id) override { return core_->cancelBackgroundTask(s, id); }
  void cancelAllBackgroundTasks(NvSurfaceToken s) override { core_->cancelAllBackgroundTasks(s); }
  void completeBackgroundTask(NvSurfaceToken s, uint64_t id, hybrid::BackgroundTaskOutcome o) override { core_->completeBackgroundTask(s, id, o); }
};

std::unique_ptr<hybrid::AppLifecycleProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<LinuxLifecycleHost>(sink);
}

}  // namespace nv::app_lifecycle
#else
namespace nv::app_lifecycle {
std::unique_ptr<hybrid::AppLifecycleProvider> make_linux_host(NvDirectEventSink sink) {
  hybrid::LifecycleCapabilities c{};
  c.supportsVisibility = true; c.supportsPageTransition = true; c.supportsBeforeUnload = false;
  return std::make_unique<LifecycleCache>(sink, c);
}
}  // namespace nv::app_lifecycle
#endif
