#include <nv/share/windows/host.h>

#include <nv/share/validation.h>
#include <nv/share/windows/core.h>

#include <string>
#include <utility>

namespace nv::share::windows {

static_assert(NV_SHARE_WIN_OK == NV_MOD_OK, "Windows share OK mismatch");
static_assert(NV_SHARE_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED, "Windows share UNSUPPORTED mismatch");
static_assert(NV_SHARE_WIN_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED,
              "Windows share PERMISSION_DENIED mismatch");
static_assert(NV_SHARE_WIN_INVALID_ARG == NV_MOD_INVALID_ARG, "Windows share INVALID_ARG mismatch");
static_assert(NV_SHARE_WIN_CANCELLED == NV_MOD_CANCELLED, "Windows share CANCELLED mismatch");
static_assert(NV_SHARE_WIN_IO_ERROR == NV_MOD_IO_ERROR, "Windows share IO_ERROR mismatch");
static_assert(NV_SHARE_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR,
              "Windows share INTERNAL_ERROR mismatch");

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::share_detail::validate_payload_or_throw;

WindowsShareHost::WindowsShareHost() {
  raw_ = nv_share_win_create();
}

WindowsShareHost::~WindowsShareHost() {
  cancel_tracker_.mark_destroyed();
  if (raw_ != nullptr) {
    nv_share_win_destroy(raw_);
    raw_ = nullptr;
  }
}

bool WindowsShareHost::canShare(NvSurfaceToken /*surface*/) {
  uint8_t can = 0u;
  const int32_t rc = nv_share_win_can_share(raw_, &can);
  throw_if_status_error(rc, "Windows share can_share failed");
  return can != 0u;
}

void WindowsShareHost::share(NvSurfaceToken /*surface*/,
                             uint64_t request_id,
                             const nv::hybrid::SharePayload& payload,
                             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) {
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag || !on_done) return;

  nv::share_detail::FileSlicePack files{};
  try {
    files = validate_payload_or_throw(payload);
  } catch (const nv::host::DirectError& err) {
    if (!cancel_tracker_.finish_and_check_suppressed(request_id, flag)) {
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

  NvShareWinPayload c_payload{};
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

  NvShareWinResult c_res{};
  const int32_t rc = nv_share_win_share(raw_, &c_payload, &c_res);
  if (cancel_tracker_.finish_and_check_suppressed(request_id, flag)) return;

  nv::hybrid::ShareResult out{};
  out.outcome = nv::hybrid::is_valid_ShareOutcome(c_res.outcome)
                    ? static_cast<nv::hybrid::ShareOutcome>(c_res.outcome)
                    : nv::hybrid::ShareOutcome::Dismissed;
  if (c_res.activity_type_len > 0u) {
    const size_t capped = nv_share_utf8_truncate_len(
        c_res.activity_type, c_res.activity_type_len, static_cast<size_t>(NV_MAX_SHARE_ACTIVITY_TYPE_BYTES));
    if (capped > 0u) {
      out.activityType = std::string(reinterpret_cast<const char*>(c_res.activity_type), capped);
    }
  }
  on_done(rc, std::move(out));
}

void WindowsShareHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) {
  cancel_tracker_.cancel(request_id);
}

namespace {
struct ShareWinAutoRegister {
  ShareWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ShareProvider>(
        nv::hybrid::ShareClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::ShareProvider> {
          return std::make_shared<WindowsShareHost>();
        });
  }
};
const ShareWinAutoRegister g_share_win_autoregister{};
}  // namespace

}  // namespace nv::share::windows

extern "C" void nv_share_win_autoregister_anchor() noexcept {}
