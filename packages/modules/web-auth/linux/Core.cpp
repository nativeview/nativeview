#include <nv/web_auth/linux/host.h>

#include <nv/web_auth/linux/core.h>

#include <memory>
#include <string>
#include <utility>

namespace nv::web_auth::linux_host {

static_assert(NV_WEB_AUTH_LINUX_OK == NV_MOD_OK, "Linux web_auth OK mismatch");
static_assert(NV_WEB_AUTH_LINUX_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Linux web_auth UNSUPPORTED mismatch");
static_assert(NV_WEB_AUTH_LINUX_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Linux web_auth PERMISSION_DENIED mismatch");
static_assert(NV_WEB_AUTH_LINUX_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Linux web_auth INVALID_ARG mismatch");
static_assert(NV_WEB_AUTH_LINUX_CANCELLED == NV_MOD_CANCELLED,
              "Linux web_auth CANCELLED mismatch");
static_assert(NV_WEB_AUTH_LINUX_IO_ERROR == NV_MOD_IO_ERROR,
              "Linux web_auth IO_ERROR mismatch");
static_assert(NV_WEB_AUTH_LINUX_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Linux web_auth INTERNAL_ERROR mismatch");

namespace {

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::web_auth_detail::validate_request;

}  // namespace

LinuxWebAuthHost::LinuxWebAuthHost()
    : cancel_tracker_(std::make_shared<nv::host::CancelTracker>()) {
  raw_ = nv_web_auth_linux_create();
}

LinuxWebAuthHost::~LinuxWebAuthHost() {
  cancel_tracker_->mark_destroyed();
  if (raw_ != nullptr) {
    nv_web_auth_linux_destroy(raw_);
    raw_ = nullptr;
  }
}

bool LinuxWebAuthHost::canAuthenticate(NvSurfaceToken /*surface*/) {
  return raw_ != nullptr && nv_web_auth_linux_can_authenticate(raw_) != 0u;
}

void LinuxWebAuthHost::authenticate(
    NvSurfaceToken /*surface*/,
    uint64_t request_id,
    const nv::hybrid::WebAuthRequest& request,
    std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) {
  auto flag = cancel_tracker_->register_or_suppress(request_id);
  if (!flag) return;
  if (!validate_request(request)) {
    if (!cancel_tracker_->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(NV_MOD_INVALID_ARG, nv::hybrid::WebAuthResult{});
    }
    return;
  }
  auto state = std::make_unique<nv::web_auth_detail::AuthCallbackState>();
  state->request_id = request_id;
  state->tracker = cancel_tracker_;
  state->cancelled = flag;
  state->on_done = on_done;
  const int32_t rc = nv_web_auth_linux_authenticate(
      raw_,
      bytes_or_null(request.url),
      request.url.size(),
      bytes_or_null(request.callbackScheme),
      request.callbackScheme.size(),
      request.ephemeralSession ? 1u : 0u,
      &nv::web_auth_detail::on_auth_done,
      state.get());
  if (rc == NV_WEB_AUTH_LINUX_OK) {
    (void)state.release();
  } else {
    if (!cancel_tracker_->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(rc, nv::hybrid::WebAuthResult{});
    }
  }
}

void LinuxWebAuthHost::cancelSession(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_web_auth_linux_cancel(raw_);
  throw_if_status_error(rc, "Linux web_auth cancel_session failed");
}

void LinuxWebAuthHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  if (cancel_tracker_->cancel(request_id) && raw_ != nullptr) {
    (void)nv_web_auth_linux_cancel(raw_);
  }
}

namespace {
struct WebAuthLinuxAutoRegister {
  WebAuthLinuxAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::WebAuthProvider>(
        nv::hybrid::WebAuthClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::WebAuthProvider> {
          return std::make_shared<LinuxWebAuthHost>();
        });
  }
};
const WebAuthLinuxAutoRegister g_web_auth_linux_autoregister{};
}  // namespace

}  // namespace nv::web_auth::linux_host

extern "C" void nv_web_auth_linux_autoregister_anchor() noexcept {}
