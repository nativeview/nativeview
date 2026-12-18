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

}  // namespace nv::web_auth_detail
