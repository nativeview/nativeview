#include <nv/share/windows/host.h>
#include <nv/share/validation.h>
#include <nv/share/windows/core.h>

#if defined(_WIN32)
#include <filesystem>
#include <fstream>
#include <random>
#endif
#include <string>
#include <utility>

namespace nv::share::windows {

static_assert(NV_SHARE_WIN_OK == NV_MOD_OK && NV_SHARE_WIN_UNSUPPORTED == NV_MOD_UNSUPPORTED &&
              NV_SHARE_WIN_PERMISSION_DENIED == NV_MOD_PERMISSION_DENIED &&
              NV_SHARE_WIN_INVALID_ARG == NV_MOD_INVALID_ARG && NV_SHARE_WIN_CANCELLED == NV_MOD_CANCELLED &&
              NV_SHARE_WIN_IO_ERROR == NV_MOD_IO_ERROR && NV_SHARE_WIN_INTERNAL_ERROR == NV_MOD_INTERNAL_ERROR);

using nv::host::bytes_or_null;
using nv::host::throw_if_status_error;
using nv::share_detail::opt_sv;
using nv::share_detail::validate_payload_or_throw;

#if defined(_WIN32)
struct WinStagedDir {
  std::filesystem::path root;
  std::string path;
  WinStagedDir() = default; WinStagedDir(const WinStagedDir&) = delete; WinStagedDir& operator=(const WinStagedDir&) = delete;
  ~WinStagedDir() { if (!root.empty()) { std::error_code ec; std::filesystem::remove_all(root, ec); } }
};

static void stage_win_attachment(const nv::hybrid::ShareFile& file, WinStagedDir& dir) {
  namespace fs = std::filesystem;
  try {
    std::random_device rng;
    for (unsigned i = 0; i < 16 && dir.root.empty(); ++i) {
      auto cand = fs::temp_directory_path() / ("nv-share-" + std::to_string(rng()) + std::to_string(rng()));
      if (fs::create_directory(cand)) dir.root = std::move(cand);
    }
    if (dir.root.empty()) throw nv::host::DirectError(NV_MOD_IO_ERROR, "could not stage share attachment");
    const auto p = dir.root / fs::path(std::u8string_view(reinterpret_cast<const char8_t*>(file.name.data()), file.name.size()));
    const auto utf8 = p.u8string();
    dir.path.assign(reinterpret_cast<const char*>(utf8.data()), utf8.size());
    std::ofstream out(p, std::ios::binary);
    out.exceptions(std::ios::badbit | std::ios::failbit);
    if (!file.data.empty()) out.write(reinterpret_cast<const char*>(file.data.data()), static_cast<std::streamsize>(file.data.size()));
    out.close();
  } catch (const nv::host::DirectError&) { throw; }
    catch (const std::exception&) { throw nv::host::DirectError(NV_MOD_IO_ERROR, "could not stage share attachment"); }
}
#endif

WindowsShareHost::WindowsShareHost() { raw_ = nv_share_win_create(); }

WindowsShareHost::~WindowsShareHost() {
  cancel_tracker_.mark_destroyed();
  if (raw_ != nullptr) { nv_share_win_destroy(raw_); raw_ = nullptr; }
}

bool WindowsShareHost::canShare(NvSurfaceToken /*surface*/) {
  uint8_t can = 0u;
  throw_if_status_error(nv_share_win_can_share(raw_, &can), "Windows share can_share failed");
  return can != 0u;
}

void WindowsShareHost::share(NvSurfaceToken /*surface*/, uint64_t request_id,
                             const nv::hybrid::SharePayload& payload,
                             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) {
  auto flag = cancel_tracker_.register_or_suppress(request_id);
  if (!flag || !on_done) return;
  nv::share_detail::FileSlicePack files{};
#if defined(_WIN32)
  WinStagedDir win_staged{};
#endif
  try {
    files = validate_payload_or_throw(payload);
#if defined(_WIN32)
    if (payload.attachment) {
      stage_win_attachment(*payload.attachment, win_staged);
      files.ptrs[files.count - 1u] = bytes_or_null(win_staged.path);
      files.lens[files.count - 1u] = win_staged.path.size();
    }
#endif
  } catch (const nv::host::DirectError& err) {
    if (!cancel_tracker_.finish_and_check_suppressed(request_id, flag)) on_done(err.code(), {});
    return;
  }

  const auto title = opt_sv(payload.title), text = opt_sv(payload.text);
  const auto url = opt_sv(payload.url), subject = opt_sv(payload.subject);
  NvShareWinPayload c_payload{
      bytes_or_null(title), title.size(), bytes_or_null(text), text.size(),
      bytes_or_null(url), url.size(), bytes_or_null(subject), subject.size(),
      files.count ? files.ptrs.data() : nullptr, files.count ? files.lens.data() : nullptr, files.count};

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
    if (capped > 0u) out.activityType = std::string(reinterpret_cast<const char*>(c_res.activity_type), capped);
  }
  on_done(rc, std::move(out));
}

void WindowsShareHost::cancel(NvSurfaceToken /*surface*/, uint64_t request_id) { cancel_tracker_.cancel(request_id); }

namespace {
struct ShareWinAutoRegister {
  ShareWinAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::ShareProvider>(
        nv::hybrid::ShareClient::kServiceId, [] { return std::make_shared<WindowsShareHost>(); });
  }
};
const ShareWinAutoRegister g_share_win_autoregister{};
}  // namespace

}  // namespace nv::share::windows

extern "C" void nv_share_win_autoregister_anchor() noexcept {}
