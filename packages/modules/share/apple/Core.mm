#include <nv/share/apple/host.h>

#include <nv/share/apple/core.h>
#include <nv/share/validation.h>

#include <memory>
#include <string>
#include <utility>

namespace nv::share::apple {

static_assert(NV_SHARE_APPLE_OK == NV_MOD_OK, "Apple share OK mismatch");
static_assert(NV_SHARE_APPLE_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Apple share UNSUPPORTED mismatch");
static_assert(NV_SHARE_APPLE_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Apple share PERMISSION_DENIED mismatch");
static_assert(NV_SHARE_APPLE_INVALID_ARG == NV_MOD_INVALID_ARG, "Apple share INVALID_ARG mismatch");
static_assert(NV_SHARE_APPLE_CANCELLED == NV_MOD_CANCELLED, "Apple share CANCELLED mismatch");
static_assert(NV_SHARE_APPLE_IO_ERROR == NV_MOD_IO_ERROR, "Apple share IO_ERROR mismatch");
static_assert(NV_SHARE_APPLE_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Apple share INTERNAL_ERROR mismatch");

namespace {

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::share_detail::validate_payload_or_throw;

struct ShareCallbackState {
  uint64_t request_id = 0u;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  std::shared_ptr<std::atomic<bool>> cancelled;
  std::function<void(int32_t, nv::hybrid::ShareResult)> on_done;
};

void on_apple_share_done(void* ctx,
                         int32_t status,
                         uint8_t outcome_raw,
                         const uint8_t* activity_type,
                         size_t activity_type_len) {
  if (ctx == nullptr) return;
  std::unique_ptr<ShareCallbackState> state(static_cast<ShareCallbackState*>(ctx));
  if (state->tracker->finish_and_check_suppressed(state->request_id, state->cancelled)) {
    return;
  }
  nv::hybrid::ShareResult result{};
  result.outcome = nv::hybrid::is_valid_ShareOutcome(outcome_raw)
                       ? static_cast<nv::hybrid::ShareOutcome>(outcome_raw)
                       : nv::hybrid::ShareOutcome::Dismissed;
  if (activity_type != nullptr && activity_type_len > 0u) {
    const size_t capped = nv_share_utf8_truncate_len(
        activity_type, activity_type_len, static_cast<size_t>(NV_MAX_SHARE_ACTIVITY_TYPE_BYTES));
    if (capped > 0u) {
      result.activityType = std::string(reinterpret_cast<const char*>(activity_type), capped);
    }
  }
  try {
    if (state->on_done) {
      state->on_done(status, std::move(result));
    }
  } catch (...) {
  }
}

}  // namespace

AppleShareHost::AppleShareHost() = default;

AppleShareHost::~AppleShareHost() {
  NvShareAppleHost* raw = nullptr;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  {
    std::lock_guard<std::mutex> lock(mu_);
    destroyed_ = true;
    raw = raw_.exchange(nullptr, std::memory_order_acq_rel);
    tracker = cancel_tracker_;
  }
  if (tracker) tracker->mark_destroyed();
  if (raw != nullptr) nv_share_apple_destroy(raw);
}

NvShareAppleHost* AppleShareHost::ensure_raw() noexcept {
  if (NvShareAppleHost* existing = raw_.load(std::memory_order_acquire); existing != nullptr) {
    return existing;
  }
  std::lock_guard<std::mutex> lock(mu_);
  if (NvShareAppleHost* existing = raw_.load(std::memory_order_relaxed); existing != nullptr) {
    return existing;
  }
  if (destroyed_) return nullptr;
  NvShareAppleHost* created = nv_share_apple_create();
  raw_.store(created, std::memory_order_release);
  return created;
}

std::shared_ptr<nv::host::CancelTracker> AppleShareHost::ensure_cancel_tracker() {
  std::lock_guard<std::mutex> lock(mu_);
  if (!cancel_tracker_) cancel_tracker_ = std::make_shared<nv::host::CancelTracker>();
  return cancel_tracker_;
}

bool AppleShareHost::canShare(NvSurfaceToken /*surface*/) {
  uint8_t can = 0u;
  const int32_t rc = nv_share_apple_can_share(ensure_raw(), &can);
  throw_if_status_error(rc, "Apple share can_share failed");
  return can != 0u;
}

void AppleShareHost::share(NvSurfaceToken /*surface*/,
                           uint64_t request_id,
                           const nv::hybrid::SharePayload& payload,
                           std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) {
  auto tracker = ensure_cancel_tracker();
  auto flag = tracker->register_or_suppress(request_id);
  if (!flag) return;
  nv::share_detail::FileSlicePack files{};
  try {
    files = validate_payload_or_throw(payload);
  } catch (const nv::host::DirectError& err) {
    if (!tracker->finish_and_check_suppressed(request_id, flag) && on_done) {
      on_done(err.code(), nv::hybrid::ShareResult{});
    }
    return;
  }

  const std::string_view title_sv =
      payload.title.has_value() ? std::string_view(*payload.title) : std::string_view{};
  const std::string_view text_sv =
      payload.text.has_value() ? std::string_view(*payload.text) : std::string_view{};
  const std::string_view url_sv =
      payload.url.has_value() ? std::string_view(*payload.url) : std::string_view{};
  const std::string_view subject_sv =
      payload.subject.has_value() ? std::string_view(*payload.subject) : std::string_view{};

  NvShareApplePayload c_payload{};
  c_payload.title = bytes_or_null(title_sv);
  c_payload.title_len = title_sv.size();
  c_payload.text = bytes_or_null(text_sv);
  c_payload.text_len = text_sv.size();
  c_payload.url = bytes_or_null(url_sv);
  c_payload.url_len = url_sv.size();
  c_payload.subject = bytes_or_null(subject_sv);
  c_payload.subject_len = subject_sv.size();
  c_payload.file_ptrs = files.count > 0u ? files.ptrs.data() : nullptr;
  c_payload.file_lens = files.count > 0u ? files.lens.data() : nullptr;
  c_payload.file_count = files.count;

  auto state = std::make_unique<ShareCallbackState>();
  state->request_id = request_id;
  state->tracker = std::move(tracker);
  state->cancelled = std::move(flag);
  state->on_done = std::move(on_done);
  nv_share_apple_share(ensure_raw(), &c_payload, &on_apple_share_done, state.release());
}

void AppleShareHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  ensure_cancel_tracker()->cancel(request_id);
}

namespace {
struct ShareAppleAutoRegister {
  ShareAppleAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ShareProvider>(
        nv::hybrid::ShareClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::ShareProvider> {
          return std::make_shared<AppleShareHost>();
        });
  }
};
const ShareAppleAutoRegister g_share_apple_autoregister{};
}  // namespace

}  // namespace nv::share::apple

extern "C" void nv_share_apple_autoregister_anchor() noexcept {}
