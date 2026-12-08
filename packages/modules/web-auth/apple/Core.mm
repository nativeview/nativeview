#include <nv/web_auth/apple/host.h>

#include <nv/web_auth/apple/core.h>

#include <memory>
#include <string>
#include <utility>

namespace nv::web_auth::apple {

static_assert(NV_WEB_AUTH_APPLE_OK == NV_MOD_OK, "Apple web_auth OK mismatch");
static_assert(NV_WEB_AUTH_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED,
              "Apple web_auth UNSUPPORTED mismatch");
static_assert(NV_WEB_AUTH_APPLE_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Apple web_auth PERMISSION_DENIED mismatch");
static_assert(NV_WEB_AUTH_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG,
              "Apple web_auth INVALID_ARG mismatch");
static_assert(NV_WEB_AUTH_APPLE_CANCELLED == NV_MOD_CANCELLED,
              "Apple web_auth CANCELLED mismatch");
static_assert(NV_WEB_AUTH_APPLE_IO_ERROR == NV_MOD_IO_ERROR,
              "Apple web_auth IO_ERROR mismatch");
static_assert(NV_WEB_AUTH_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Apple web_auth INTERNAL_ERROR mismatch");

namespace {

using nv::web_auth_detail::AuthCancelTracker;
using nv::web_auth_detail::bytes_or_null;
using nv::web_auth_detail::throw_if_status_error;
using nv::web_auth_detail::validate_request;

struct AuthCallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<AuthCancelTracker> tracker;
  std::shared_ptr<std::atomic<bool>> cancelled;
  std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done;
};

void on_apple_auth_done(void* ctx, int32_t status, uint8_t outcome_raw,
                        const uint8_t* cb_url, size_t cb_url_len) {
  if (ctx == nullptr) return;
  std::unique_ptr<AuthCallbackState> state(static_cast<AuthCallbackState*>(ctx));
  if (state->tracker->finish_and_check_suppressed(state->request_id, state->cancelled)) {
    return;
  }
  nv::hybrid::WebAuthResult result{};
  result.outcome = nv::hybrid::is_valid_WebAuthOutcome(outcome_raw)
                       ? static_cast<nv::hybrid::WebAuthOutcome>(outcome_raw)
                       : nv::hybrid::WebAuthOutcome::Cancelled;
  if (status == NV_MOD_OK && result.outcome == nv::hybrid::WebAuthOutcome::Completed &&
      cb_url != nullptr && cb_url_len > 0u) {
    result.callbackUrl = std::string(reinterpret_cast<const char*>(cb_url), cb_url_len);
  }
  try {
    if (state->on_done) {
      state->on_done(status, std::move(result));
    }
  } catch (...) {
  }
}

}  // namespace

AppleWebAuthHost::AppleWebAuthHost()
    : cancel_tracker_(std::make_shared<AuthCancelTracker>()) {
  raw_ = nv_web_auth_apple_create();
}

AppleWebAuthHost::~AppleWebAuthHost() {
  cancel_tracker_->mark_destroyed();
  if (raw_ != nullptr) {
    nv_web_auth_apple_destroy(raw_);
    raw_ = nullptr;
  }
}

bool AppleWebAuthHost::canAuthenticate(NvSurfaceToken /*surface*/) {
  return raw_ != nullptr && nv_web_auth_apple_can_authenticate(raw_) != 0u;
}

void AppleWebAuthHost::authenticate(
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
  auto state = std::make_unique<AuthCallbackState>();
  state->request_id = request_id;
  state->tracker = cancel_tracker_;
  state->cancelled = flag;
  state->on_done = on_done;
  const int32_t rc = nv_web_auth_apple_authenticate(
      raw_,
      bytes_or_null(request.url),
      request.url.size(),
      bytes_or_null(request.callbackScheme),
      request.callbackScheme.size(),
      request.ephemeralSession ? 1u : 0u,
      &on_apple_auth_done,
      state.get());
  if (rc == NV_WEB_AUTH_APPLE_OK) {
    (void)state.release();
  } else {
    if (!cancel_tracker_->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(rc, nv::hybrid::WebAuthResult{});
    }
  }
}

void AppleWebAuthHost::cancelSession(NvSurfaceToken /*surface*/) {
  const int32_t rc = nv_web_auth_apple_cancel(raw_);
  throw_if_status_error(rc, "Apple web_auth cancel_session failed");
}

void AppleWebAuthHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  if (cancel_tracker_->cancel(request_id) && raw_ != nullptr) {
    (void)nv_web_auth_apple_cancel(raw_);
  }
}

}  // namespace nv::web_auth::apple
