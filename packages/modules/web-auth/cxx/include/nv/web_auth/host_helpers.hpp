#pragma once

#include <nv/host/cancel_tracker.hpp>
#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/nv_web_auth_policy.generated.h>
#include <nv/web_auth/validation.h>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>

namespace nv::web_auth_detail {

[[nodiscard]] inline bool validate_request(const nv::hybrid::WebAuthRequest& req) noexcept {
  return nv_web_auth_validate_request(
             host::bytes_or_null(req.url), req.url.size(), host::bytes_or_null(req.callbackScheme),
             req.callbackScheme.size()) != 0;
}

/// Heap state of one in-flight `authenticate` call, owned by the OS core's completion callback.
struct AuthCallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  nv::host::CancelTracker::Flag cancelled;
  std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done;
};

/// The OS cores' `authenticate` completion callback (`ctx` is a released `AuthCallbackState`):
/// delivers the result unless the request was cancelled or the host destroyed.
inline void on_auth_done(void* ctx, int32_t status, uint8_t outcome_raw, const uint8_t* cb_url,
                         size_t cb_url_len) {
  if (ctx == nullptr) return;
  std::unique_ptr<AuthCallbackState> state(static_cast<AuthCallbackState*>(ctx));
  if (state->tracker->finish_and_check_suppressed(state->request_id, state->cancelled)) return;
  nv::hybrid::WebAuthResult result{};
  result.outcome = nv::hybrid::is_valid_WebAuthOutcome(outcome_raw)
                       ? static_cast<nv::hybrid::WebAuthOutcome>(outcome_raw)
                       : nv::hybrid::WebAuthOutcome::Cancelled;
  if (status == NV_MOD_OK && result.outcome == nv::hybrid::WebAuthOutcome::Completed &&
      cb_url != nullptr && cb_url_len > 0u) {
    result.callbackUrl = std::string(reinterpret_cast<const char*>(cb_url), cb_url_len);
  }
  try {
    if (state->on_done) state->on_done(status, std::move(result));
  } catch (...) {
  }
}

/// Shared C11-core `authenticate` launcher (cancellation registration, request validation,
/// `AuthCallbackState` ownership handoff, and error-path completion) for Linux and Windows hosts.
template <typename RawHost, typename StartFn>
inline void dispatch_c_authenticate(
    RawHost* raw,
    StartFn start_fn,
    const std::shared_ptr<nv::host::CancelTracker>& cancel_tracker,
    uint64_t request_id,
    const nv::hybrid::WebAuthRequest& request,
    std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) {
  auto flag = cancel_tracker->register_or_suppress(request_id);
  if (!flag) return;
  if (!validate_request(request)) {
    if (!cancel_tracker->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(NV_MOD_INVALID_ARG, nv::hybrid::WebAuthResult{});
    }
    return;
  }
  auto state = std::make_unique<AuthCallbackState>();
  state->request_id = request_id;
  state->tracker = cancel_tracker;
  state->cancelled = flag;
  state->on_done = on_done;
  const int32_t rc = start_fn(
      raw,
      nv::host::bytes_or_null(request.url),
      request.url.size(),
      nv::host::bytes_or_null(request.callbackScheme),
      request.callbackScheme.size(),
      request.ephemeralSession ? uint8_t{1u} : uint8_t{0u},
      &on_auth_done,
      state.get());
  if (rc == NV_MOD_OK) {
    (void)state.release();
  } else if (!cancel_tracker->finish_and_check_suppressed(request_id, flag) && on_done) {
    on_done(rc, nv::hybrid::WebAuthResult{});
  }
}

}  // namespace nv::web_auth_detail
