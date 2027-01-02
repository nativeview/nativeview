#include <nv/biometrics/provider.hpp>
#include <nv/host/cancel_tracker.hpp>
#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <gio/gio.h>
#include <thread>

namespace nv::biometrics {
using hybrid::Authenticator;
using hybrid::Availability;
namespace {
constexpr auto service = "net.reactivated.Fprint";
constexpr auto device = "net.reactivated.Fprint.Device";
struct Session {
  GCancellable* cancel = g_cancellable_new();
  GDBusConnection* bus = nullptr;
  std::string path;
  bool done = false;
  bool matched = false;
  bool timed_out = false;
  ~Session() {
    g_clear_object(&bus);
    g_object_unref(cancel);
  }

  GVariant* call(const char* method, GVariant* args = nullptr, bool cleanup = false) {
    return g_dbus_connection_call_sync(bus, service, path.c_str(), device, method, args, nullptr,
        G_DBUS_CALL_FLAGS_ALLOW_INTERACTIVE_AUTHORIZATION, 30000, cleanup ? nullptr : cancel, nullptr);
  }

  Availability detect() {
    bus = g_bus_get_sync(G_BUS_TYPE_SYSTEM, cancel, nullptr);
    if (!bus) return Availability::Unavailable;
    g_autoptr(GVariant) result = g_dbus_connection_call_sync(bus, service,
        "/net/reactivated/Fprint/Manager", "net.reactivated.Fprint.Manager", "GetDefaultDevice",
        nullptr, G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE, 5000, cancel, nullptr);
    if (!result) return Availability::Unavailable;
    const char* object = nullptr;
    g_variant_get(result, "(&o)", &object);
    path = object;
    g_autoptr(GError) error = nullptr;
    g_autoptr(GVariant) list = g_dbus_connection_call_sync(bus, service, path.c_str(), device,
        "ListEnrolledFingers", g_variant_new("(s)", ""), G_VARIANT_TYPE("(as)"), G_DBUS_CALL_FLAGS_NONE,
        5000, cancel, &error);
    if (!list) {
      g_autofree char* name = g_dbus_error_get_remote_error(error);
      return g_strcmp0(name, "net.reactivated.Fprint.Error.NoEnrolledPrints") == 0
          ? Availability::NotEnrolled : Availability::UnknownEnrollment;
    }
    g_autoptr(GVariant) fingers = g_variant_get_child_value(list, 0);
    return g_variant_n_children(fingers) ? Availability::Available : Availability::NotEnrolled;
  }

  static void status(GDBusConnection*, const char*, const char*, const char*, const char*, GVariant* args, void* data) {
    auto& session = *static_cast<Session*>(data);
    const char* result = nullptr;
    gboolean terminal = false;
    g_variant_get(args, "(&sb)", &result, &terminal);
    if (terminal && !session.done) {
      session.matched = g_str_equal(result, "verify-match");
      session.done = true;
    }
  }

