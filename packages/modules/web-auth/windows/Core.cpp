#include <nv/web_auth/windows/host.h>

#include "core.h"

#include <memory>
#include <string>
#include <utility>

namespace nv::web_auth::windows {

static_assert(NV_WEB_AUTH_WIN_OK == NV_MOD_OK, "Windows web_auth OK mismatch");
static_assert(NV_WEB_AUTH_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Windows web_auth UNSUPPORTED mismatch");
static_assert(NV_WEB_AUTH_WIN_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Windows web_auth PERMISSION_DENIED mismatch");
static_assert(NV_WEB_AUTH_WIN_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Windows web_auth INVALID_ARG mismatch");
static_assert(NV_WEB_AUTH_WIN_CANCELLED == NV_MOD_CANCELLED,
              "Windows web_auth CANCELLED mismatch");
static_assert(NV_WEB_AUTH_WIN_IO_ERROR == NV_MOD_IO_ERROR,
              "Windows web_auth IO_ERROR mismatch");
static_assert(NV_WEB_AUTH_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Windows web_auth INTERNAL_ERROR mismatch");

namespace {

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::web_auth_detail::validate_request;

}  // namespace

WindowsWebAuthHost::WindowsWebAuthHost()
    : cancel_tracker_(std::make_shared<nv::host::CancelTracker>()) {
  raw_ = nv_web_auth_win_create();
}

WindowsWebAuthHost::~WindowsWebAuthHost() {
  cancel_tracker_->mark_destroyed();
  if (raw_ != nullptr) {
    nv_web_auth_win_destroy(raw_);
    raw_ = nullptr;
  }
}

bool WindowsWebAuthHost::canAuthenticate(NvSurfaceToken /*surface*/) {
  return raw_ != nullptr && nv_web_auth_win_can_authenticate(raw_) != 0u;
}

void WindowsWebAuthHost::authenticate(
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
  const int32_t rc = nv_web_auth_win_authenticate(
      raw_,
      bytes_or_null(request.url),
      request.url.size(),
      bytes_or_null(request.callbackScheme),
      request.callbackScheme.size(),
      request.ephemeralSession ? 1u : 0u,
      &nv::web_auth_detail::on_auth_done,
      state.get());
  if (rc == NV_WEB_AUTH_WIN_OK) {
    (void)state.release();
  } else {
    if (!cancel_tracker_->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(rc, nv::hybrid::WebAuthResult{});
    }
  }
}

void WindowsWebAuthHost::cancelSession(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_web_auth_win_cancel(raw_);
  throw_if_status_error(rc, "Windows web_auth cancel_session failed");
}

void WindowsWebAuthHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  if (cancel_tracker_->cancel(request_id) && raw_ != nullptr) {
    (void)nv_web_auth_win_cancel(raw_);
  }
}

namespace {
struct WebAuthWinAutoRegister {
  WebAuthWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::WebAuthProvider>(
        nv::hybrid::WebAuthClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::WebAuthProvider> {
          return std::make_shared<WindowsWebAuthHost>();
        });
  }
};
const WebAuthWinAutoRegister g_web_auth_win_autoregister{};
}  // namespace

}  // namespace nv::web_auth::windows

extern "C" void nv_web_auth_win_autoregister_anchor() noexcept {}
