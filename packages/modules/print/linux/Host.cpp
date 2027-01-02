#include <nv/print/provider.hpp>
#include <nv/host/cancel_tracker.hpp>

#if defined(NV_HAS_GIO) && NV_HAS_GIO
#include <fcntl.h>
#include <gio/gio.h>
#include <gio/gunixfdlist.h>
#include <unistd.h>
#include <atomic>
#include <cstdio>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace nv::print {
namespace {
constexpr auto kPortalBus = "org.freedesktop.portal.Desktop";
constexpr auto kPortalPath = "/org/freedesktop/portal/desktop";
constexpr auto kPortalIface = "org.freedesktop.portal.Print";
constexpr auto kRequestIface = "org.freedesktop.portal.Request";
constexpr guint kPortalTimeoutSec = 120;

struct PortalResponse {
  uint32_t code = 2;
  uint32_t token = 0;
  bool done = false;
  bool timed_out = false;
};

struct SharedState {
  std::mutex mu;
  uint64_t active_id = 0;
  GCancellable* active_cancel = nullptr;
  GDBusConnection* active_bus = nullptr;
  std::string active_req_path;

  ~SharedState() { g_clear_object(&active_cancel); g_clear_object(&active_bus); }

  void abort_active(std::optional<uint64_t> only_id) {
    GCancellable* cancel_copy = nullptr;
    GDBusConnection* bus_copy = nullptr;
    std::string req_path;
    {
      std::lock_guard lock(mu);
      if (only_id && active_id != *only_id) return;
      if (active_cancel) cancel_copy = static_cast<GCancellable*>(g_object_ref(active_cancel));
      if (active_bus && !active_req_path.empty()) {
        bus_copy = static_cast<GDBusConnection*>(g_object_ref(active_bus));
        req_path = active_req_path;
      }
    }
    if (bus_copy && !req_path.empty()) {
      g_dbus_connection_call(bus_copy, kPortalBus, req_path.c_str(), kRequestIface, "Close",
                             nullptr, nullptr, G_DBUS_CALL_FLAGS_NONE, 2000, nullptr, nullptr, nullptr);
      g_object_unref(bus_copy);
    }
    if (cancel_copy) { g_cancellable_cancel(cancel_copy); g_object_unref(cancel_copy); }
  }
};

int write_temp_fd(std::span<const uint8_t> data) {
  char tmpl[] = "/tmp/nv-print-XXXXXX";
  int fd = mkstemp(tmpl);
  if (fd < 0) return -1;
  unlink(tmpl);
  for (size_t off = 0; off < data.size();) {
    ssize_t n = write(fd, data.data() + off, data.size() - off);
    if (n <= 0) { close(fd); return -1; }
    off += static_cast<size_t>(n);
  }
  if (lseek(fd, 0, SEEK_SET) < 0) { close(fd); return -1; }
  return fd;
}

std::string predicted_request_path(GDBusConnection* bus, const std::string& token) {
  const char* unique = g_dbus_connection_get_unique_name(bus);
  std::string sender = unique ? unique : "";
  if (!sender.empty() && sender[0] == ':') sender.erase(0, 1);
  for (char& ch : sender) if (ch == '.') ch = '_';
  return "/org/freedesktop/portal/desktop/request/" + sender + "/" + token;
}

int32_t call_portal_pdf(const std::shared_ptr<SharedState>& state, uint64_t id,
                        const hybrid::PrintOptions& opts, std::span<const uint8_t> pdf,
                        GCancellable* cancellable, hybrid::PrintResult& out) {
  g_autoptr(GDBusConnection) bus = g_bus_get_sync(G_BUS_TYPE_SESSION, cancellable, nullptr);
  if (!bus) return NV_MOD_UNSUPPORTED;
  const int fd = write_temp_fd(pdf);
  if (fd < 0) return NV_MOD_IO_ERROR;

  static std::atomic<uint64_t> seq{1};
  const std::string handle_token =
      "nv_print_" + std::to_string(getpid()) + "_" + std::to_string(seq.fetch_add(1, std::memory_order_relaxed));
  const std::string req_path = predicted_request_path(bus, handle_token);
  {
    std::lock_guard lock(state->mu);
    if (state->active_id == id) {
      g_clear_object(&state->active_bus);
      state->active_bus = static_cast<GDBusConnection*>(g_object_ref(bus));
      state->active_req_path = req_path;
    }
  }

  g_autoptr(GMainContext) ctx = g_main_context_new();
  g_main_context_push_thread_default(ctx);
  PortalResponse prep_res{};
  auto on_prep = +[](GDBusConnection*, const char*, const char*, const char*, const char*, GVariant* params, gpointer data) {
    auto* r = static_cast<PortalResponse*>(data);
    g_autoptr(GVariant) dict = nullptr;
    g_variant_get(params, "(u@a{sv})", &r->code, &dict);
    if (dict) g_variant_lookup(dict, "token", "u", &r->token);
    r->done = true;
  };
  // Subscribe to predicted Request::Response path BEFORE calling PreparePrint (zero race).
  const guint sub = g_dbus_connection_signal_subscribe(
      bus, kPortalBus, kRequestIface, "Response", req_path.c_str(), nullptr,
      G_DBUS_SIGNAL_FLAGS_NONE, on_prep, &prep_res, nullptr);

  GVariantBuilder settings_b, page_b, opts_b;
  g_variant_builder_init(&settings_b, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&settings_b, "{sv}", "n-copies", g_variant_new_string(std::to_string(opts.copies).c_str()));
  g_variant_builder_add(&settings_b, "{sv}", "orientation",
      g_variant_new_string(opts.orientation == hybrid::Orientation::Landscape ? "landscape" : "portrait"));
  g_variant_builder_add(&settings_b, "{sv}", "duplex",
      g_variant_new_string(opts.duplex == hybrid::DuplexMode::LongEdge ? "duplex"
                         : opts.duplex == hybrid::DuplexMode::ShortEdge ? "tumble" : "simplex"));
  g_variant_builder_init(&page_b, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_init(&opts_b, G_VARIANT_TYPE("a{sv}"));
  g_variant_builder_add(&opts_b, "{sv}", "handle_token", g_variant_new_string(handle_token.c_str()));
  const std::string title = opts.jobName.empty() ? "Document" : opts.jobName;

  g_autoptr(GVariant) prep_call = g_dbus_connection_call_sync(
      bus, kPortalBus, kPortalPath, kPortalIface, "PreparePrint",
      g_variant_new("(ss@a{sv}@a{sv}@a{sv})", "", title.c_str(),
                    g_variant_builder_end(&settings_b), g_variant_builder_end(&page_b),
                    g_variant_builder_end(&opts_b)),
      G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE, 30000, cancellable, nullptr);
  if (!prep_call) {
    g_dbus_connection_signal_unsubscribe(bus, sub);
    close(fd);
    g_main_context_pop_thread_default(ctx);
    return g_cancellable_is_cancelled(cancellable) ? NV_MOD_CANCELLED : NV_MOD_UNSUPPORTED;
  }

  g_autoptr(GSource) timeout = g_timeout_source_new_seconds(kPortalTimeoutSec);
  g_source_set_callback(timeout, [](gpointer d) -> gboolean {
    auto* r = static_cast<PortalResponse*>(d);
    r->timed_out = true; r->done = true;
    return G_SOURCE_REMOVE;
  }, &prep_res, nullptr);
  g_source_attach(timeout, ctx);
  const gulong wake = g_cancellable_connect(cancellable, G_CALLBACK(+[](GCancellable*, gpointer d) {
    g_main_context_wakeup(static_cast<GMainContext*>(d));
  }), ctx, nullptr);
  while (!prep_res.done && !g_cancellable_is_cancelled(cancellable)) g_main_context_iteration(ctx, true);
  g_cancellable_disconnect(cancellable, wake);
  g_source_destroy(timeout);
  g_dbus_connection_signal_unsubscribe(bus, sub);

  if (g_cancellable_is_cancelled(cancellable) || prep_res.timed_out) {
    close(fd); g_main_context_pop_thread_default(ctx); return NV_MOD_CANCELLED;
  }
  if (prep_res.code != 0) {
    close(fd); g_main_context_pop_thread_default(ctx);
    out.outcome = hybrid::PrintOutcome::Cancelled;
    return NV_MOD_OK;
  }

  g_autoptr(GUnixFDList) fd_list = g_unix_fd_list_new();
  const gint fd_idx = g_unix_fd_list_append(fd_list, fd, nullptr);
  close(fd);
  if (fd_idx < 0) { g_main_context_pop_thread_default(ctx); return NV_MOD_IO_ERROR; }

  GVariantBuilder print_opts;
  g_variant_builder_init(&print_opts, G_VARIANT_TYPE("a{sv}"));
  if (prep_res.token != 0) g_variant_builder_add(&print_opts, "{sv}", "token", g_variant_new_uint32(prep_res.token));

  g_autoptr(GVariant) print_call = g_dbus_connection_call_with_unix_fd_list_sync(
      bus, kPortalBus, kPortalPath, kPortalIface, "Print",
      g_variant_new("(ssh@a{sv})", "", title.c_str(), fd_idx, g_variant_builder_end(&print_opts)),
      G_VARIANT_TYPE("(o)"), G_DBUS_CALL_FLAGS_NONE, 30000, fd_list, nullptr, cancellable, nullptr);
  g_main_context_pop_thread_default(ctx);
  if (!print_call) return g_cancellable_is_cancelled(cancellable) ? NV_MOD_CANCELLED : NV_MOD_IO_ERROR;
  out.outcome = hybrid::PrintOutcome::Queued;
  out.jobId = title;
  return NV_MOD_OK;
}

class PortalPrintHost final : public hybrid::PrintProvider {
  std::shared_ptr<host::CancelTracker> tracker_ = std::make_shared<host::CancelTracker>();
  std::shared_ptr<SharedState> state_ = std::make_shared<SharedState>();

 public:
  ~PortalPrintHost() override { tracker_->mark_destroyed(); state_->abort_active(std::nullopt); }
  hybrid::PrintCapabilities capabilities(NvSurfaceToken) override { return {true, true, false, false, true, true}; }
  void printCurrent(NvSurfaceToken, uint64_t, const hybrid::PrintOptions&, std::function<void(int32_t, hybrid::PrintResult)> done) override { done(NV_MOD_UNSUPPORTED, {}); }
  void printHtml(NvSurfaceToken, uint64_t, std::string_view, const hybrid::PrintOptions&, std::function<void(int32_t, hybrid::PrintResult)> done) override { done(NV_MOD_UNSUPPORTED, {}); }
  void printPdf(NvSurfaceToken, uint64_t id, nv::host::ByteView pdf,
                const hybrid::PrintOptions& opts, std::function<void(int32_t, hybrid::PrintResult)> done) override {
    if (!is_valid_pdf(pdf) || !is_valid_options(opts)) { done(NV_MOD_INVALID_ARG, {}); return; }
    auto flag = tracker_->register_or_suppress(id);
    if (!flag) return;
    GCancellable* cancellable = g_cancellable_new();
    {
      std::lock_guard lock(state_->mu);
      if (state_->active_id != 0) { g_object_unref(cancellable); done(NV_MOD_INVALID_ARG, {}); return; }
      state_->active_id = id;
      state_->active_cancel = static_cast<GCancellable*>(g_object_ref(cancellable));
    }
    std::vector<uint8_t> owned(pdf.data(), pdf.data() + pdf.size());
    std::thread([state = state_, tracker = tracker_, id, flag, opts, bytes = std::move(owned), cancellable, done = std::move(done)]() mutable {
      hybrid::PrintResult res{hybrid::PrintOutcome::Cancelled, std::nullopt};
      const int32_t status = call_portal_pdf(state, id, opts, bytes, cancellable, res);
      {
        std::lock_guard lock(state->mu);
        if (state->active_id == id) {
          state->active_id = 0; state->active_req_path.clear();
          g_clear_object(&state->active_cancel); g_clear_object(&state->active_bus);
        }
      }
      g_object_unref(cancellable);
      if (!tracker->finish_and_check_suppressed(id, flag)) done(status, std::move(res));
    }).detach();
  }
  void cancelActive(NvSurfaceToken) override { state_->abort_active(std::nullopt); }
  void cancel(NvSurfaceToken, uint64_t id) override { tracker_->cancel(id); state_->abort_active(id); }
};
}  // namespace

std::unique_ptr<hybrid::PrintProvider> make_linux_host(NvDirectEventSink) { return std::make_unique<PortalPrintHost>(); }
}  // namespace nv::print
#else
namespace nv::print {
std::unique_ptr<hybrid::PrintProvider> make_linux_host(NvDirectEventSink) { return std::make_unique<PrintUnavailable>(); }
}  // namespace nv::print
#endif