  int32_t verify() {
    const auto available = detect();
    if (available == Availability::Unavailable) return NV_MOD_UNSUPPORTED;
    if (available == Availability::NotEnrolled) return NV_MOD_NOT_FOUND;
    g_autoptr(GVariant) claim = call("Claim", g_variant_new("(s)", ""));
    if (!claim) return NV_MOD_PERMISSION_DENIED;
    g_autoptr(GMainContext) context = g_main_context_new();
    g_main_context_push_thread_default(context);
    const auto subscription = g_dbus_connection_signal_subscribe(bus, service, device, "VerifyStatus",
        path.c_str(), nullptr, G_DBUS_SIGNAL_FLAGS_NONE, status, this, nullptr);
    g_autoptr(GVariant) started = call("VerifyStart", g_variant_new("(s)", "any"));
    if (started) {
      g_autoptr(GSource) timeout = g_timeout_source_new_seconds(60);
      g_source_set_callback(timeout, [](void* data) -> gboolean {
        static_cast<Session*>(data)->timed_out = true;
        static_cast<Session*>(data)->done = true;
        return G_SOURCE_REMOVE;
      }, this, nullptr);
      g_source_attach(timeout, context);
      const auto wake = g_cancellable_connect(cancel, G_CALLBACK(+[](GCancellable*, gpointer data) {
        g_main_context_wakeup(static_cast<GMainContext*>(data));
      }), context, nullptr);
      while (!done && !g_cancellable_is_cancelled(cancel)) g_main_context_iteration(context, true);
      g_cancellable_disconnect(cancel, wake);
      g_source_destroy(timeout);
      g_autoptr(GVariant) stopped = call("VerifyStop", nullptr, true);
      (void)stopped;
    }
    g_dbus_connection_signal_unsubscribe(bus, subscription);
    g_main_context_pop_thread_default(context);
    g_autoptr(GVariant) released = call("Release", nullptr, true);
    (void)released;
    if (timed_out) return NV_MOD_CANCELLED;
    return started ? NV_MOD_OK : NV_MOD_IO_ERROR;
  }
};

struct Pending {
  std::mutex mutex;
  std::shared_ptr<Session> current;
  uint64_t id = 0;
};

class Fingerprint final : public LocalProvider {
  std::shared_ptr<host::CancelTracker> probes_ = std::make_shared<host::CancelTracker>();
  std::shared_ptr<Pending> pending_ = std::make_shared<Pending>();
  void stop(std::optional<uint64_t> id, bool suppress) {
    std::shared_ptr<Session> session;
    {
      std::lock_guard lock(pending_->mutex);
      if (id && *id != pending_->id) return;
      session = pending_->current;
      if (suppress) pending_->current.reset();
    }
    if (session) g_cancellable_cancel(session->cancel);
  }

 public:
  ~Fingerprint() override { probes_->mark_destroyed(); stop({}, true); }
  void probe(NvSurfaceToken, uint64_t id, Authenticator kind, Done<Availability> done) override {
    auto flag = probes_->register_or_suppress(id);
    if (!flag) return;
    std::thread([kind, id, flag, probes = probes_, done = std::move(done)] {
      const auto value = kind == Authenticator::Fingerprint ? Session{}.detect() : Availability::Unavailable;
      if (!probes->finish_and_check_suppressed(id, flag)) done(NV_MOD_OK, value);
    }).detach();
  }
  void authenticate(NvSurfaceToken, uint64_t id, std::string_view reason, bool allowDeviceCredential, Done<bool> done) override {
    // A generic polkit action can be authorized without a fresh user challenge.
    // Keep local authentication fingerprint-only even if a fallback is allowed.
    (void)allowDeviceCredential;
    auto session = std::make_shared<Session>();
    {
      std::unique_lock lock(pending_->mutex);
      if (pending_->current || reason.find_first_not_of(" \t\r\n") == std::string_view::npos) {
        lock.unlock();
        done(NV_MOD_INVALID_ARG, false);
        return;
      }
      pending_->current = session;
      pending_->id = id;
    }
    std::thread([pending = pending_, session, done = std::move(done)] {
      auto result = session->verify();
      {
        std::lock_guard lock(pending->mutex);
        if (pending->current != session) return;
        pending->current.reset();
      }
      if (g_cancellable_is_cancelled(session->cancel)) result = NV_MOD_CANCELLED;
      done(result, result == NV_MOD_OK && session->matched);
    }).detach();
  }
  void abort(NvSurfaceToken) override { stop({}, false); }
  void cancel(NvSurfaceToken, uint64_t id) override { probes_->cancel(id); stop(id, true); }
};
}  // namespace

std::unique_ptr<hybrid::BiometricsProvider> make_linux_host(NvDirectEventSink) { return std::make_unique<Fingerprint>(); }
}  // namespace nv::biometrics
#else
namespace nv::biometrics {
std::unique_ptr<hybrid::BiometricsProvider> make_linux_host(NvDirectEventSink) {
  return std::make_unique<BiometricsUnavailable>();
}
}  // namespace nv::biometrics
#endif
